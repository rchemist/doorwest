//! 홈 화면 보조 명령: 첫 쪽 그림(PNG)·보던 쪽 기록·문서 사실(AI 고침 횟수·이어 갈 대화),
//! Finder에서 보기, 기본 앱 설정(Launch Services), 소개 창 정보.
//! 화면(apps/desktop/src/home.ts)은 `recent_list`로 먼저 그리고, 이 명령들은 뒤에 불러 채운다.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager};

use crate::agent::{self, HomeSession};
use crate::store::{valid_id, StoreError};
use crate::AppState;

/// 첫 쪽 그림 한 장의 크기 상한(작은 PNG만 둔다).
const MAX_THUMB_BYTES: usize = 2 * 1024 * 1024;
/// 보던 쪽 기록을 이만큼만 둔다(오래된 것부터 버린다).
const MAX_VIEWS: usize = 500;

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn home_dir(app: &AppHandle) -> PathBuf {
    app.state::<AppState>().store.root().join("home")
}

// ── 첫 쪽 그림 ─────────────────────────────────────────────
fn thumb_path(dir: &Path, id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| dir.join("thumbs").join(format!("{id}.png")))
}

/// 문서 첫 쪽의 작은 PNG를 문서 아이디로 둔다(열 때·저장한 뒤 웹 화면이 뒤에서 보낸다).
#[tauri::command]
pub async fn home_thumb_save(app: AppHandle, id: String, b64: String) -> Result<(), StoreError> {
    let dir = home_dir(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let path = thumb_path(&dir, &id).ok_or(StoreError("not_found"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| StoreError("io"))?;
        if bytes.len() > MAX_THUMB_BYTES || !bytes.starts_with(b"\x89PNG") {
            return Err(StoreError("io"));
        }
        write_atomic(&path, &bytes)
    })
    .await
    .map_err(|_| StoreError("io"))?
}

/// 암호 문서는 첫 쪽 그림 대신 빈 파일을 둔다(홈이 자물쇠를 그린다). 앞서 둔 그림은 덮인다.
#[tauri::command]
pub async fn home_thumb_lock(app: AppHandle, id: String) -> Result<(), StoreError> {
    let dir = home_dir(&app);
    tauri::async_runtime::spawn_blocking(move || lock_thumb(&dir, &id))
        .await
        .map_err(|_| StoreError("io"))?
}

fn lock_thumb(dir: &Path, id: &str) -> Result<(), StoreError> {
    write_atomic(&thumb_path(dir, id).ok_or(StoreError("not_found"))?, b"")
}

/// 0.3.2까지는 암호 문서의 첫 쪽 그림도 남겼다. 한 번만 모두 지운다(다시 그려진다).
pub fn forget_old_thumbs(root: &Path) {
    let dir = root.join("home");
    let done = dir.join("thumbs-cleared");
    if done.exists() {
        return;
    }
    let cleared = match fs::remove_dir_all(dir.join("thumbs")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => fs::create_dir_all(&dir).and_then(|()| fs::write(&done, b"")),
    };
    // 못 지웠으면 표시를 남기지 않아 다음에 다시 지운다.
    if let Err(e) = cleared {
        crate::log_dw(&format!("thumbs clear failed os={:?}", e.raw_os_error()));
    }
}

/// 첫 쪽 그림(원시 PNG). 아직 없으면 `not_found`.
#[tauri::command]
pub async fn home_thumb_read(app: AppHandle, id: String) -> Result<Response, StoreError> {
    let dir = home_dir(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let path = thumb_path(&dir, &id).ok_or(StoreError("not_found"))?;
        fs::read(path).map(Response::new).map_err(|_| StoreError("not_found"))
    })
    .await
    .map_err(|_| StoreError("io"))?
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let parent = path.parent().ok_or(StoreError("io"))?;
    fs::create_dir_all(parent).map_err(|_| StoreError("io"))?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|_| StoreError("io"))?;
    fs::rename(&tmp, path).map_err(|_| {
        let _ = fs::remove_file(&tmp);
        StoreError("io")
    })
}

// ── 보던 쪽 ────────────────────────────────────────────────
#[derive(Serialize, Deserialize, Clone, Copy)]
struct View {
    page: u32,
    pages: u32,
    at: u64,
}

static VIEWS: Mutex<()> = Mutex::new(());

fn views_file(dir: &Path) -> PathBuf {
    dir.join("view.json")
}

fn load_views(dir: &Path) -> BTreeMap<String, View> {
    fs::read(views_file(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// 가장 오래된 기록부터 버려 `max`개로 줄인다.
fn trim_views(views: &mut BTreeMap<String, View>, max: usize) {
    while views.len() > max {
        let Some(oldest) = views.iter().min_by_key(|(_, v)| v.at).map(|(k, _)| k.clone()) else {
            return;
        };
        views.remove(&oldest);
    }
}

/// 마지막으로 본 쪽(1부터)과 전체 쪽 수를 적는다.
#[tauri::command]
pub async fn home_view_set(app: AppHandle, id: String, page: u32, pages: u32) -> Result<(), StoreError> {
    if !valid_id(&id) || page == 0 || pages == 0 {
        return Err(StoreError("not_found"));
    }
    let dir = home_dir(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = VIEWS.lock().unwrap();
        let mut views = load_views(&dir);
        views.insert(id, View { page, pages, at: now_secs() });
        trim_views(&mut views, MAX_VIEWS);
        let bytes = serde_json::to_vec(&views).map_err(|_| StoreError("io"))?;
        write_atomic(&views_file(&dir), &bytes)
    })
    .await
    .map_err(|_| StoreError("io"))?
}

// ── 이어서 하기 카드의 사실 ────────────────────────────────
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    page: Option<u32>,
    pages: Option<u32>,
    /// 남아 있는 AI 저장 버전 수.
    ai_edits: u32,
    session: Option<HomeSession>,
}

#[tauri::command]
pub async fn home_facts(app: AppHandle, id: String, path: String) -> Result<Facts, StoreError> {
    let dir = home_dir(&app);
    let store = app.state::<AppState>().store.clone();
    let session = agent::home_session(&app, &path);
    tauri::async_runtime::spawn_blocking(move || {
        let view = load_views(&dir).get(&id).copied();
        let ai_edits = store
            .versions(&id)
            .map(|v| v.iter().filter(|x| x.source == "ai").count() as u32)
            .unwrap_or(0);
        Ok(Facts {
            page: view.map(|v| v.page),
            pages: view.map(|v| v.pages),
            ai_edits,
            session,
        })
    })
    .await
    .map_err(|_| StoreError("io"))?
}

/// 파일이 아직 있는지(없으면 카드를 흐리게 그린다).
#[tauri::command]
pub async fn home_exists(paths: Vec<String>) -> Vec<bool> {
    tauri::async_runtime::spawn_blocking(move || paths.iter().map(|p| Path::new(p).is_file()).collect())
        .await
        .unwrap_or_default()
}

/// Finder에서 파일을 고른 채로 보여 준다.
#[tauri::command]
pub async fn home_reveal(path: String) -> Result<(), StoreError> {
    let p = Path::new(&path);
    if !p.is_absolute() || !p.exists() {
        return Err(StoreError("not_found"));
    }
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("explorer.exe");
        // explorer는 따옴표를 쉼표 뒤에만 받는다. 파일 이름에는 따옴표가 들 수 없다.
        c.raw_arg(format!("/select,\"{}\"", p.display()));
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(p);
        c
    };
    command
        .spawn()
        .map(drop)
        .map_err(|_| StoreError("io"))
}

// ── 바깥 링크 ──────────────────────────────────────────────
/// 소개 창과 새 버전 알림에서 열 수 있는 바깥 주소(이것만).
const LINKS: [&str; 4] = [
    "https://rchemist.io/doorwest",
    "https://rchemist.io/doorwest/privacy",
    "mailto:service@rchemist.io",
    "https://github.com/rchemist/doorwest/releases",
];

#[tauri::command]
pub fn open_link(url: String) -> Result<(), StoreError> {
    if !LINKS.contains(&url.as_str()) {
        return Err(StoreError("not_found"));
    }
    open_url(&url)
}

/// 시스템 브라우저(메일 주소는 메일 앱)로 연다. 화면이 준 주소는 `open_link`가 거른 것만 온다.
pub fn open_url(url: &str) -> Result<(), StoreError> {
    #[cfg(windows)]
    let mut command = {
        let mut c = std::process::Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(windows))]
    let mut command = std::process::Command::new("open");
    command
        .arg(url)
        .spawn()
        .map(drop)
        .map_err(|_| StoreError("io"))
}

// ── 소개 ───────────────────────────────────────────────────
#[derive(Serialize)]
pub struct AboutInfo {
    version: String,
    /// 번들의 CFBundleVersion. 번들 밖(개발 실행)이면 없다.
    build: Option<String>,
}

/// Info.plist(XML)에서 `<key>이름</key><string>값</string>`의 값.
fn plist_string(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("<key>{key}</key>"))?;
    let rest = &text[at..];
    let open = rest.find("<string>")? + "<string>".len();
    let close = rest[open..].find("</string>")?;
    let value = rest[open..open + close].trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[tauri::command]
pub fn about_info(app: AppHandle) -> AboutInfo {
    let plist = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(|c| c.join("Info.plist")))
        .and_then(|p| fs::read_to_string(p).ok());
    let from_plist = |key: &str| plist.as_deref().and_then(|t| plist_string(t, key));
    AboutInfo {
        version: from_plist("CFBundleShortVersionString")
            .unwrap_or_else(|| app.package_info().version.to_string()),
        build: from_plist("CFBundleVersion"),
    }
}

// ── 기본 앱 ────────────────────────────────────────────────
/// `.hwp`·`.hwpx`를 지금 여는 앱의 번들 아이디(없으면 None)와 이 앱의 번들 아이디.
#[derive(Serialize)]
pub struct HandlerStatus {
    hwp: Option<String>,
    hwpx: Option<String>,
    own: String,
}

#[cfg(target_os = "macos")]
mod launch_services {
    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_uniform_type_identifiers::UTType;

    /// 시스템이 사용자에게 바꿀지 묻는 동안 기다리는 한도.
    const CONSENT_WAIT: Duration = Duration::from_secs(120);

    type CFStringRef = *const c_void;
    const ROLES_ALL: u32 = 0xFFFF_FFFF;
    /// 이 앱이 문서 형식 선언에서 맡는 역할(편집기). 모든 역할로는 받아들여지지 않는 형식이 있다.
    const ROLES_EDITOR: u32 = 0x4;

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        static kUTTagClassFilenameExtension: CFStringRef;
        fn UTTypeCreatePreferredIdentifierForTag(
            tag_class: CFStringRef,
            tag: CFStringRef,
            conforming_to: CFStringRef,
        ) -> CFStringRef;
        fn LSCopyDefaultRoleHandlerForContentType(content_type: CFStringRef, role: u32) -> CFStringRef;
        fn LSSetDefaultRoleHandlerForContentType(content_type: CFStringRef, role: u32, handler: CFStringRef) -> i32;
    }

    fn cf(s: &NSString) -> CFStringRef {
        s as *const NSString as CFStringRef
    }

    /// 소유권을 넘겨받는다(CF의 Create·Copy 규칙: 부른 쪽이 해제한다). NSString과 CFString은 이어져 있다.
    unsafe fn owned(ptr: CFStringRef) -> Option<String> {
        let s: Retained<NSString> = Retained::from_raw(ptr as *mut NSString)?;
        Some(s.to_string())
    }

    /// 확장자의 내용 형식 아이디(UTI).
    fn content_type(ext: &str) -> Option<Retained<NSString>> {
        let tag = NSString::from_str(ext);
        unsafe {
            let ptr = UTTypeCreatePreferredIdentifierForTag(kUTTagClassFilenameExtension, cf(&tag), std::ptr::null());
            Retained::from_raw(ptr as *mut NSString)
        }
    }

    /// 편집기 역할의 기본 앱(없으면 모든 역할의 것).
    pub fn handler_of(ext: &str) -> Option<String> {
        let ty = content_type(ext)?;
        unsafe {
            owned(LSCopyDefaultRoleHandlerForContentType(cf(&ty), ROLES_EDITOR))
                .or_else(|| owned(LSCopyDefaultRoleHandlerForContentType(cf(&ty), ROLES_ALL)))
        }
    }

    /// 성공하면 Ok. 실패하면 OSStatus(내용 형식을 못 찾으면 0).
    pub fn set_handler(ext: &str, bundle_id: &str) -> Result<(), i32> {
        let Some(ty) = content_type(ext) else { return Err(0) };
        let id = NSString::from_str(bundle_id);
        // 모든 역할로 먼저, 안 되면 이 앱이 선언한 편집기 역할로만.
        let mut last = 0;
        for roles in [ROLES_ALL, ROLES_EDITOR] {
            match unsafe { LSSetDefaultRoleHandlerForContentType(cf(&ty), roles, cf(&id)) } {
                0 => {
                    if handler_of(ext).is_some_and(|h| h.eq_ignore_ascii_case(bundle_id)) {
                        return Ok(());
                    }
                    last = -1;
                }
                status => last = status,
            }
        }
        // 다른 앱이 형식을 선언한 Mac에서는 위 호출이 성공이라 답하고도 바꾸지 않는다.
        if set_with_workspace(&ty) && settled(ext, bundle_id) {
            return Ok(());
        }
        Err(last)
    }

    /// 시스템이 필요하면 사용자에게 묻고 바꾼다. 앱 번들이 아닌 개발 실행 파일이면 하지 않는다.
    fn set_with_workspace(ty: &NSString) -> bool {
        let app = NSBundle::mainBundle().bundleURL();
        if !app.pathExtension().is_some_and(|e| e.to_string() == "app") {
            return false;
        }
        let Some(ty) = UTType::typeWithIdentifier(ty) else { return false };
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            let _ = tx.send(error.is_null());
        });
        NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL_toOpenContentType_completionHandler(
            &app,
            &ty,
            Some(&done),
        );
        rx.recv_timeout(CONSENT_WAIT).unwrap_or(false)
    }

    /// 바뀐 값이 조회에 보일 때까지 잠깐 기다린다.
    fn settled(ext: &str, bundle_id: &str) -> bool {
        (0..10).any(|_| {
            let set = handler_of(ext).is_some_and(|h| h.eq_ignore_ascii_case(bundle_id));
            if !set {
                std::thread::sleep(Duration::from_millis(200));
            }
            set
        })
    }
}

/// Windows는 앱이 기본 앱을 바꿀 수 없다. 지금 여는 실행 파일을 읽고, 바꾸는 것은 설정 앱에 맡긴다.
#[cfg(windows)]
mod launch_services {
    use windows_sys::Win32::UI::Shell::{AssocQueryStringW, ASSOCSTR_EXECUTABLE};

    /// 설치 파일(windows/hooks.nsh)이 RegisteredApplications에 적는 이름.
    const SETTINGS: &str = "ms-settings:defaultapps?registeredAppUser=DoorWest";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    pub fn handler_of(ext: &str) -> Option<String> {
        let ext = wide(&format!(".{ext}"));
        let mut out = [0u16; 1024];
        let mut len = out.len() as u32;
        // SAFETY: 입력은 NUL로 끝나는 UTF-16이고 출력 길이를 함께 넘긴다.
        let hr = unsafe {
            AssocQueryStringW(0, ASSOCSTR_EXECUTABLE, ext.as_ptr(), std::ptr::null(), out.as_mut_ptr(), &mut len)
        };
        (hr == 0 && len > 1).then(|| String::from_utf16_lossy(&out[..len as usize - 1]))
    }

    pub fn open_settings() -> std::io::Result<()> {
        std::process::Command::new("explorer.exe").arg(SETTINGS).spawn().map(drop)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod launch_services {
    pub fn handler_of(_: &str) -> Option<String> {
        None
    }
    pub fn set_handler(_: &str, _: &str) -> Result<(), i32> {
        Err(0)
    }
}

/// 이 앱을 가리키는 값: macOS는 번들 아이디, Windows는 실행 파일 경로.
fn own_handler(app: &AppHandle) -> String {
    if cfg!(windows) {
        std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        app.config().identifier.clone()
    }
}

fn handler_status(app: &AppHandle) -> HandlerStatus {
    HandlerStatus {
        hwp: launch_services::handler_of("hwp"),
        hwpx: launch_services::handler_of("hwpx"),
        own: own_handler(app),
    }
}

#[tauri::command]
pub async fn default_handler_status(app: AppHandle) -> HandlerStatus {
    tauri::async_runtime::spawn_blocking(move || handler_status(&app))
        .await
        .unwrap_or(HandlerStatus { hwp: None, hwpx: None, own: String::new() })
}

/// 사용자가 단추를 눌렀을 때만 부른다. 바꾼 뒤의 상태를 돌려준다(성공은 화면이 그 상태로 판정한다).
/// Windows에서는 설정 앱의 기본 앱 화면을 열고 지금 상태를 돌려준다.
#[cfg(windows)]
#[tauri::command]
pub async fn default_handler_set(app: AppHandle) -> Result<HandlerStatus, StoreError> {
    tauri::async_runtime::spawn_blocking(move || {
        launch_services::open_settings().map_err(|_| StoreError("io"))?;
        Ok(handler_status(&app))
    })
    .await
    .map_err(|_| StoreError("io"))?
}

#[cfg(not(windows))]
#[tauri::command]
pub async fn default_handler_set(app: AppHandle) -> Result<HandlerStatus, StoreError> {
    tauri::async_runtime::spawn_blocking(move || {
        let own = app.config().identifier.clone();
        let mut failed = false;
        for ext in ["hwp", "hwpx"] {
            let result = launch_services::set_handler(ext, &own);
            crate::log_dw(&format!("default_handler_set ext={ext} app={own} result={result:?}"));
            failed |= result.is_err();
        }
        if failed {
            return Err(StoreError("io"));
        }
        Ok(handler_status(&app))
    })
    .await
    .map_err(|_| StoreError("io"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_thumbs_are_forgotten_once_and_a_locked_one_is_empty() {
        let root = std::env::temp_dir().join(format!("dw-thumbs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("home");
        let path = thumb_path(&dir, "ab12").unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"page").unwrap();
        forget_old_thumbs(&root);
        assert!(!path.exists());
        lock_thumb(&dir, "ab12").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"");
        // 두 번째 시작은 새 그림을 건드리지 않는다.
        forget_old_thumbs(&root);
        assert!(path.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn thumbs_are_only_kept_under_hex_ids() {
        let dir = Path::new("/d");
        assert_eq!(thumb_path(dir, "00ab12").unwrap(), Path::new("/d/thumbs/00ab12.png"));
        assert!(thumb_path(dir, "../x").is_none());
        assert!(thumb_path(dir, "untitled-1").is_none());
        assert!(thumb_path(dir, "").is_none());
    }

    #[test]
    fn the_oldest_views_are_dropped_first() {
        let mut views = BTreeMap::new();
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            views.insert(id.to_string(), View { page: 1, pages: 2, at: 10 - i as u64 });
        }
        trim_views(&mut views, 2);
        assert!(views.contains_key("a") && views.contains_key("b") && !views.contains_key("c"));
    }

    #[test]
    fn plist_values_are_read_by_key() {
        let text = "<dict><key>CFBundleVersion</key>\n  <string> 42 </string><key>CFBundleShortVersionString</key><string>0.3.0</string></dict>";
        assert_eq!(plist_string(text, "CFBundleVersion").as_deref(), Some("42"));
        assert_eq!(plist_string(text, "CFBundleShortVersionString").as_deref(), Some("0.3.0"));
        assert_eq!(plist_string(text, "Nope"), None);
    }

    #[test]
    fn only_the_listed_links_open() {
        assert!(open_link("https://evil.example/".into()).is_err());
        assert!(open_link("file:///etc/passwd".into()).is_err());
    }
}
