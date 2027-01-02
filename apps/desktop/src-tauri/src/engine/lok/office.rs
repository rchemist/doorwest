//! LibreOfficeKit 감싸기. 스레드 안전하지 않으므로 `Office`는 만든 스레드에서만 쓴다
//! (Send가 아니다). 앱은 `thread.rs`의 전용 스레드 하나로 모든 호출을 줄 세운다.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

use super::ffi;
use super::profile;

/// `settle`이 기다리는 가장 긴 시간.
const SETTLE_LIMIT: Duration = Duration::from_secs(10);
/// 저장하기 전에 입력이 문서에 들어가기를 기다리는 상한. 넘기면 저장하지 않는다(저장 요청의 기한 90초보다 짧게).
#[cfg(windows)]
const INPUT_LIMIT: Duration = Duration::from_secs(60);

/// 타일 한 변(기기 픽셀).
pub const TILE_PX: usize = 256;

/// 화면에 넘기는 오류 코드("engine_missing"처럼 안정된 문자열).
#[derive(Debug, Clone, PartialEq)]
pub struct LokError(pub &'static str);

impl std::fmt::Display for LokError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for LokError {}
impl Serialize for LokError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}
pub type LokResult<T> = Result<T, LokError>;

/// 파일 일이 실패한 까닭은 로그에 남기고 화면에는 코드만 준다.
fn failed(code: &'static str, error: &std::io::Error) -> LokError {
    crate::log_dw(&format!("office file {code}: {error}"));
    match (code, error.kind()) {
        // 보안 프로그램이 막는 일이 있어, 화면이 파일을 못 읽은 것과 달리 알린다.
        ("io", std::io::ErrorKind::PermissionDenied) => LokError("write_denied"),
        _ => LokError(code),
    }
}

/// 문서가 알려 온 변화. 좌표는 twip.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DocEvent {
    /// 이 영역(없으면 전부)의 타일을 다시 그려야 한다.
    Tiles { rect: Option<[i64; 4]> },
    /// 문서 크기(쪽 수·사용 영역)가 바뀌었다.
    Size,
    /// 글자 커서 자리.
    Cursor { rect: Option<[i64; 4]> },
    /// 글자 커서를 보일지.
    CursorVisible { on: bool },
    /// 글 선택 영역들(비면 선택 없음).
    Selection { rects: Vec<[i64; 4]> },
    /// 시트의 지금 칸(없으면 지움).
    Cell { rect: Option<[i64; 4]> },
    /// 고른 개체(글상자·그림)의 테두리.
    Graphic { rect: Option<[i64; 4]> },
    /// 명령 상태 원문: ".uno:Bold=true" 또는 JSON.
    State { text: String },
    /// 찾는 글이 없다.
    NotFound,
    /// 엔진이 시트·슬라이드를 옮겼다(찾기·키 이동).
    Part { part: i32 },
}

/// 문서의 모양. 화면은 이것만 보고 타일을 놓는다.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocInfo {
    /// "text" | "sheet" | "slides" | "drawing"
    pub doc_type: &'static str,
    /// 쪽·시트·슬라이드 수.
    pub parts: i32,
    /// 지금 시트·슬라이드(글 문서는 0).
    pub part: i32,
    /// 시트 이름(시트 문서만).
    pub part_names: Vec<String>,
    pub width: i64,
    pub height: i64,
    /// 글 문서의 쪽 자리 [x, y, w, h].
    pub page_rects: Vec<[i64; 4]>,
}

/// 보기 화면에 맞춤법 물결선을 긋지 않는다(프로필 설정만으로는 글 문서에 남는다).
const RENDER_OPTIONS: &CStr = cr#"{".uno:SpellOnline":{"type":"boolean","value":"false"}}"#;

type Listener = Arc<dyn Fn(u64, DocEvent) + Send + Sync>;

/// 콜백에 넘기는 값. 문서를 닫을 때까지 힙에 둔다.
struct CallbackContext {
    key: u64,
    listener: Listener,
    /// `settle`이 기다리는 쉼 알림의 번호와 보낼 곳.
    idle: Mutex<Option<(u64, mpsc::Sender<()>)>>,
}

/// LibreOffice 자체 스레드에서도 불린다 — 여기서는 LOK을 다시 부르지 않는다.
unsafe extern "C" fn on_callback(kind: c_int, payload: *const c_char, data: *mut c_void) {
    let context = &*(data as *const CallbackContext);
    let text = if payload.is_null() {
        "".into()
    } else {
        CStr::from_ptr(payload).to_string_lossy()
    };
    if kind == ffi::CALLBACK_UNO_COMMAND_RESULT {
        report_idle(context, &text);
        return;
    }
    let Some(event) = event(kind, &text) else {
        return;
    };
    // C 호출 경계를 넘는 패닉은 앱을 죽인다.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (context.listener)(context.key, event)
    }));
}

/// `.uno:ReportWhenIdle`의 답이면 기다리는 쪽을 깨운다.
fn report_idle(context: &CallbackContext, text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    let Some(id) = value["idleID"].as_str().and_then(|v| v.parse::<u64>().ok()) else {
        return;
    };
    let mut slot = context.idle.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|(want, _)| *want == id) {
        if let Some((_, done)) = slot.take() {
            let _ = done.send(());
        }
    }
}

fn event(kind: c_int, text: &str) -> Option<DocEvent> {
    Some(match kind {
        ffi::CALLBACK_INVALIDATE_TILES => DocEvent::Tiles {
            rect: parse_rect(text),
        },
        ffi::CALLBACK_DOCUMENT_SIZE_CHANGED => DocEvent::Size,
        ffi::CALLBACK_VISIBLE_CURSOR => DocEvent::Cursor {
            rect: parse_cursor(text),
        },
        ffi::CALLBACK_CURSOR_VISIBLE => DocEvent::CursorVisible { on: text == "true" },
        ffi::CALLBACK_TEXT_SELECTION => DocEvent::Selection {
            rects: parse_rects(text),
        },
        ffi::CALLBACK_CELL_CURSOR => DocEvent::Cell {
            rect: parse_rect(text),
        },
        ffi::CALLBACK_GRAPHIC_SELECTION => DocEvent::Graphic {
            rect: parse_rect(text),
        },
        ffi::CALLBACK_STATE_CHANGED => DocEvent::State {
            text: text.to_owned(),
        },
        ffi::CALLBACK_SEARCH_NOT_FOUND => DocEvent::NotFound,
        ffi::CALLBACK_SET_PART => DocEvent::Part {
            part: text.trim().parse().ok()?,
        },
        _ => return None,
    })
}

/// 커서 알림은 "x, y, w, h"이거나 `{"rectangle": "x, y, w, h", …}`다.
fn parse_cursor(text: &str) -> Option<[i64; 4]> {
    if !text.trim_start().starts_with('{') {
        return parse_rect(text);
    }
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    parse_rect(value["rectangle"].as_str()?)
}

/// "x, y, width, height[, part…]". "EMPTY"(전부)나 읽지 못한 값은 None.
fn parse_rect(text: &str) -> Option<[i64; 4]> {
    let mut numbers = text.split(',').map(|s| s.trim().parse::<i64>().ok());
    Some([
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
    ])
}

/// "x, y, w, h; x, y, w, h; …"
fn parse_rects(text: &str) -> Vec<[i64; 4]> {
    text.split(';').filter_map(parse_rect).collect()
}

/// 미리 곱한 BGRA(또는 RGBA)를 캔버스가 받는 곱하지 않은 RGBA로 제자리에서 바꾼다.
fn to_straight_rgba(buffer: &mut [u8], bgra: bool) {
    for px in buffer.chunks_exact_mut(4) {
        if bgra {
            px.swap(0, 2);
        }
        let a = px[3] as u32;
        if a == 0 {
            px[..3].fill(0);
        } else if a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// `pages`(twip) 밖의 픽셀을 투명하게 한다. Windows의 LibreOffice는 알파 없는 비트맵에 그려
/// 돌려줘서(`init.cxx`의 doc_paintTile) 칠하지 않은 자리가 투명이 아니라 불투명한 검정이다.
#[cfg(any(windows, test))]
fn clear_outside(buffer: &mut [u8], width: usize, area: [i64; 4], pages: &[[i64; 4]]) {
    let height = buffer.len() / 4 / width.max(1);
    let [x, y, w, h] = area;
    // 픽셀 가운데가 놓인 twip.
    let at = |start: i64, span: i64, i: usize, count: usize| {
        start + span * (2 * i as i64 + 1) / (2 * count as i64)
    };
    for (row, line) in buffer.chunks_exact_mut(width * 4).enumerate() {
        let ty = at(y, h, row, height);
        let spans: Vec<_> = pages
            .iter()
            .filter(|p| (p[1]..p[1] + p[3]).contains(&ty))
            .map(|p| p[0]..p[0] + p[2])
            .collect();
        for (column, px) in line.chunks_exact_mut(4).enumerate() {
            let tx = at(x, w, column, width);
            if !spans.iter().any(|span| span.contains(&tx)) {
                px.fill(0);
            }
        }
    }
}

/// 경로를 file: URL로 바꾼다(LOK은 URL만 받는다).
pub fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        windows_url(&path)
    } else {
        format!("file://{}", escape_path(&path))
    }
}

fn escape_path(path: &str) -> String {
    let mut url = String::with_capacity(path.len());
    for &b in path.as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

/// `C:\a b` → `file:///C:/a%20b`, `\\서버\공유` → `file://서버/공유`. 긴 경로 표시(`\\?\`)는 뗀다.
fn windows_url(path: &str) -> String {
    let path = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
    .replace('\\', "/");
    match (path.strip_prefix("//"), path.split_once(':')) {
        (Some(share), _) => format!("file://{}", escape_path(share)),
        (None, Some((drive, rest))) => format!("file:///{drive}:{}", escape_path(rest)),
        (None, None) => format!("file://{}", escape_path(&path)),
    }
}

/// 시트의 HTML 쓰기는 그림을 `dir`에 따로 둔다(`export_html_….png`). 파일 하나로 내보내도록
/// 본문에 담고 곁 파일은 지운다.
fn embed_side_files(html: Vec<u8>, dir: &Path) -> Vec<u8> {
    use base64::Engine as _;
    let mut html = match String::from_utf8(html) {
        Ok(html) => html,
        Err(other) => return other.into_bytes(),
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("export_html_") {
            continue;
        }
        if let Ok(bytes) = std::fs::read(entry.path()) {
            let kind = match name.rsplit('.').next() {
                Some("jpg" | "jpeg") => "jpeg",
                Some("gif") => "gif",
                Some("svg") => "svg+xml",
                _ => "png",
            };
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            html = html.replace(
                &format!("src=\"{name}\""),
                &format!("src=\"data:image/{kind};base64,{data}\""),
            );
        }
        let _ = std::fs::remove_file(entry.path());
    }
    html.into_bytes()
}

fn c_string(text: &str) -> LokResult<CString> {
    CString::new(text).map_err(|_| LokError("bad_argument"))
}

/// 설치된 앱 묶음(`LibreOffice.app`, Windows는 `program`이 든 설치 폴더)에서 라이브러리가 있는 폴더.
fn library_dir(app: &Path) -> PathBuf {
    if cfg!(windows) {
        app.join("program")
    } else {
        app.join("Contents").join("Frameworks")
    }
}

/// 엔진 라이브러리 파일. 있으면 설치된 것이다.
pub fn library(app: &Path) -> PathBuf {
    library_dir(app).join(if cfg!(windows) {
        "mergedlo.dll"
    } else {
        "libmergedlo.dylib"
    })
}

/// 지난 도우미가 남긴 작업 사본을 치우고 이 프로세스의 폴더를 만든다. 폴더를 나누는 까닭: Windows는
/// 방금 죽은 도우미가 쥔 파일을 지우지 못할 때가 있고, 같은 자리에 다시 쓰면 실패하거나 남은 잠금
/// 파일 때문에 읽기 전용으로 열린다.
fn fresh_work(work: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(work)?;
    for entry in std::fs::read_dir(work)?.flatten() {
        if let Err(e) = std::fs::remove_dir_all(entry.path()) {
            crate::log_dw(&format!("office leftover not removed: {e}"));
        }
    }
    let own = work.join(std::process::id().to_string());
    std::fs::create_dir_all(&own)?;
    Ok(own)
}

struct Doc {
    raw: *mut ffi::Document,
    /// 마지막으로 보낸 입력이 IME 글이었는가.
    composing: bool,
    view: c_int,
    bgra: bool,
    /// 작업 사본 폴더. 닫을 때 지운다.
    dir: PathBuf,
    context: Box<CallbackContext>,
}

/// 초기화한 LibreOfficeKit 하나와 그 위에 연 문서들.
pub struct Office {
    raw: *mut ffi::Office,
    work: PathBuf,
    docs: HashMap<u64, Doc>,
    next_key: u64,
    /// `settle` 번호.
    ticket: u64,
    /// 이 엔진이 시트를 그리는가. 처음 알게 된 답을 둔다.
    #[cfg(windows)]
    paints: Option<bool>,
    listener: Listener,
}

macro_rules! call {
    ($table:expr, $field:ident) => {
        $table.$field.ok_or(LokError("engine_unsupported"))?
    };
}

type Hook = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut ffi::Office;

#[cfg(windows)]
fn load(library: &Path, install: &Path, profile: &Path) -> LokResult<*mut ffi::Office> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    };
    let library: Vec<u16> = library.as_os_str().encode_wide().chain([0]).collect();
    let install = c_string(&install.to_string_lossy())?;
    let profile_url = c_string(&file_url(profile))?;
    // SAFETY: 설치된 LibreOffice의 공개 진입점이며 서명은 LibreOfficeKitInit.h와 같다.
    unsafe {
        // 딸린 DLL은 그 폴더와 시스템 폴더에서만 찾는다(지금 폴더·PATH는 보지 않는다).
        let module = LoadLibraryExW(
            library.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        );
        if module.is_null() {
            crate::log_dw(&format!(
                "office library: {}",
                std::io::Error::last_os_error()
            ));
            return Err(LokError("engine_load"));
        }
        let symbol = GetProcAddress(module, c"libreofficekit_hook_2".as_ptr().cast())
            .ok_or(LokError("engine_load"))?;
        let hook = std::mem::transmute::<unsafe extern "system" fn() -> isize, Hook>(symbol);
        Ok(hook(install.as_ptr(), profile_url.as_ptr()))
    }
}

#[cfg(unix)]
fn load(library: &Path, install: &Path, profile: &Path) -> LokResult<*mut ffi::Office> {
    let library = c_string(&library.to_string_lossy())?;
    let install = c_string(&install.to_string_lossy())?;
    let profile_url = c_string(&file_url(profile))?;
    // SAFETY: 설치된 LibreOffice의 공개 진입점이며 서명은 LibreOfficeKitInit.h와 같다.
    unsafe {
        let handle = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY);
        if handle.is_null() {
            return Err(LokError("engine_load"));
        }
        let symbol = libc::dlsym(handle, c"libreofficekit_hook_2".as_ptr());
        if symbol.is_null() {
            return Err(LokError("engine_load"));
        }
        let hook: Hook = std::mem::transmute::<*mut c_void, Hook>(symbol);
        Ok(hook(install.as_ptr(), profile_url.as_ptr()))
    }
}

/// Language: 빼면 엔진이 영어 문서로 여겨 슬라이드의 한글과 숫자·기호 사이를 벌려 그린다
/// ("3 억 2,000 만 원")..
fn load_options(korean: bool) -> &'static CStr {
    if korean {
        c"Batch=true,MacroSecurityLevel=3,Language=ko-KR"
    } else {
        c"Batch=true,MacroSecurityLevel=3"
    }
}

impl Office {
    /// `app`은 LibreOffice.app, `profile`은 엔진 전용 프로필, `work`는 작업 사본을 두는 폴더.
    /// 프로세스마다 한 번만 만든다. LibreOffice는 내려놓을 수 없어 라이브러리도 닫지 않는다.
    pub fn init(
        app: &Path,
        profile_dir: &Path,
        work: &Path,
        listener: impl Fn(u64, DocEvent) + Send + Sync + 'static,
    ) -> LokResult<Office> {
        let dir = library_dir(app);
        let merged = library(app);
        if !merged.is_file() {
            return Err(LokError("engine_missing"));
        }
        profile::write(profile_dir).map_err(|e| failed("io", &e))?;
        #[cfg(windows)]
        profile::load_own_fonts();
        let work = fresh_work(work).map_err(|e| failed("io", &e))?;

        let raw = load(&merged, &dir, profile_dir)?;
        if raw.is_null() {
            return Err(LokError("engine_load"));
        }
        // 멈출 수 있는 엔진으로 문서를 열지 않는다.
        #[cfg(windows)]
        if !super::apartment::enter_sta() {
            crate::log_dw("office main thread did not enter STA");
            return Err(LokError("engine_load"));
        }
        // SAFETY: raw는 방금 확인했고, 칸이 있는 판인지 n_size로 본다.
        unsafe {
            let class = &*(*raw).class;
            if class.n_size < std::mem::size_of::<ffi::OfficeClass>() {
                return Err(LokError("engine_unsupported"));
            }
            call!(class, set_optional_features)(raw, ffi::FEATURE_PART_IN_INVALIDATION);
        }
        Ok(Office {
            raw,
            work,
            docs: HashMap::new(),
            next_key: 1,
            ticket: 0,
            #[cfg(windows)]
            paints: None,
            listener: Arc::new(listener),
        })
    }

    /// LOK이 돌려준 문자열을 복사하고 LOK의 해제 함수로 놓는다.
    fn take_string(&self, ptr: *mut c_char) -> String {
        if ptr.is_null() {
            return String::new();
        }
        // SAFETY: ptr은 방금 LOK이 돌려준 NUL 종료 문자열이다.
        unsafe {
            let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
            if let Some(free) = (*(*self.raw).class).free_error {
                free(ptr);
            }
            text
        }
    }

    fn last_error(&self) -> String {
        // SAFETY: raw는 init이 확인한 유효한 객체다.
        let ptr = unsafe {
            match (*(*self.raw).class).get_error {
                Some(get) => get(self.raw),
                None => return String::new(),
            }
        };
        self.take_string(ptr)
    }

    /// 바이트를 작업 사본으로 적고 연다. 원본 파일 곁에는 잠금 파일도 생기지 않는다.
    pub fn open(&mut self, bytes: &[u8], name: &str) -> LokResult<(u64, DocInfo)> {
        let key = self.next_key;
        self.next_key += 1;
        let dir = self.work.join(key.to_string());
        std::fs::create_dir_all(&dir).map_err(|e| failed("io", &e))?;
        let file_name = Path::new(name)
            .file_name()
            .ok_or(LokError("bad_argument"))?;
        let path = dir.join(file_name);
        let loaded = std::fs::write(&path, bytes)
            .map_err(|e| failed("io", &e))
            .and_then(|_| self.load(&path));
        let raw = match loaded {
            Ok(raw) => raw,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(e);
            }
        };
        let context = Box::new(CallbackContext {
            key,
            listener: self.listener.clone(),
            idle: Mutex::new(None),
        });
        // SAFETY: raw는 방금 연 문서이고 context는 문서를 닫을 때까지 산다.
        let (view, bgra) = unsafe {
            let class = &*(*raw).class;
            // 뒤에서 부르는 칸이 모두 있는 판인지 한 번에 본다.
            if class.n_size < std::mem::size_of::<ffi::DocumentClass>() {
                return Err(LokError("engine_unsupported"));
            }
            call!(class, initialize_for_rendering)(raw, RENDER_OPTIONS.as_ptr());
            let view = call!(class, get_view)(raw);
            // `.uno:` 명령과 붙이기는 활성 프레임으로 간다. Windows의 숨은 창은 초점을 받지 않아
            // 활성 프레임이 비어 있고, set_view는 이미 현재인 뷰를 활성으로 만들지 않는다.
            // 다른 뷰로 옮겼다 돌아오면 이 문서의 프레임이 활성이 된다.
            if cfg!(windows) {
                let other = call!(class, create_view)(raw);
                call!(class, set_view)(raw, view);
                if other >= 0 && other != view {
                    call!(class, destroy_view)(raw, other);
                }
            }
            let bgra = call!(class, get_tile_mode)(raw) == ffi::TILEMODE_BGRA;
            call!(class, register_callback)(
                raw,
                Some(on_callback),
                &*context as *const CallbackContext as *mut c_void,
            );
            (view, bgra)
        };
        self.docs.insert(
            key,
            Doc {
                raw,
                composing: false,
                view,
                bgra,
                dir,
                context,
            },
        );
        let info = self.info(key)?;
        // LibreOffice는 문서를 연 뒤에도 보기 활성화(셸 맞바꿈)를 주 루프에 맡겨 비동기로 끝낸다.
        // 그 끝마무리가 글 편집을 닫아버리므로(입력으로 시작한 글 편집도 지워진다), 활성화가
        // 끝난 뒤에야 문서를 돌려준다. 열자마자 보내는 입력은 그 사이에 묻힌다.
        self.settle(key)?;
        Ok((key, info))
    }

    fn load(&self, path: &Path) -> LokResult<*mut ffi::Document> {
        let url = c_string(&file_url(path))?;
        // SAFETY: raw는 유효하고 문자열은 호출 동안 살아 있다.
        let raw = unsafe {
            let class = &*(*self.raw).class;
            // Batch: 비밀번호·필터 물음 창을 띄우지 않고 실패로 돌려준다. MacroSecurityLevel: 빼면
            // 엔진이 문서를 열 때 설정을 1로 덮어쓴다.
            call!(class, document_load_with_options)(
                self.raw,
                url.as_ptr(),
                load_options(crate::shell::is_ko()).as_ptr(),
            )
        };
        if raw.is_null() {
            eprintln!("DW office load failed: {}", self.last_error());
            return Err(LokError("load_failed"));
        }
        Ok(raw)
    }

    /// 그 문서의 뷰를 현재 뷰로 만든다. 문서가 여럿이면 시트 그리기 등이 현재 뷰를 본다.
    fn activate(&self, key: u64) -> LokResult<(&Doc, &ffi::DocumentClass)> {
        let doc = self.docs.get(&key).ok_or(LokError("closed"))?;
        // SAFETY: 표에 있는 문서는 닫기 전까지 유효하다.
        let class = unsafe { &*(*doc.raw).class };
        unsafe { call!(class, set_view)(doc.raw, doc.view) };
        Ok((doc, class))
    }

    pub fn info(&self, key: u64) -> LokResult<DocInfo> {
        let (doc, class) = self.activate(key)?;
        let raw = doc.raw;
        // SAFETY: 위와 같다.
        unsafe {
            let doc_type = match call!(class, get_document_type)(raw) {
                ffi::DOCTYPE_TEXT => "text",
                ffi::DOCTYPE_SPREADSHEET => "sheet",
                ffi::DOCTYPE_PRESENTATION => "slides",
                _ => "drawing",
            };
            let parts = call!(class, get_parts)(raw);
            let part = if doc_type == "text" {
                0
            } else {
                call!(class, get_part)(raw)
            };
            let part_names = if doc_type == "sheet" {
                let name = call!(class, get_part_name);
                (0..parts).map(|i| self.take_string(name(raw, i))).collect()
            } else {
                Vec::new()
            };
            let page_rects = if doc_type == "text" {
                parse_rects(&self.take_string(call!(class, get_part_page_rectangles)(raw)))
            } else {
                Vec::new()
            };
            let (mut width, mut height): (c_long, c_long) = (0, 0);
            call!(class, get_document_size)(raw, &mut width, &mut height);
            Ok(DocInfo {
                doc_type,
                parts,
                part,
                part_names,
                width: width as i64,
                height: height as i64,
                page_rects,
            })
        }
    }

    /// 시트·슬라이드를 바꾼다. 글 문서는 쪽이 한 화면에 이어지므로 아무것도 하지 않는다.
    pub fn set_part(&mut self, key: u64, part: i32) -> LokResult<DocInfo> {
        self.select(key, part)?;
        self.info(key)
    }

    fn select(&self, key: u64, part: i32) -> LokResult<(&Doc, &ffi::DocumentClass)> {
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서다.
        unsafe {
            if call!(class, get_document_type)(doc.raw) != ffi::DOCTYPE_TEXT {
                if part < 0 || part >= call!(class, get_parts)(doc.raw) {
                    return Err(LokError("bad_argument"));
                }
                if call!(class, get_part)(doc.raw) != part {
                    call!(class, set_part)(doc.raw, part);
                }
            }
        }
        Ok((doc, class))
    }

    /// 지금 배율(타일 한 변의 twip)과 보이는 영역을 알린다. 엔진이 그 영역을 먼저 배치하고
    /// 무효 영역을 알려 올 때 기준으로 쓴다.
    pub fn set_view(&mut self, key: u64, tile_twips: i32, visible: [i32; 4]) -> LokResult<()> {
        let (doc, class) = self.activate(key)?;
        let px = TILE_PX as c_int;
        let [x, y, w, h] = visible;
        // SAFETY: activate가 확인한 문서다.
        unsafe {
            call!(class, set_client_zoom)(doc.raw, px, px, tile_twips, tile_twips);
            call!(class, set_client_visible_area)(doc.raw, x, y, w, h);
        }
        Ok(())
    }

    /// 256×256 RGBA(곱하지 않은 알파) 타일 하나. 좌표와 변 길이는 twip.
    pub fn paint(&mut self, key: u64, part: i32, x: i32, y: i32, twips: i32) -> LokResult<Vec<u8>> {
        if twips <= 0 || x < 0 || y < 0 {
            return Err(LokError("bad_argument"));
        }
        let (doc, class) = self.select(key, part)?;
        let mut buffer = vec![0u8; TILE_PX * TILE_PX * 4];
        let px = TILE_PX as c_int;
        // SAFETY: 버퍼는 canvas 크기(px×px×4)와 같다.
        unsafe {
            let part = if call!(class, get_document_type)(doc.raw) == ffi::DOCTYPE_TEXT {
                0
            } else {
                part
            };
            call!(class, paint_part_tile)(
                doc.raw,
                buffer.as_mut_ptr(),
                part,
                0,
                px,
                px,
                x,
                y,
                twips,
                twips,
            );
        }
        to_straight_rgba(&mut buffer, doc.bgra);
        #[cfg(windows)]
        self.clear_margins(
            key,
            &mut buffer,
            TILE_PX,
            [x, y, twips, twips].map(i64::from),
        )?;
        Ok(buffer)
    }

    /// 이 엔진이 시트를 그리는가. 공식 Windows판은 시트 타일을 1×1 장치에 그려 나머지가 검정으로
    /// 온다(고친 것은 `apps/desktop/engine/windows`). 표식이 아니라 실제로 그려 보고 안다.
    /// 첫 타일이 검은 문서는 검게 칠한 것일 수 있어 빈 통합 문서를 그려 가린다(한 번만).
    #[cfg(windows)]
    pub fn paints_sheets(&mut self, key: u64) -> LokResult<bool> {
        if self.paints == Some(true) || !self.first_tile_is_black(key)? {
            self.paints = Some(true);
        } else if self.paints.is_none() {
            let blank = super::agent::blank(self, "xlsx")?;
            let (probe, _) = self.open(&blank, "blank.xlsx")?;
            let black = self.first_tile_is_black(probe);
            self.close(probe);
            self.paints = Some(!black?);
        }
        Ok(self.paints == Some(true))
    }

    /// 1×1 장치가 칠하는 첫 픽셀은 빼고 본다.
    #[cfg(windows)]
    fn first_tile_is_black(&mut self, key: u64) -> LokResult<bool> {
        let part = self.info(key)?.part;
        let tile = self.paint(key, part, 0, 0, 3840)?;
        Ok(tile.chunks_exact(4).skip(1).all(|px| px[..3] == [0; 3]))
    }

    /// 쪽·슬라이드 바깥을 투명하게(시트는 빈틈없이 그려진다).
    #[cfg(windows)]
    fn clear_margins(
        &self,
        key: u64,
        buffer: &mut [u8],
        width: usize,
        area: [i64; 4],
    ) -> LokResult<()> {
        let info = self.info(key)?;
        let pages = match info.doc_type {
            "sheet" => return Ok(()),
            "text" => info.page_rects,
            _ => vec![[0, 0, info.width, info.height]],
        };
        clear_outside(buffer, width, area, &pages);
        Ok(())
    }

    /// `rect`(twip) 영역을 `size`(픽셀) RGBA 그림 한 장으로.
    pub fn paint_area(
        &mut self,
        key: u64,
        part: i32,
        rect: [i64; 4],
        size: (usize, usize),
    ) -> LokResult<Vec<u8>> {
        let (width, height) = size;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return Err(LokError("bad_argument"));
        }
        let (doc, class) = self.select(key, part)?;
        let mut buffer = vec![0u8; width * height * 4];
        let [x, y, w, h] = rect.map(|v| v as c_int);
        // SAFETY: 버퍼는 canvas 크기(width×height×4)와 같다.
        unsafe {
            let part = if call!(class, get_document_type)(doc.raw) == ffi::DOCTYPE_TEXT {
                0
            } else {
                part
            };
            call!(class, paint_part_tile)(
                doc.raw,
                buffer.as_mut_ptr(),
                part,
                0,
                width as c_int,
                height as c_int,
                x,
                y,
                w,
                h,
            );
        }
        to_straight_rgba(&mut buffer, doc.bgra);
        #[cfg(windows)]
        self.clear_margins(key, &mut buffer, width, rect)?;
        Ok(buffer)
    }

    /// 지금까지 보낸 입력·명령이 문서에 반영될 때까지 기다린다. 입력은 LibreOffice의 주 루프가
    /// 늦게 처리하므로, 저장·복사 전에 부른다. 주 루프에 쌓인 사건을 다 비운 뒤에야 알림이 오므로
    /// 문서를 연 직후의 보기 활성화가 끝났는지 보는 데도 쓴다.
    pub fn settle(&mut self, key: u64) -> LokResult<()> {
        // Windows에서는 알림이 마지막 입력보다 먼저 올 수 있다(apartment.rs).
        #[cfg(windows)]
        if !super::apartment::inputs_done(SETTLE_LIMIT) {
            eprintln!("DW office inputs still waiting");
        }
        self.ticket += 1;
        let ticket = self.ticket;
        let (done, wait) = mpsc::channel();
        let doc = self.docs.get(&key).ok_or(LokError("closed"))?;
        *doc.context.idle.lock().unwrap_or_else(|e| e.into_inner()) = Some((ticket, done));
        let args = format!(r#"{{"idleID":{{"type":"string","value":"{ticket}"}}}}"#);
        self.dispatch(key, ".uno:ReportWhenIdle", Some(&args))?;
        // 알림이 오지 않아도(엔진이 바쁨) 저장은 막지 않고 잠시 뒤 나아간다.
        if wait.recv_timeout(SETTLE_LIMIT).is_err() {
            eprintln!("DW office settle timed out");
        }
        Ok(())
    }

    /// 글 파일 형식의 거르개 설정. 글 문서의 HTML은 그림을 파일 안에 담는다.
    fn filter_options(format: &str) -> Option<&'static str> {
        match format {
            "txt" => Some("UTF8"),
            "html" => Some("EmbedImages"),
            _ => None,
        }
    }

    /// `format`(docx·xlsx·pptx·odt·ods·odp·pdf·csv·txt·html)으로 `target`에 쓴다.
    pub fn save_as(&mut self, key: u64, target: &Path, format: &str) -> LokResult<()> {
        // 아직 문서에 들어가지 않은 입력을 빠뜨린 채 저장했다고 답하지 않는다.
        #[cfg(windows)]
        if !super::apartment::inputs_done(INPUT_LIMIT) {
            eprintln!("DW office save failed: inputs not processed");
            return Err(LokError("save_failed"));
        }
        let url = c_string(&file_url(target))?;
        let options = Self::filter_options(format).map(c_string).transpose()?;
        let format = c_string(format)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서이고 문자열은 호출 동안 살아 있다.
        let ok = unsafe {
            call!(class, save_as)(
                doc.raw,
                url.as_ptr(),
                format.as_ptr(),
                options.as_ref().map_or(std::ptr::null(), |o| o.as_ptr()),
            )
        };
        if ok == 0 {
            eprintln!("DW office save failed: {}", self.last_error());
            return Err(LokError("save_failed"));
        }
        Ok(())
    }

    /// `format`으로 내보낸 바이트. 원본 쓰기는 문서 저장소(store.rs)가 한다.
    pub fn export(&mut self, key: u64, format: &str) -> LokResult<Vec<u8>> {
        // LibreOffice의 CSV 쓰기는 시트가 여럿이면 안내 창을 띄우고 답을 기다린다(설정으로 꺼지지
        // 않는다). 창이 없는 ODF 쓰기에서 지금 보는 시트의 표시값을 읽어 만든다.
        if format == "csv" {
            let part = self.info(key)?.part;
            let flat = self.export(key, "fods")?;
            return super::odf::sheets(&flat)
                .and_then(|sheets| super::odf::csv(sheets.get(usize::try_from(part).ok()?)?))
                .ok_or(LokError("save_failed"));
        }
        let dir = self.docs.get(&key).ok_or(LokError("closed"))?.dir.clone();
        self.settle(key)?;
        let target = dir.join(format!("export.{format}"));
        let saved = self.save_as(key, &target, format);
        let bytes =
            saved.and_then(|_| std::fs::read(&target).map_err(|e| failed("save_failed", &e)));
        let _ = std::fs::remove_file(&target);
        let bytes = match bytes {
            Ok(bytes) if format == "html" => Ok(embed_side_files(bytes, &dir)),
            other => other,
        };
        match bytes {
            // 빈 파일로 원본을 덮지 않는다.
            Ok(bytes) if bytes.is_empty() => Err(LokError("save_failed")),
            other => other,
        }
    }

    /// IME 글은 엔진 안에서 한 번 더 줄을 서므로 뒤에 보낸 키가 앞지를 수 있다. 글과 다른
    /// 입력이 바뀌는 자리에서는 앞의 것이 반영되기를 기다린다.
    fn order(&mut self, key: u64, composing: bool) -> LokResult<()> {
        let doc = self.docs.get_mut(&key).ok_or(LokError("closed"))?;
        if std::mem::replace(&mut doc.composing, composing) != composing {
            self.settle(key)?;
        }
        Ok(())
    }

    /// 키 하나. `character`는 유니코드 값(없으면 0), `code`는 awt::Key에 조합키 비트를 더한 값.
    /// 엔진의 주 루프가 차례로 처리하므로 돌아올 때 아직 반영 전일 수 있다.
    pub fn post_key(&mut self, key: u64, up: bool, character: i32, code: i32) -> LokResult<()> {
        self.order(key, false)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서다.
        unsafe { call!(class, post_key_event)(doc.raw, c_int::from(up), character, code) };
        Ok(())
    }

    /// 마우스 사건. `kind` 0 누름·1 뗌·2 움직임, 좌표는 twip.
    #[allow(clippy::too_many_arguments)]
    pub fn post_mouse(
        &mut self,
        key: u64,
        kind: i32,
        x: i32,
        y: i32,
        count: i32,
        buttons: i32,
        modifier: i32,
    ) -> LokResult<()> {
        self.order(key, false)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서다.
        unsafe { call!(class, post_mouse_event)(doc.raw, kind, x, y, count, buttons, modifier) };
        Ok(())
    }

    /// IME 조합 입력. `end`가 아니면 `text`가 조합 중인 글(밑줄로 보임), `end`면 확정한다.
    pub fn ext_text(&mut self, key: u64, end: bool, text: &str) -> LokResult<()> {
        self.order(key, true)?;
        let text = c_string(text)?;
        let kind = if end {
            ffi::EXT_TEXTINPUT_END
        } else {
            ffi::EXT_TEXTINPUT
        };
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서이고 문자열은 호출 동안 살아 있다.
        unsafe {
            call!(class, post_window_ext_text_input_event)(doc.raw, 0, kind, text.as_ptr());
        }
        Ok(())
    }

    /// `.uno:` 명령. `args`는 LOK의 JSON 인자.
    pub fn uno(&mut self, key: u64, command: &str, args: Option<&str>) -> LokResult<()> {
        self.order(key, false)?;
        self.dispatch(key, command, args)
    }

    fn dispatch(&mut self, key: u64, command: &str, args: Option<&str>) -> LokResult<()> {
        let command = c_string(command)?;
        let args = args.map(c_string).transpose()?;
        let (doc, class) = self.activate(key)?;
        let args = args.as_ref().map_or(std::ptr::null(), |a| a.as_ptr());
        // SAFETY: activate가 확인한 문서이고 문자열은 호출 동안 살아 있다.
        unsafe { call!(class, post_uno_command)(doc.raw, command.as_ptr(), args, false) };
        Ok(())
    }

    /// 고른 글을 `mime` 형식으로. 고른 것이 없으면 빈 글.
    pub fn selection(&mut self, key: u64, mime: &str) -> LokResult<String> {
        let mime = c_string(mime)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서다. 쓰지 않는 used-mime은 null로 둔다.
        let text = unsafe {
            call!(class, get_text_selection)(doc.raw, mime.as_ptr(), std::ptr::null_mut())
        };
        Ok(self.take_string(text))
    }

    pub fn paste(&mut self, key: u64, mime: &str, data: &[u8]) -> LokResult<bool> {
        let mime = c_string(mime)?;
        // 붙이기는 바로 실행된다 — 앞서 보낸 키·명령이 먼저 반영돼야 한다.
        self.order(key, false)?;
        self.settle(key)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서이고 data는 길이만큼 살아 있다.
        let pasted = unsafe {
            call!(class, paste)(doc.raw, mime.as_ptr(), data.as_ptr().cast(), data.len())
        };
        if !pasted {
            crate::log_dw(&format!("office paste failed: {}", self.last_error()));
        }
        Ok(pasted)
    }

    /// 명령이 가진 값(글꼴 목록·머리글 등)의 JSON.
    pub fn command_values(&mut self, key: u64, command: &str) -> LokResult<String> {
        let command = c_string(command)?;
        let (doc, class) = self.activate(key)?;
        // SAFETY: activate가 확인한 문서다.
        let text = unsafe { call!(class, get_command_values)(doc.raw, command.as_ptr()) };
        Ok(self.take_string(text))
    }

    pub fn close(&mut self, key: u64) {
        let Some(doc) = self.docs.remove(&key) else {
            return;
        };
        // 닫는 문서의 뷰가 현재 뷰인 채로 닫으면 그 뒤 다른 글 문서의 PDF 내보내기에서
        // LibreOffice 26.8이 프로세스째 죽는다. 남는 문서의 뷰로 먼저 옮긴다.
        if let Some(&other) = self.docs.keys().next() {
            let _ = self.activate(other);
        }
        // SAFETY: 표에서 뺀 문서를 한 번만 닫는다. 콜백을 먼저 끊고 context를 놓는다.
        unsafe {
            let class = &*(*doc.raw).class;
            if let Some(register) = class.register_callback {
                register(doc.raw, None, std::ptr::null_mut());
            }
            if let Some(destroy) = class.destroy {
                destroy(doc.raw);
            }
        }
        drop(doc.context);
        let _ = std::fs::remove_dir_all(&doc.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_write_is_told_apart_from_other_file_errors() {
        let code = |code, kind: std::io::ErrorKind| failed(code, &kind.into()).0;
        assert_eq!(
            code("io", std::io::ErrorKind::PermissionDenied),
            "write_denied"
        );
        assert_eq!(code("io", std::io::ErrorKind::NotFound), "io");
        assert_eq!(
            code("save_failed", std::io::ErrorKind::PermissionDenied),
            "save_failed"
        );
    }

    #[test]
    fn rectangles_and_payloads() {
        assert_eq!(parse_rect("1, 2, 3, 4"), Some([1, 2, 3, 4]));
        assert_eq!(parse_rect("1, 2, 3, 4, 0"), Some([1, 2, 3, 4]));
        assert_eq!(parse_rect("EMPTY"), None);
        assert_eq!(parse_rect("EMPTY, 0"), None);
        assert_eq!(parse_rects("1, 2, 3, 4; 5, 6, 7, 8").len(), 2);
        assert!(parse_rects("").is_empty());
    }

    #[test]
    fn callback_payloads() {
        let rect = Some([1, 2, 3, 4]);
        for text in ["1, 2, 3, 4", r#"{"viewId":"0","rectangle":"1, 2, 3, 4"}"#] {
            assert_eq!(
                event(ffi::CALLBACK_VISIBLE_CURSOR, text),
                Some(DocEvent::Cursor { rect })
            );
        }
        assert_eq!(
            event(ffi::CALLBACK_CELL_CURSOR, "1, 2, 3, 4, 0, 0"),
            Some(DocEvent::Cell { rect })
        );
        assert_eq!(
            event(ffi::CALLBACK_GRAPHIC_SELECTION, "EMPTY"),
            Some(DocEvent::Graphic { rect: None })
        );
        assert_eq!(
            event(ffi::CALLBACK_TEXT_SELECTION, ""),
            Some(DocEvent::Selection { rects: vec![] })
        );
        assert_eq!(event(999, ""), None);
    }

    #[test]
    fn tile_pixels_become_straight_rgba() {
        // 반투명 파랑(BGRA 미리 곱함), 완전 투명, 불투명 빨강.
        let mut px = [128, 0, 0, 128, 9, 9, 9, 0, 0, 0, 255, 255];
        to_straight_rgba(&mut px, true);
        assert_eq!(px, [0, 0, 255, 128, 0, 0, 0, 0, 255, 0, 0, 255]);
    }

    #[test]
    fn pixels_outside_every_page_are_cleared() {
        // 4×2 픽셀, 한 픽셀이 10 twip. 쪽은 둘째 열부터 둘째 줄 앞까지와 넷째 열의 둘째 줄.
        let mut px = [255; 4 * 2 * 4];
        clear_outside(
            &mut px,
            4,
            [100, 0, 40, 20],
            &[[110, 0, 20, 10], [130, 10, 50, 50]],
        );
        let shown: Vec<bool> = px.chunks_exact(4).map(|p| p[3] != 0).collect();
        assert_eq!(shown, [false, true, true, false, false, false, false, true]);
    }

    #[test]
    fn paths_become_file_urls() {
        #[cfg(unix)]
        assert_eq!(
            file_url(Path::new("/a b/한.docx")),
            "file:///a%20b/%ED%95%9C.docx"
        );
        assert_eq!(
            windows_url(r"C:\a b\한.docx"),
            "file:///C:/a%20b/%ED%95%9C.docx"
        );
        assert_eq!(windows_url(r"\\?\C:\a.docx"), "file:///C:/a.docx");
        assert_eq!(windows_url(r"\\srv\a b"), "file://srv/a%20b");
        assert_eq!(windows_url(r"\\?\UNC\srv\a"), "file://srv/a");
    }
}
