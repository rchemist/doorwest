//! 도어웨스트 모바일 셸.
//!
//! 공유·연결 프로그램으로 받은 파일은 Android 쪽(MainActivity)이 앱 전용 폴더의
//! `incoming/`에 복사해 둔다. 부팅 직후 웹 화면이 `import_incoming`으로 그 파일을
//! 문서 폴더 `docs/<id>/`로 옮겨 작업 사본을 만들고, 앱 안 파일 선택기로 고른
//! 문서는 `import_bytes`로 들어온다. 홈의 최근 문서 목록은 `docs/` 기준이며,
//! 고친 내용은 `save_doc`이 작업 사본에 덮어쓴다.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::ipc::Response;
use tauri::Manager;

#[cfg(target_os = "ios")]
mod ios;
// macOS 판: Finder 열기·끌어 놓기·저장 패널(화면은 모바일과 같다).
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "ios")]
mod ios_scan;
#[cfg(target_os = "ios")]
mod ios_calendar;
#[cfg(target_os = "ios")]
mod ios_speech;
// AI 연결의 네이티브 층. iOS에서는 이 파일이 전부(Keychain·ureq HTTP)이고,
// 다른 판에서는 순수 로직(호스트 시험 `cargo test --lib`)과 스텁만 남는다 —
// Android 웹은 DoorWestAi 다리(AiBridge.kt)를 쓴다.
mod ios_ai;

// 종이 스캔 글자 인식의 iOS 층. 좌표 바꿈·경로 검사만 호스트에서 시험하고
// Vision 호출은 iOS에만 둔다 — Android는 ScanBridge.kt가 ML Kit으로 웹에 바로 답한다.
mod ios_ocr;

// 종이 스캔 자체 촬영의 iOS 카메라 다리. AVFoundation 미리보기·프레임·사진.
// 안드로이드는 CameraBridge.kt가 같은 계약(scan-camera.ts)을, 그 밖의 판은 이 모듈의
// 대체 응답(unavailable)이 카메라 없는 흐름을 맡는다.
mod ios_camera;

// 종이 스캔 휜 종이 펴기의 Rust 층. iOS·Android 양쪽에서 같은 코드로 돈다.
mod dewarp;
// 종이 스캔 다듬기의 Rust 층. 편 뒤 그늘·조명 얼룩·색조를 지우고 글자를 또렷하게 한다.
mod enhance;
// 종이 촬영(F11c, R15)의 Rust 층. 프레임·사진의 쪽 윤곽 찾기와 원근 자르기.
// 순수 Rust라 Tauri 없이도 부른다(W3에서 Android JNI 진입이 이 함수를 쓴다).
mod capture;
#[cfg(target_os = "android")]
mod capture_jni;
// 책 두 쪽 나누기의 Rust 층. 펼침 사진의 가운데 접힘 찾기와 두 사진 가르기.
mod book;
mod convert;
// 정밀 펴기의 모형(UVDoc) 층. 받는 주소·해시는 이 안에 하나만 있다.
mod dewarp_ml;
mod store_version;

// 홈 목록의 폴더·썸네일의 저장 계약. folders.json과 폴더 명령은 이 안에,
// 문서 메타의 folder·thumb 필드와 썸네일 저장·읽기는 문서 저장소 절에 둔다.
mod folders;

mod native_i18n;

static FILES_DIR: OnceLock<PathBuf> = OnceLock::new();

pub(crate) fn files_dir() -> &'static PathBuf {
    FILES_DIR.get().expect("files dir not initialised")
}

/// 앱 설정 언어(ko면 한국어, 그 외 영어). 웹 부팅 때 `set_app_locale`으로 들어오고,
/// 설정에서 바꾸면 그때 바뀐다. 네이티브가 만드는 문구는 시스템 언어가 아니라 이 값을 따른다.
static APP_LOCALE: Mutex<Option<String>> = Mutex::new(None);

/// 시스템 선호 언어 코드(정규화 전 원형). 못 읽으면 "ko"(기존 예비 규칙과 같다).
/// iOS는 `NSLocale` 선호 언어 첫 값, Android는 `LANG` 환경 변수다.
fn system_lang() -> String {
    #[cfg(target_os = "ios")]
    {
        ios::system_lang()
    }
    #[cfg(target_os = "android")]
    {
        for key in ["LANG", "LANGUAGE"] {
            if let Ok(v) = std::env::var(key) {
                let v = v.trim().to_string();
                if !v.is_empty() {
                    return v;
                }
            }
        }
        "ko".to_string()
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        "ko".to_string()
    }
}

/// 시스템 선호 언어가 ko로 시작하는지. 설정 값이 아직 없을 때의 예비 규칙이다.
// user_err는 이제 native_i18n::pick을 쓰므로 평소 빌드에서는 닿지 않는다(시험용으로 둔다).
#[allow(dead_code)]
fn system_is_ko() -> bool {
    #[cfg(target_os = "ios")]
    {
        ios::system_is_ko()
    }
    #[cfg(target_os = "android")]
    {
        // JNI 없이 읽을 수 있는 단서는 환경 변수뿐이다. 보통 비어 있어 그때는 한국어(기존 동작).
        for key in ["LANG", "LANGUAGE"] {
            if let Ok(v) = std::env::var(key) {
                let v = v.trim().to_lowercase();
                if v.is_empty() {
                    continue;
                }
                return v.starts_with("ko");
            }
        }
        true
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        true
    }
}

/// 앱 설정 언어가 한국어인지. 설정 값이 있으면 그것, 없으면 시스템 규칙.
// user_err는 이제 native_i18n::pick을 쓰므로 평소 빌드에서는 닿지 않는다(시험용으로 둔다).
#[allow(dead_code)]
fn app_is_ko() -> bool {
    if let Ok(g) = APP_LOCALE.lock() {
        if let Some(v) = g.as_deref() {
            return v.trim().to_lowercase().starts_with("ko");
        }
    }
    system_is_ko()
}

/// 사용자에게 닿을 수 있는 오류 문구. 저장된 앱 언어(없으면 시스템 언어)에 맞춘다.
/// ko면 기존 한국어 그대로(바이트 동일), en·모르는 언어면 영어, 그 밖 8개 언어면
/// `native_i18n` 표에서 찾고 없으면 영어다.
fn user_err(ko: &str, en: &str) -> String {
    native_i18n::pick(ko, en)
}

/// 지금 쓸 언어 코드. 설정 값이 있으면 그것, 없으면 시스템 언어다.
pub(crate) fn current_lang() -> String {
    if let Ok(g) = APP_LOCALE.lock() {
        if let Some(v) = g.as_deref() {
            return v.to_string();
        }
    }
    system_lang()
}

/// 앱 설정 언어를 네이티브에 알린다. 웹 부팅 때 한 번, 설정에서 바꾸면 그때 부른다.
/// Rust는 메모리에 두고, Android Kotlin 다리는 같은 앱 폴더의 `applocale` 파일로 읽는다.
#[tauri::command]
fn set_app_locale(locale: String) {
    let v = locale.trim().to_string();
    let _ = fs::write(files_dir().join("applocale"), &v);
    if let Ok(mut g) = APP_LOCALE.lock() {
        *g = Some(v);
    }
}

/// 부팅 후 경과 시간(ms). Android `SystemClock.elapsedRealtime()`과 같은 시계다.
fn boottime_ms() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    #[cfg(any(target_os = "android", target_os = "linux"))]
    let clock = libc::CLOCK_BOOTTIME;
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    let clock = libc::CLOCK_MONOTONIC;
    unsafe { libc::clock_gettime(clock, &mut ts) };
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}

#[cfg(target_os = "android")]
fn log_s0(msg: &str) {
    use std::ffi::CString;
    #[link(name = "log")]
    extern "C" {
        fn __android_log_write(prio: libc::c_int, tag: *const libc::c_char, text: *const libc::c_char) -> libc::c_int;
    }
    let tag = CString::new("S0").unwrap();
    let text = CString::new(msg.replace('\0', "")).unwrap();
    unsafe { __android_log_write(4, tag.as_ptr(), text.as_ptr()) };
}

#[cfg(target_os = "ios")]
fn log_s0(msg: &str) {
    // stderr는 기기 로그에 남지 않는다 — syslog는 통합 로그(Console·idevicesyslog)로 간다.
    let text = std::ffi::CString::new(format!("S0 {}", msg.replace('\0', ""))).unwrap_or_default();
    unsafe { libc::syslog(libc::LOG_NOTICE, c"%s".as_ptr(), text.as_ptr()) };
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn log_s0(msg: &str) {
    eprintln!("S0 {msg}");
}

#[tauri::command]
fn mark(label: String) {
    log_s0(&format!("mark {label} boot={}", boottime_ms()));
}

// ── 문서 저장소 ──────────────────────────────────────────────
// 문서 하나는 docs/<id>/ 폴더 하나다.
//   doc.<확장자>  작업 사본 — 화면이 열고 고치는 대상
//   orig.<확장자> 받은 그대로의 원본 (되돌려 쓸 때를 위해 남겨 둔다)
//   thumb.jpg     첫 쪽 썸네일. 없으면 아직 만들지 않은 문서다
//   meta.json     {id, name, source, opened_at, modified_at, size, hash, favorite,
//                  folder, thumb}
// 폴더 목록은 이 자리의 folders.json에 남는다 — 폴더 코드는 folders.rs다.

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct DocMeta {
    pub(crate) id: String,
    name: String,
    /// "share" 공유·연결 프로그램으로 받음 · "picker" 앱 안에서 파일을 골라 열음
    source: String,
    opened_at: u64,
    modified_at: u64,
    size: u64,
    /// orig 바이트의 SHA-256(16진수). 같은 파일을 다시 받았을 때 걸러 내는 데 쓴다.
    /// 예전 문서의 meta.json에는 이 필드가 없어 None이고, 그때는 비교하는 길에 계산해 새겨 둔다.
    #[serde(skip_serializing_if = "Option::is_none")]
    hash: Option<String>,
    /// 홈 목록 위 즐겨찾기 칸에 보여 줄 문서인지. 예전 meta.json에는 이 필드가
    /// 없으므로 기본 false로 읽는다.
    #[serde(default)]
    favorite: bool,
    /// 이 문서가 속한 폴더의 id. 없거나(예전 메타) 폴더가 지워졌으면 맨 위로
    /// 본다. 폴더가 지워졌으면 목록을 읽는 길에 없어진다(게으른 정리).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) folder: Option<String>,
    /// 썸네일(docs/<id>/thumb.jpg)을 만든 때(ms). 없으면 아직 썸네일이 없다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thumb: Option<u64>,
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// id는 16진수·숫자만 받는다. 폴더 이름 조각으로 쓰이므로 `..`·`/` 따위를
/// 문자 단계에서 원천적으로 막는다.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 새 문서 id: 열 때의 밀리초 시각 + 같은 시각의 나노초 끝자리. 겹칠 일이 거의 없고
/// 16진수뿐이라 valid_id를 그대로 통과한다.
pub(crate) fn new_id() -> String {
    // 시계 눈금이 거칠어 연달아 부르면 같은 값이 나올 수 있다. 지난 값보다 늘 1ns 이상 크게 해 겹치지 않게 한다.
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    let n = match LAST.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |last| Some(now.max(last + 1))) {
        Ok(last) => now.max(last + 1),
        Err(last) => last + 1,
    };
    format!("{:x}{:08x}", n / 1_000_000, (n % 1_000_000_000) as u32)
}

/// 문서 이름에서 마지막 경로 구성요소만 남긴다.
fn base_name(name: &str) -> io::Result<String> {
    Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, user_err("파일 이름이 올바르지 않습니다", "This file name is not valid.")))
}

/// 문서 이름에서 확장자를 골라낸다. 파일 이름 조각으로 쓸 수 있게 영숫자만 남긴다.
fn doc_ext(name: &str) -> String {
    match name.to_lowercase().rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            ext.to_string()
        }
        _ => String::new(),
    }
}

/// 문서 이름에서 만든 사본 파일 이름. "doc.hwp"·"orig.hwpx" 따위.
fn copy_names(name: &str, prefix: &str) -> String {
    let ext = doc_ext(name);
    if ext.is_empty() { prefix.to_string() } else { format!("{prefix}.{ext}") }
}

pub(crate) fn doc_dir(base: &Path, id: &str) -> PathBuf {
    base.join("docs").join(id)
}

pub(crate) fn read_meta(dir: &Path) -> Option<DocMeta> {
    serde_json::from_slice(&fs::read(dir.join("meta.json")).ok()?).ok()
}

/// 같은 폴더의 임시 파일에 쓰고 fsync한 뒤 이름을 바꿔 덮는다. 쓰는 도중 끊겨도 옛 파일이 그대로 남는다.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

pub(crate) fn write_meta(dir: &Path, meta: &DocMeta) -> io::Result<()> {
    write_atomic(&dir.join("meta.json"), &serde_json::to_vec(meta)?)
}

/// 바이트의 SHA-256을 16진수 문자열로. 같은 파일을 다시 받았는지 가리는 기준이다.
fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// 같은 이름에 orig 바이트까지 같은 문서를 찾는다. 같은 파일을 다시 받으면 폴더를
/// 새로 만들지 않기 위함이다. 크기부터 비교하고(바이트 수가 다르면 같은 파일일 수
/// 없다) 해시가 같을 때만 같은 문서로 본다. 해시는 meta.json의 것을 쓰고, 없던
/// 예전 문서는 orig을 읽어 지금 계산해 새겨 둔다. 이름이 다르면 바이트가 같아도
/// 여기서 걸리지 않는다. 여러 개 걸리면 가장 최근에 쓰던 문서를 돌려준다.
fn find_duplicate_doc(base: &Path, name: &str, bytes: &[u8]) -> Option<DocMeta> {
    let want_hash = sha256_hex(bytes);
    let mut hit: Option<DocMeta> = None;
    let entries = fs::read_dir(base.join("docs")).ok()?;
    for entry in entries.filter_map(|e| e.ok()) {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(meta) = read_meta(&dir) else { continue };
        if meta.name != name {
            continue;
        }
        let orig = dir.join(copy_names(name, "orig"));
        // meta.size는 작업 사본을 고친 뒤에는 orig과 어긋나므로 orig 파일 크기를 직접 본다.
        let Ok(orig_size) = fs::metadata(&orig).map(|m| m.len()) else {
            continue;
        };
        if orig_size != bytes.len() as u64 {
            continue;
        }
        let (same, meta) = match meta.hash.as_deref() {
            Some(saved) => (saved == want_hash, meta),
            None => {
                let Ok(orig_bytes) = fs::read(&orig) else { continue };
                let orig_hash = sha256_hex(&orig_bytes);
                let same = orig_hash == want_hash;
                // 계산해 둔 해시는 다음 비교를 위해 meta.json에 남긴다.
                let mut meta = meta;
                meta.hash = Some(orig_hash);
                let _ = write_meta(&dir, &meta);
                (same, meta)
            }
        };
        if same {
            let newer = hit.as_ref().is_none_or(|m| {
                m.modified_at.max(m.opened_at) < meta.modified_at.max(meta.opened_at)
            });
            if newer {
                hit = Some(meta);
            }
        }
    }
    hit
}

/// 새 문서 폴더를 만든다. 작업 사본과 원본을 나란히 두고 meta.json을 남긴다.
/// 같은 이름의 같은 바이트를 이미 받은 문서가 있으면 폴더를 새로 만들지 않고
/// 그 문서의 opened_at만 지금으로 고쳐 돌려준다(목록 맨 위로 올라가고, 사용자가
/// 고쳐 둔 작업 사본이 그대로 열린다).
pub(crate) fn create_doc_at(base: &Path, raw_name: &str, source: &str, bytes: &[u8]) -> io::Result<DocMeta> {
    let name = base_name(raw_name)?;
    if let Some(mut old) = find_duplicate_doc(base, &name, bytes) {
        old.opened_at = now_ms();
        write_meta(&doc_dir(base, &old.id), &old)?;
        return Ok(old);
    }
    let dir = doc_dir(base, &new_id());
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(copy_names(&name, "doc")), bytes)?;
    fs::write(dir.join(copy_names(&name, "orig")), bytes)?;
    let now = now_ms();
    let meta = DocMeta {
        id: dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        name,
        source: source.to_string(),
        opened_at: now,
        modified_at: now,
        size: bytes.len() as u64,
        hash: Some(sha256_hex(bytes)),
        favorite: false,
        // 새 문서는 맨 위에 받는다. 폴더 화면에서 만든 문서를 그 폴더에 넣는
        // 일은 웹이 만든 뒤 move_docs로 한다.
        folder: None,
        thumb: None,
    };
    write_meta(&dir, &meta)?;
    Ok(meta)
}

/// 작업 사본을 덮어써 저장하고 modified_at·size를 고친다. 저장한 경로를 돌려준다.
fn save_doc_at(base: &Path, id: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let dir = doc_dir(base, id);
    let mut meta = read_meta(&dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, user_err("문서를 찾을 수 없습니다", "Cannot find the document.")))?;
    let path = dir.join(copy_names(&meta.name, "doc"));
    write_atomic(&path, bytes)?;
    meta.modified_at = now_ms();
    meta.size = bytes.len() as u64;
    write_meta(&dir, &meta)?;
    Ok(path)
}

/// 작업 사본의 raw 바이트.
fn read_doc_at(base: &Path, id: &str) -> io::Result<Vec<u8>> {
    let dir = doc_dir(base, id);
    let meta = read_meta(&dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, user_err("문서를 찾을 수 없습니다", "Cannot find the document.")))?;
    fs::read(dir.join(copy_names(&meta.name, "doc")))
}

/// 문서의 즐겨찾기를 넣거나 뺀다. meta.json의 favorite로 남아 앱을 다시 켜도 유지된다.
fn set_favorite_at(base: &Path, id: &str, on: bool) -> io::Result<()> {
    let dir = doc_dir(base, id);
    let mut meta = read_meta(&dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, user_err("문서를 찾을 수 없습니다", "Cannot find the document.")))?;
    meta.favorite = on;
    write_meta(&dir, &meta)
}

/// 문서 폴더째로 지운다(작업 사본·원본·썸네일 모두).
pub(crate) fn delete_doc_at(base: &Path, id: &str) -> io::Result<()> {
    let dir = doc_dir(base, id);
    if dir.is_dir() {
        fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// docs/ 아래 모든 문서 메타(정렬 없음). 폴더 코드(folders.rs)에서도 쓴다.
pub(crate) fn all_doc_metas(base: &Path) -> Vec<DocMeta> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(base.join("docs")) {
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if path.is_dir() {
                if let Some(meta) = read_meta(&path) {
                    out.push(meta);
                }
            }
        }
    }
    out
}

/// 최근 문서 목록. 고치거나 연 시각이 가장 새로운 문서가 앞에 온다. 메타에 남은
/// 지워진 폴더 id는 맨 위(None)로 정리한다.
fn list_docs_at(base: &Path) -> Vec<DocMeta> {
    let mut out = all_doc_metas(base);
    folders::normalize_doc_folders(base, &mut out);
    out.sort_by_key(|m| std::cmp::Reverse(m.modified_at.max(m.opened_at)));
    out
}

// ── 썸네일 ─────────────────────────────────────────────

/// 썸네일의 크기 한도(200KB). JPEG 바이트만 받는다.
const THUMB_MAX_BYTES: usize = 200 * 1024;

/// 문서 첫 쪽의 썸네일을 `docs/<id>/thumb.jpg`로 남긴다. JPEG(FF D8)만, 200KB까지
/// 받는다. 저장하면 메타의 thumb을 지금 시각으로 새긴다(목록은 이 값으로 썸네일이
/// 있는지 알아본다). 만드는 일(그리기·JPEG 인코딩)은 웹이 하고, 여기는 검사와
/// 저장만 한다.
fn save_thumb_at(base: &Path, id: &str, bytes: &[u8]) -> folders::StoreResult<()> {
    if bytes.len() > THUMB_MAX_BYTES {
        return Err(folders::StoreError::new("too_large"));
    }
    if bytes.len() < 2 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err(folders::StoreError::new("bad_image"));
    }
    let dir = doc_dir(base, id);
    let mut meta = read_meta(&dir).ok_or_else(|| folders::StoreError::new("not_found"))?;
    write_atomic(&dir.join("thumb.jpg"), bytes)?;
    meta.thumb = Some(now_ms());
    write_meta(&dir, &meta)?;
    Ok(())
}

/// 문서의 썸네일 바이트. 아직 없으면 None.
fn read_thumb_at(base: &Path, id: &str) -> io::Result<Option<Vec<u8>>> {
    match fs::read(doc_dir(base, id).join("thumb.jpg")) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

// ── 명령 ────────────────────────────────────────────────────

/// 받는 도중 파일의 이름 머리. 복사가 끝나 이름이 바뀌기 전까지 가져오기·비우기에서 빠진다.
const INCOMING_PART_PREFIX: &str = ".part-";

fn is_incoming_part(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(INCOMING_PART_PREFIX))
}

/// 가장 최근에 받은 파일 경로(복사가 끝난 것만). 없으면 None.
fn latest_incoming_in(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file() && !is_incoming_part(&e.path()))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn latest_incoming() -> Option<PathBuf> {
    latest_incoming_in(&files_dir().join("incoming"))
}

/// incoming/에 받아 둔 파일을 새 문서로 옮긴다. 받은 바이트는 orig 사본으로 그대로
/// 남고, 옮긴 뒤 incoming/은 비운다. 받은 파일이 없으면 None.
#[tauri::command]
fn import_incoming() -> Option<DocMeta> {
    // iOS: 처음 켤 때 넘겨받은 문서는 이벤트 없이 Inbox에만 있을 수 있다.
    #[cfg(target_os = "ios")]
    ios::sweep_inbox();
    let path = latest_incoming()?;
    let bytes = match fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            log_s0(&format!("import failed read: {e}"));
            return None;
        }
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match create_doc_at(files_dir(), &name, "share", &bytes) {
        Ok(meta) => {
            if let Ok(entries) = fs::read_dir(files_dir().join("incoming")) {
                for entry in entries.filter_map(|e| e.ok()) {
                    // 지금 받는 중인 다음 문서(.part-)는 건드리지 않는다.
                    if !is_incoming_part(&entry.path()) {
                        let _ = fs::remove_file(entry.path());
                    }
                }
            }
            log_s0(&format!("imported {} id={} bytes={}", meta.name, meta.id, meta.size));
            Some(meta)
        }
        Err(e) => {
            log_s0(&format!("import failed: {e}"));
            None
        }
    }
}

/// Android 웹뷰는 IPC 요청 본문(바이트)을 Rust로 넘기지 못하고 JSON으로만 보내므로
/// 문서 바이트는 base64 문자열로 받는다.
fn decode_b64(b64: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(b64.as_bytes()).map_err(|e| e.to_string())
}

/// 앱 안 파일 선택기로 고른 문서를 새 문서로 넣는다.
/// 무거운 일(디코드·해시·디스크)은 UI 스레드를 막지 않게 블로킹 풀에서 돈다.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn import_bytes(name: String, b64: String) -> Result<DocMeta, String> {
    blocking(move || {
        let bytes = decode_b64(&b64)?;
        create_doc_at(files_dir(), &name, "picker", &bytes).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn list_docs() -> Vec<DocMeta> {
    tauri::async_runtime::spawn_blocking(|| list_docs_at(files_dir())).await.unwrap_or_default()
}

/// 작업 사본의 raw 바이트.
#[tauri::command]
async fn read_doc(id: String) -> Result<Response, String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    blocking(move || read_doc_at(files_dir(), &id).map_err(|e| e.to_string())).await.map(Response::new)
}

/// 작업 사본을 덮어써 저장하고 그 절대 경로를 돌려준다.
#[tauri::command]
async fn save_doc(id: String, b64: String) -> Result<String, String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    blocking(move || {
        let bytes = decode_b64(&b64)?;
        let path = save_doc_at(files_dir(), &id, &bytes).map_err(|e| e.to_string())?;
        log_s0(&format!("saved {} bytes={}", path.display(), bytes.len()));
        Ok(path.display().to_string())
    })
    .await
}

/// 다른 앱으로 보낼 사본을 `out/<원래 이름>`으로 만든다. 받는 쪽에 보이는 파일 이름이
/// "doc.hwp"가 아니라 원래 이름이 되도록 한다. out/은 매번 비운다.
/// `name`을 주면 받는 쪽에 보일 이름을 그것으로 한다(보낼 때 이름 정리). 없으면 원래 이름.
#[tauri::command]
async fn share_copy(id: String, name: Option<String>) -> Result<String, String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    blocking(move || share_copy_blocking(id, name)).await
}

fn share_copy_blocking(id: String, name: Option<String>) -> Result<String, String> {
    let dir = doc_dir(files_dir(), &id);
    let meta = read_meta(&dir).ok_or(user_err("문서를 찾지 못했습니다", "Cannot find the document."))?;
    let out = files_dir().join("out");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let shown = name.as_deref().and_then(|n| base_name(n).ok()).unwrap_or(base_name(&meta.name).map_err(|e| e.to_string())?);
    let target = out.join(shown);
    fs::copy(dir.join(copy_names(&meta.name, "doc")), &target).map_err(|e| e.to_string())?;
    Ok(target.display().to_string())
}

/// 가린 사본처럼 작업 사본과 다른 바이트를 보낼 때: out/에 받는 쪽에 보일 이름으로 쓴다(작업 사본은 건드리지 않는다).
#[tauri::command]
async fn share_bytes(name: String, b64: String) -> Result<String, String> {
    blocking(move || {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
        let out = files_dir().join("out");
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let target = out.join(base_name(&name).map_err(|e| e.to_string())?);
        fs::write(&target, bytes).map_err(|e| e.to_string())?;
        Ok(target.display().to_string())
    })
    .await
}

/// 작업 사본이 받은 원본과 다른지(사용자가 고쳐 저장했는지). 보낼 이름을 정리할지 정할 때 쓴다.
#[tauri::command]
async fn doc_edited(id: String) -> Result<bool, String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    blocking(move || doc_edited_blocking(id)).await
}

fn doc_edited_blocking(id: String) -> Result<bool, String> {
    let dir = doc_dir(files_dir(), &id);
    let meta = read_meta(&dir).ok_or(user_err("문서를 찾지 못했습니다", "Cannot find the document."))?;
    let a = fs::metadata(dir.join(copy_names(&meta.name, "doc"))).map_err(|e| e.to_string())?;
    let b = fs::metadata(dir.join(copy_names(&meta.name, "orig"))).map_err(|e| e.to_string())?;
    if a.len() != b.len() {
        return Ok(true);
    }
    let x = fs::read(dir.join(copy_names(&meta.name, "doc"))).map_err(|e| e.to_string())?;
    let y = fs::read(dir.join(copy_names(&meta.name, "orig"))).map_err(|e| e.to_string())?;
    Ok(x != y)
}

/// 종이 스캔의 임시 JPEG를 두는 곳(files/scan-tmp). 읽기·지우기가 이 안으로 한정된다.
fn scan_root() -> PathBuf {
    files_dir().join("scan-tmp")
}

#[derive(Serialize)]
struct ScanResult {
    /// 이 기기에서 문서 카메라를 쓸 수 있는지(시뮬레이터·비 iOS는 false).
    supported: bool,
    /// 쪽 순서대로의 JPEG 경로. 취소·실패면 빈 목록.
    paths: Vec<String>,
}

/// iOS 문서 카메라(VisionKit)로 종이를 스캔한다. 끝나면 쪽마다 긴 변 2000px 이하 JPEG을 써 두고
/// 경로를 돌려준다. Android는 R7.2에서 붙이므로 지금은 supported=false.
#[tauri::command]
async fn scan_document(webview: tauri::Webview) -> Result<ScanResult, String> {
    #[cfg(target_os = "ios")]
    {
        use ios_scan::Outcome;
        let (tx, rx) = std::sync::mpsc::channel::<Outcome>();
        webview
            .with_webview(move |pv| {
                // 메인 스레드가 아니면 tx가 버려져 아래 recv가 Err로 끝난다(조용한 취소).
                if let Some(mtm) = objc2::MainThreadMarker::new() {
                    ios_scan::present(mtm, &pv, tx);
                }
            })
            .map_err(|e| e.to_string())?;
        let got = tauri::async_runtime::spawn_blocking(move || rx.recv())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(match got {
            Ok(Outcome::Done(paths)) => ScanResult { supported: true, paths },
            Ok(Outcome::Unsupported) => ScanResult { supported: false, paths: Vec::new() },
            _ => ScanResult { supported: true, paths: Vec::new() },
        });
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = webview;
        Ok(ScanResult { supported: false, paths: Vec::new() })
    }
}

#[derive(Serialize)]
struct CalendarResult {
    /// 이 기기에서 새 일정 화면을 쓸 수 있는지(iOS 17 미만·비 iOS는 false → 웹이 .ics로 대신한다).
    supported: bool,
    /// 사용자가 [추가]를 눌러 저장했는지.
    saved: bool,
}

/// "YYYY-MM-DD"를 (연, 월, 일)로. 달력에 없는 날짜면 None.
fn parse_ymd(s: &str) -> Option<(isize, isize, isize)> {
    let mut it = s.split('-');
    let (y, m, d): (isize, isize, isize) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    if it.next().is_some() || !(1900..=2200).contains(&y) || !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max = match m {
        2 => if leap { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (d <= max).then_some((y, m, d))
}

/// 제출 기한을 OS 새 일정 화면(iOS: EventKitUI)으로 넘긴다. 제목·종일 날짜·메모를 채워 두고 사용자가 저장한다.
/// Android는 웹이 ACTION_INSERT 다리(CalendarBridge.kt)를 직접 쓰므로 여기는 지원하지 않는다(supported=false).
#[tauri::command]
async fn calendar_add(webview: tauri::Webview, title: String, date: String, note: String) -> Result<CalendarResult, String> {
    let (year, month, day) = parse_ymd(&date).ok_or_else(|| user_err("날짜 형식이 아닙니다", "The date format is not valid."))?;
    #[cfg(target_os = "ios")]
    {
        use ios_calendar::{Outcome, Request};
        let (tx, rx) = std::sync::mpsc::channel::<Outcome>();
        let req = Request { title, year, month, day, note };
        webview
            .with_webview(move |pv| {
                // 메인 스레드가 아니면 tx가 버려져 아래 recv가 Err로 끝난다(조용한 취소).
                if let Some(mtm) = objc2::MainThreadMarker::new() {
                    ios_calendar::present(mtm, &pv, req, tx);
                }
            })
            .map_err(|e| e.to_string())?;
        let got = tauri::async_runtime::spawn_blocking(move || rx.recv())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(match got {
            Ok(Outcome::Saved) => CalendarResult { supported: true, saved: true },
            Ok(Outcome::Unsupported) => CalendarResult { supported: false, saved: false },
            _ => CalendarResult { supported: true, saved: false },
        });
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (webview, title, year, month, day, note);
        Ok(CalendarResult { supported: false, saved: false })
    }
}

/// 아이폰·아이패드용 앱이 Mac(Apple 칩)에서 돌고 있는지. 다른 플랫폼은 false.
#[tauri::command]
fn ios_app_on_mac() -> bool {
    #[cfg(target_os = "ios")]
    return ios::app_on_mac();
    #[cfg(not(target_os = "ios"))]
    false
}

/// 읽어 주기를 이 기기에서 쓸 수 있는지. Android는 웹 화면의 DoorWestSpeech 다리(SpeechBridge.kt)를 쓰므로
/// 여기서는 iOS(AVSpeechSynthesizer)만 true고, 다른 플랫폼은 false다.
#[tauri::command]
fn speak_supported() -> bool {
    #[cfg(target_os = "ios")]
    return ios_speech::supported();
    #[cfg(not(target_os = "ios"))]
    false
}

/// 글 하나를 소리 내어 읽기 시작한다(말하던 것은 끊는다). 시작·끝·실패는 이벤트 "dw-speech"({kind, id})로 알린다.
/// `rate`는 1.0이 보통, `id`는 웹이 정한 요청 번호. 받아들였으면 true(실제 소식은 이벤트로).
#[tauri::command]
fn speak(app: tauri::AppHandle, text: String, rate: f64, id: u32, lang: Option<String>) -> bool {
    #[cfg(target_os = "ios")]
    {
        if text.trim().is_empty() || !ios_speech::supported() {
            return false;
        }
        return app
            .run_on_main_thread(move || {
                if let Some(mtm) = objc2::MainThreadMarker::new() {
                    ios_speech::speak_lang(mtm, &text, rate as f32, id, lang.as_deref());
                }
            })
            .is_ok();
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, text, rate, id, lang);
        false
    }
}

/// 읽기를 멈춘다(읽는 중이 아니어도 안전).
#[tauri::command]
fn speak_stop(app: tauri::AppHandle) {
    #[cfg(target_os = "ios")]
    {
        let _ = app.run_on_main_thread(|| {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                ios_speech::stop(mtm);
            }
        });
    }
    #[cfg(not(target_os = "ios"))]
    let _ = app;
}

// ── AI 연결 — iOS 명령. 본체는 ios_ai.rs.
// 오류도 프라미스 거절이 아니라 {ok:false, error:{kind,…}} 봉투로 돌려준다.
// Android는 웹 화면의 DoorWestAi 다리(AiBridge.kt)를 쓰므로 여기서는 config 봉투다.

/// 연결 묶음을 저장한다. `key`가 None이면(빈 문자열과 같다) 저장된 키를 유지한다.
#[tauri::command]
async fn ai_save(provider: String, format: String, base_url: String, model: String, key: Option<String>) -> ios_ai::AiBoolOutcome {
    ios_ai::save(&provider, &format, &base_url, &model, key.as_deref()).await
}

/// 저장된 연결 상태. 키는 hasKey 한 조각뿐이다(키가 JS로 돌아오는 경로가 없다).
#[tauri::command]
async fn ai_config() -> ios_ai::AiConfigOutcome {
    ios_ai::config().await
}

/// 연결 묶음을 지운다.
#[tauri::command]
async fn ai_clear() -> ios_ai::AiBoolOutcome {
    ios_ai::clear().await
}

/// 저장된 base·키로 모델 목록을 받는다(입력 없음 — 주소를 저장한 뒤 부른다).
#[tauri::command]
async fn ai_models() -> ios_ai::AiModelsOutcome {
    ios_ai::models().await
}

/// 저장 없이 모델 목록을 시험한다([연결 확인]). 주소·형식·키는 이 호출의 값만 쓰고 저장된 연결은 건드리지 않는다.
#[tauri::command]
async fn ai_models_test(format: String, base_url: String, key: String) -> ios_ai::AiModelsOutcome {
    ios_ai::models_test(&format, &base_url, &key).await
}

/// 대화 한 번. 요청은 {system, messages, maxTokens, attachment?}뿐이고 네이티브가 저장된 base로만 보낸다.
/// attachment가 있으면 앱 저장소 안의 PDF를 읽어 마지막 사용자 메시지에 붙인다.
#[tauri::command]
async fn ai_chat(
    system: Option<String>,
    messages: Vec<ios_ai::AiMessage>,
    max_tokens: Option<u32>,
    attachment: Option<ios_ai::AiAttachment>,
) -> ios_ai::AiChatOutcome {
    ios_ai::chat(system, messages, max_tokens, attachment).await
}

/// 스캔 임시 JPEG 한 쪽을 읽는다(scan-tmp 안의 파일만).
#[tauri::command]
fn scan_read(path: String) -> Result<Response, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scan_root()).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("스캔 파일이 아닙니다", "This is not a scanned file."));
    }
    fs::read(file).map(Response::new).map_err(|e| e.to_string())
}

/// 보내려고 만든 PDF(out/ 안의 파일)를 읽는다. 사본 붙이기가 쪽을 덧붙이기 전에 쓴다.
#[tauri::command]
fn out_read(path: String) -> Result<Response, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(files_dir().join("out")).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("보낼 파일이 아닙니다", "This is not a file to send."));
    }
    fs::read(file).map(Response::new).map_err(|e| e.to_string())
}

/// 스캔 임시 폴더를 비운다.
#[tauri::command]
fn scan_clean() {
    let _ = fs::remove_dir_all(scan_root());
}

/// 스캔 임시 JPEG 한 쪽의 글줄을 기기 안에서 읽는다(iOS Vision). 못 읽으면 빈 목록 — 화면으로 예외가 나가지 않는다.
#[tauri::command]
async fn scan_ocr(path: String) -> Vec<ios_ocr::OcrLine> {
    let Some(file) = ios_ocr::scan_file_at(&scan_root(), &path) else { return Vec::new() };
    #[cfg(target_os = "ios")]
    let lines = tauri::async_runtime::spawn_blocking(move || ios_ocr::recognize(&file)).await.unwrap_or_default();
    #[cfg(not(target_os = "ios"))]
    let lines = {
        let _ = file;
        Vec::new()
    };
    lines
}

/// 스캔 임시 JPEG 한 쪽의 휜 종이를 편 새 JPEG 경로를 돌려준다. iOS·Android
/// 양쪽에서 Rust(`dewarp.rs`)로 처리한다. 못 펴면 `None`(원본을 쓴다).
/// `precise`가 참이면 정밀(UVDoc 그물 → S)부터 시도하고, 못 하면 기본(S)으로 내려간다.
/// `framed`는 입력이 문서 스캐너가 이미 쪽에 맞춰 자른 그림인지를 말한다(기본 참 —
/// 기존 호출과 같다). 자체 촬영(F11c)의 카메라 사진은 원본 사진이라 거짓을 준다.
/// `scan_read`와 같은 scan-tmp 경로 검사(정규화 뒤 scan_root 아래)를 쓴다.
#[tauri::command]
async fn scan_dewarp(path: String, precise: Option<bool>, framed: Option<bool>) -> Result<Option<String>, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scan_root()).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("스캔 파일이 아닙니다", "This is not a scanned file."));
    }
    let precise = precise.unwrap_or(false);
    let framed = framed.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        let flat = if precise {
            // 정밀 단계는 받은 모형을 세션 동안 돌려쓴다(쪽마다 다시 읽지 않는다).
            let dir = dewarp_ml::models_dir();
            // framed가 거짓이면(카메라 원본 사진) 배경까지 그물에 들어간다(dewarp_ml::rectify의 framed).
            let uv = |w: usize, h: usize, rgb: &[u8]| dewarp_ml::rectify(&dir, w, h, rgb, framed);
            dewarp::dewarp_jpeg_chain(&bytes, true, Some(&uv))
        } else {
            dewarp::dewarp_jpeg(&bytes)
        };
        match flat {
            None => Ok(None),
            Some(flat) => {
                let stem = file
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "page".to_string());
                let out = file.with_file_name(format!("{stem}-flat.jpg"));
                fs::write(&out, &flat).map_err(|e| e.to_string())?;
                Ok(Some(out.display().to_string()))
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 스캔 임시 JPEG를 원근 보정해 잘라 `<stem>-crop.jpg`(같은 폴더)로 쓰고 그 경로를
/// 돌려준다(자체 촬영의 찍은 뒤 흐름). `quad`가 `None`이면
/// 사진에서 윤곽을 다시 찾고(iOS는 Vision 먼저·없으면 Rust `detect_quad_jpeg`),
/// 못 찾으면 사진 그대로 축소해 쓴다. 긴 변 2000·화질 90(펴기 출력과 같다). `scan_read`와 같은
/// scan-tmp 경로 검사를 쓰고, 무거운 디코드·왜곡은 스레드에서 돌린다.
#[tauri::command]
async fn scan_crop(path: String, quad: Option<[f32; 8]>) -> Result<String, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scan_root()).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("스캔 파일이 아닙니다", "This is not a scanned file."));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        // [x0,y0, x1,y1, …] 0..1(왼위→오위→오아→왼아)을 쿼드로 옮긴다. 쿼드가
        // 없으면(사진 가져오기·Vision을 못 쓴 촬영) 사진에서 윤곽을 다시 찾는다:
        // iOS는 Vision 먼저(Rust 재탐지보다 정확하다 — 스툴 위 A4의 BL이 왼쪽으로
        // 삐져나간 사례), 없거나 못 찾으면 Rust 탐지기. 못 찾으면 `None` →
        // 사진 전체를 축소한다(기존 폴백).
        let (src, quad): (&str, Option<capture::Quad>) = match quad {
            Some(q) => {
                let pts: Vec<(f32, f32)> =
                    q.chunks_exact(2).take(4).map(|p| (p[0], p[1])).collect();
                ("given", Some([pts[0], pts[1], pts[2], pts[3]]))
            }
            None => match ios_camera::vision_quad_jpeg(&bytes) {
                Some(q) => ("vision", Some(q)),
                None => ("rust", capture::detect_quad_jpeg(&bytes)),
            },
        };
        log_s0(&format!("scan: crop src={src} quad={}", quad.is_some()));
        let out = capture::crop_jpeg(&bytes, quad, 2000)
            .ok_or_else(|| user_err("쪽을 잘라 내지 못했습니다", "The page could not be cropped."))?;
        let stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "page".to_string());
        let out_path = file.with_file_name(format!("{stem}-crop.jpg"));
        fs::write(&out_path, &out).map_err(|e| e.to_string())?;
        Ok(out_path.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 스캔 임시 JPEG 펼침 사진을 가운데 접힘에서 가라 `<stem>-L.jpg`·`<stem>-R.jpg`
/// (같은 폴더)로 쓰고 두 경로를 돌려준다(책 두 쪽 모드). 접힘을
/// 못 찾으면 펼침(또는 그림)의 세로 중앙에서 가른다(`book::find_fold` 폴백) —
/// `Ok(None)`은 깨진 JPEG 따위 가를 수 없는 입력뿐이다. `scan_crop`과 같은
/// scan-tmp 경로 검사를 쓰고, 가르기는 스레드에서 돌린다.
#[tauri::command]
async fn scan_split(path: String) -> Result<Option<[String; 2]>, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scan_root()).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("스캔 파일이 아닙니다", "This is not a scanned file."));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        let Some((left, right)) = book::split_photo(&bytes) else { return Ok(None) };
        let stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "page".to_string());
        let out_paths = [
            file.with_file_name(format!("{stem}-L.jpg")),
            file.with_file_name(format!("{stem}-R.jpg")),
        ];
        fs::write(&out_paths[0], &left).map_err(|e| e.to_string())?;
        fs::write(&out_paths[1], &right).map_err(|e| e.to_string())?;
        Ok(Some(out_paths.map(|p| p.display().to_string())))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 사진에서 가져온 쪽(자체 촬영 F11c의 [사진에서 가져오기])의 JPEG 바이트를 스캔 임시 폴더
/// `scan-tmp/cap/pick-<n>.jpg`에 쓰고 그 경로를 돌려준다. 그래야 카메라로 찍은 쪽처럼
/// 원근 자르기·펴기·글자 인식을 같은 경로로 거친다. 본문은 base64 문자열(`import_bytes`·`save_doc`과
/// 같은 방식)이다 — Android 웹뷰는 날 바이트 본문(`InvokeBody::Raw`)을 Rust로 넘기지 못한다.
/// JPEG(FF D8)만, 40MB까지 받는다.
#[tauri::command]
fn scan_put(b64: String) -> Result<String, String> {
    Ok(scan_put_at(&scan_root(), &b64)?.display().to_string())
}

/// `scan_put`의 본문: base64를 풀어 JPEG 검사를 거쳐 임시 폴더에 쓴다(시험 coverage).
fn scan_put_at(root: &Path, b64: &str) -> Result<PathBuf, String> {
    let bytes = decode_b64(b64).map_err(|_| user_err("사진을 읽지 못했습니다", "The photo could not be read."))?;
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 || bytes.len() > 40 << 20 {
        return Err(user_err("사진을 읽지 못했습니다", "The photo could not be read."));
    }
    let dir = root.join("cap");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let out = dir.join(format!("pick-{nanos}.jpg"));
    fs::write(&out, &bytes).map_err(|e| e.to_string())?;
    Ok(out)
}

/// 스캔 임시 JPEG 사진에서 쪽 윤곽 네 점(0..1, 왼위→오위→오아→왼아)을 찾는다.
/// iOS는 Vision 먼저·없으면 Rust(`scan_crop`과 같은 순서), 못 찾으면 `None`이다.
/// `scan_read`와 같은 scan-tmp 경로 검사를 쓴다.
#[tauri::command]
async fn scan_detect(path: String) -> Result<Option<[f32; 8]>, String> {
    let file = fs::canonicalize(&path).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(scan_root()).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(user_err("스캔 파일이 아닙니다", "This is not a scanned file."));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        let quad = ios_camera::vision_quad_jpeg(&bytes).or_else(|| capture::detect_quad_jpeg(&bytes));
        Ok(quad.map(|q| {
            let mut flat = [0f32; 8];
            for (i, (x, y)) in q.iter().enumerate() {
                flat[i * 2] = *x;
                flat[i * 2 + 1] = *y;
            }
            flat
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── 자체 촬영 카메라. 계약은 웹 `src/scan-camera.ts`가 원본이다. ─────────

/// camera_open의 웹 답. `{ok:true}` 또는 `{ok:false, reason}`와 같은 모양으로
/// 간다(reason이 없을 때는 필드를 빼는 규칙(scan_clean 따위)과 같다).
#[derive(Serialize)]
struct CamOpenResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// camera_shoot의 웹 답. `quad`는 iOS가 스틸에서 Vision으로 찾은 윤곽(없으면
/// None — 웹이 `scan_crop`에서 Rust로 다시 찾는다). Android는 항상 None이다.
#[derive(Serialize)]
struct CamShotResult {
    path: String,
    w: u32,
    h: u32,
    quad: Option<[f32; 8]>,
}

/// 카메라를 연다: 권한을 얻고 미리보기를 웹뷰 아래에 깔아 프레임(`camera-frame`)을
/// 흘려 보내기 시작한다. Android 웹은 이 명령을 부르지 않는다(CameraBridge.kt 다리).
#[tauri::command]
async fn camera_open(webview: tauri::Webview, book: Option<bool>) -> CamOpenResult {
    let _ = book; // 계약에 있지만 네이티브에서는 쓰지 않는다(웹이 미리 둘러보기용으로 넘긴다).
    match ios_camera::open(&webview).await {
        ios_camera::OpenOutcome::Ok => CamOpenResult { ok: true, reason: None },
        ios_camera::OpenOutcome::Denied => {
            CamOpenResult { ok: false, reason: Some("denied".into()) }
        }
        ios_camera::OpenOutcome::Unavailable => {
            CamOpenResult { ok: false, reason: Some("unavailable".into()) }
        }
    }
}

/// 사진 한 장을 찍어 `scan-tmp/cap/<n>.jpg`에 쓰고 경로·크기·스틸 윤곽을 돌려준다.
/// 전 해상도(기기 세로 방향)로 찍는다 — 원근 자르기는 웹이 `scan_crop`으로 한다.
#[cfg(target_os = "ios")]
#[tauri::command]
async fn camera_shoot(app: tauri::AppHandle) -> Result<CamShotResult, String> {
    // 사진은 AVCapturePhotoOutput이 내보내는 대로 메인 스레드에서 받아야 해서
    // 명령 스레드는 채널로 기다린다(scan_document와 같은 모양).
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || ios_camera::shoot(tx)).map_err(|e| e.to_string())?;
    // 채널 답은 Result<Result<Shot, String>, RecvError> — 여기서 접어 한 겹으로 만든다.
    let shot = tauri::async_runtime::spawn_blocking(move || {
        rx.recv().unwrap_or_else(|_| Err(user_err("카메라가 닫혔어요", "The camera is closed.")))
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(CamShotResult { path: shot.path, w: shot.w, h: shot.h, quad: shot.quad })
}

/// 카메라가 없는 판(Android는 웹이 CameraBridge.kt 다리를 곧장 쓴다): 찍지 못한다고 답한다.
#[cfg(not(target_os = "ios"))]
#[tauri::command]
async fn camera_shoot(_app: tauri::AppHandle) -> Result<CamShotResult, String> {
    Err(user_err(
        "이 기기에서는 카메라 촬영을 쓸 수 없어요",
        "In-app capture is not available on this device.",
    ))
}

/// 손전등. 없는 기기·닫힌 카메라에서는 조용히 무시한다(웹도 오류를 무시한다).
#[tauri::command]
fn camera_torch(app: tauri::AppHandle, on: bool) {
    let _ = app.run_on_main_thread(move || ios_camera::torch(on));
}

/// 카메라를 닫는다(미리보기 제거·웹뷰 복원). 여러 번 불러도 안전하다.
#[tauri::command]
fn camera_close(app: tauri::AppHandle) {
    let _ = app.run_on_main_thread(ios_camera::close);
}

/// 이 앱의 설정 화면(카메라 권한)을 연다. 못 여는 판에서는 조용히 무시한다.
#[tauri::command]
fn open_app_settings(app: tauri::AppHandle) {
    let _ = app.run_on_main_thread(ios_camera::open_settings);
}
#[derive(Serialize)]
struct DewarpModelStatus {
    installed: bool,
    bytes: u64,
}

/// 정밀 펴기 모형이 받아져 있는지. 못 알아내면 없음으로 본다.
#[tauri::command]
fn dewarp_model_status() -> DewarpModelStatus {
    let st = dewarp_ml::status(&dewarp_ml::models_dir());
    DewarpModelStatus { installed: st.installed, bytes: st.bytes }
}

/// 정밀 펴기 모형을 받는다. 앱이 내는 유일한 네트워크 요청이다.
/// 받는 동안 `dewarp-model-progress`({got, total})를 알린다. 다 받아 크기·SHA-256이
/// 맞으면 true, 실패·끊김이면 false(받다 만 파일은 지운다). 한 번에 하나만 받는다.
/// 막히는 네트워크 호출이라 스레드에서 돌린다.
#[tauri::command]
async fn dewarp_model_download(app: tauri::AppHandle) -> bool {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Emitter;
        let dir = dewarp_ml::models_dir();
        dewarp_ml::download(&dir, &mut |got, total| {
            let _ = app.emit("dewarp-model-progress", serde_json::json!({ "got": got, "total": total }));
        })
        .is_ok()
    })
    .await
    .unwrap_or(false)
}

/// 받은 정밀 펴기 모형을 지운다(받다 만 파일도 함께).
#[tauri::command]
fn dewarp_model_delete() {
    dewarp_ml::delete(&dewarp_ml::models_dir());
}

/// 파일을 OS 공유 시트로 보낸다. Android는 웹 화면의 DoorWestShare 다리(ShareBridge.kt)를
/// 쓰므로 여기서는 iOS만 처리하고, 다른 플랫폼은 false를 돌려준다.
#[tauri::command]
fn share_file(webview: tauri::Webview, path: String, anchor: Option<[f64; 4]>) -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    return ios::share_file(&webview, &path, anchor);
    #[cfg(target_os = "macos")]
    {
        let _ = anchor;
        return macos::share_file(webview.app_handle(), &path);
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        let _ = (webview, path, anchor);
        Ok(false)
    }
}

/// 글을 OS 공유 시트로 보낸다(AI에게 넘기기). Android는 DoorWestShare.shareText 다리를 쓰므로
/// 여기서는 iOS만 처리한다.
#[tauri::command]
fn share_text(webview: tauri::Webview, text: String, anchor: Option<[f64; 4]>) -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    return ios::share_text(&webview, text, anchor);
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (webview, text, anchor);
        Ok(false)
    }
}

/// OS 인쇄 화면을 띄운다. `path`가 있으면 그 PDF 파일을, 없으면 웹뷰(print.ts가 그린
/// #print-root)를 `page`(CSS px) 크기 쪽의 PDF로 만들어 인쇄한다. Android는 웹 화면의
/// DoorWestPrint 다리(PrintBridge.kt)를 쓰므로 여기서는 iOS만 처리하고, 다른 플랫폼은 false를 돌려준다.
/// `share`가 true면 인쇄 화면 대신 공유 시트로 PDF를 보낸다(PDF로 보내기).
/// `hold`가 true면 만든 PDF를 보내지 않고 `print-progress`의 path로만 알린다(사본 붙이기).
#[tauri::command]
fn print_doc(
    webview: tauri::Webview,
    path: Option<String>,
    title: String,
    anchor: Option<[f64; 4]>,
    page: Option<[f64; 2]>,
    cancel: Option<[f64; 4]>,
    share: Option<bool>,
    hold: Option<bool>,
) -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    return ios::print(&webview, path.as_deref(), &title, anchor, page, cancel, share.unwrap_or(false), hold.unwrap_or(false));
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (webview, path, title, anchor, page, cancel, share, hold);
        Ok(false)
    }
}

/// 스토어 별점 창을 부탁한다. Android는 웹 화면의 DoorWestReview 다리(ReviewBridge.kt)를
/// 쓰므로 여기서는 iOS만 처리하고, 다른 플랫폼은 false를 돌려준다.
#[tauri::command]
fn request_review(webview: tauri::Webview) -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    return ios::request_review(&webview);
    #[cfg(not(target_os = "ios"))]
    {
        let _ = webview;
        Ok(false)
    }
}

/// iOS에서 진행 중인 인쇄용 PDF 만들기를 그만둔다(print.ts의 그만두기). 다른 플랫폼에서는 할 일이 없다.
#[tauri::command]
fn print_cancel() {
    #[cfg(target_os = "ios")]
    ios::cancel_print();
}

#[tauri::command]
fn delete_doc(id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    delete_doc_at(files_dir(), &id).map_err(|e| e.to_string())
}

/// 문서의 즐겨찾기를 넣거나 뺀다.
#[tauri::command]
fn set_favorite(id: String, on: bool) -> Result<(), String> {
    if !valid_id(&id) {
        return Err(user_err("문서 번호가 올바르지 않습니다", "This document ID is not valid."));
    }
    set_favorite_at(files_dir(), &id, on).map_err(|e| e.to_string())
}

/// 문서 첫 쪽의 썸네일을 저장한다. JPEG(FF D8)만, 200KB까지다. 규칙을
/// 어기면 {kind} 오류(too_large·bad_image·not_found)로 거절한다.
#[tauri::command]
async fn save_thumb(id: String, b64: String) -> folders::StoreResult<()> {
    if !valid_id(&id) {
        return Err(folders::StoreError::new("not_found"));
    }
    folders::blocking_store(move || {
        let bytes = decode_b64(&b64).map_err(|_| folders::StoreError::new("bad_image"))?;
        save_thumb_at(files_dir(), &id, &bytes)
    })
    .await
}

/// 문서의 썸네일을 base64로 읽는다. 없으면 None.
#[tauri::command]
async fn read_thumb(id: String) -> Option<String> {
    if !valid_id(&id) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || {
        read_thumb_at(files_dir(), &id).ok()?.map(|bytes| {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(bytes)
        })
    })
    .await
    .unwrap_or(None)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 바깥 앱으로 열기(D-AND-3·D-AND-4). 웹사이트·문의가 앱 웹뷰를 옮기지 않게 한다.
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    #[cfg(target_os = "macos")]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    builder
        .setup(|app| {
            let base = app.path().app_data_dir()?;
            // Android에서 MainActivity가 쓰는 Context.filesDir와 같은 곳을 가리키게 맞춘다.
            let files = if base.ends_with("files") { base.clone() } else { base.join("files") };
            log_s0(&format!("app_data_dir={} files={}", base.display(), files.display()));
            let _ = FILES_DIR.set(files);
            #[cfg(target_os = "ios")]
            ios_speech::init(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            convert::convert_hwp_to_docx,
            convert::convert_docx_to_hwpx,
            set_app_locale,
            mark,
            import_incoming,
            import_bytes,
            list_docs,
            read_doc,
            save_doc,
            share_copy,
            share_bytes,
            doc_edited,
            share_file,
            share_text,
            print_doc,
            out_read,
            request_review,
            print_cancel,
            scan_document,
            scan_read,
            scan_ocr,
            scan_dewarp,
            scan_crop,
            scan_split,
            scan_detect,
            scan_put,
            camera_open,
            camera_shoot,
            camera_torch,
            camera_close,
            open_app_settings,
            dewarp_model_status,
            dewarp_model_download,
            dewarp_model_delete,
            scan_clean,
            calendar_add,
            speak_supported,
            ios_app_on_mac,
            store_version::store_version,
            speak,
            speak_stop,
            ai_save,
            ai_config,
            ai_clear,
            ai_models,
            ai_models_test,
            ai_chat,
            delete_doc,
            set_favorite,
            save_thumb,
            read_thumb,
            folders::list_folders,
            folders::create_folder,
            folders::rename_folder,
            folders::move_folders,
            folders::delete_folder,
            folders::move_docs
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, _event| {
            // iOS: 다른 앱이 넘긴 문서(file://)를 incoming/에 복사하고 웹 화면에 알린다.
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::Opened { urls } = &_event {
                ios::on_opened(_app, urls);
            }
            // macOS: Finder에서 연 문서·창에 끌어 놓은 문서도 같은 길(incoming/)로 받는다.
            #[cfg(target_os = "macos")]
            match &_event {
                tauri::RunEvent::Opened { urls } => macos::on_opened(_app, urls),
                tauri::RunEvent::WindowEvent { event: tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }), .. } => {
                    macos::on_dropped(_app, paths)
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-lib-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn app_locale_selects_error_language() {
        // 설정 값이 ko면 기존 한국어 그대로(바이트 동일).
        *APP_LOCALE.lock().unwrap() = Some("ko".into());
        assert_eq!(user_err("문서를 찾을 수 없습니다", "Cannot find the document."), "문서를 찾을 수 없습니다");
        // ko가 아니면 영어(언어가 늘어나도 같다).
        *APP_LOCALE.lock().unwrap() = Some("en".into());
        assert_eq!(user_err("문서를 찾을 수 없습니다", "Cannot find the document."), "Cannot find the document.");
        // 값이 없으면 시스템 규칙(데스크톱 테스트 환경에서는 한국어).
        *APP_LOCALE.lock().unwrap() = None;
        assert!(app_is_ko());
        assert_eq!(user_err("가", "b"), "가");
    }

    #[test]
    fn parse_ymd_checks_calendar() {
        assert_eq!(parse_ymd("2026-12-05"), Some((2026, 12, 5)));
        assert_eq!(parse_ymd("2028-02-29"), Some((2028, 2, 29)));
        for bad in ["2026-02-29", "2026-13-01", "2026-12", "2026-12-05-1", "x", "2026-04-31"] {
            assert_eq!(parse_ymd(bad), None, "{bad}");
        }
    }

    #[test]
    fn id_must_be_hex_only() {
        for good in ["0", "ff", "ABC123", "19a2b3c4d", &new_id()] {
            assert!(valid_id(good), "통과해야: {good}");
        }
        for bad in ["", ".", "..", "a/b", "../escape", "a b", "가", "%2e", "id-1", &"x".repeat(41)] {
            assert!(!valid_id(bad), "막아야: {bad}");
        }
    }

    #[test]
    fn new_id_is_unique() {
        let a = new_id();
        let b = new_id();
        assert_ne!(a, b);
    }

    #[test]
    fn ext_is_sanitized() {
        assert_eq!(doc_ext("보고서.HWP"), "hwp");
        assert_eq!(doc_ext("a.b.hwpx"), "hwpx");
        assert_eq!(doc_ext("noext"), "");
        assert_eq!(doc_ext("weird.<>|"), "");
        assert_eq!(copy_names("보고서.hwp", "doc"), "doc.hwp");
        assert_eq!(copy_names("보고서.hwp", "orig"), "orig.hwp");
        assert_eq!(copy_names("noext", "doc"), "doc");
    }

    #[test]
    fn create_then_read_save_delete() {
        let base = temp_base("flow");
        let meta = create_doc_at(&base, "/tmp/보고서.hwp", "share", b"hwp-bytes").unwrap();
        assert!(valid_id(&meta.id));
        assert_eq!(meta.name, "보고서.hwp");
        assert_eq!(meta.source, "share");
        let dir = doc_dir(&base, &meta.id);
        assert_eq!(fs::read(dir.join("doc.hwp")).unwrap(), b"hwp-bytes");
        assert_eq!(fs::read(dir.join("orig.hwp")).unwrap(), b"hwp-bytes");

        // 저장은 작업 사본만 덮어쓰고 원본은 그대로 둔다.
        let path = save_doc_at(&base, &meta.id, b"fixed").unwrap();
        assert!(path.starts_with(&base));
        assert_eq!(fs::read(dir.join("doc.hwp")).unwrap(), b"fixed");
        assert_eq!(fs::read(dir.join("orig.hwp")).unwrap(), b"hwp-bytes");
        let saved = read_meta(&dir).unwrap();
        assert_eq!(saved.size, 5);
        assert!(saved.modified_at >= meta.opened_at);

        assert_eq!(read_doc_at(&base, &meta.id).unwrap(), b"fixed");
        delete_doc_at(&base, &meta.id).unwrap();
        assert!(!dir.exists());
        // 없는 문서는 찾기·저장 모두 실패한다.
        assert!(read_doc_at(&base, &meta.id).is_err());
        assert!(save_doc_at(&base, &meta.id, b"x").is_err());
    }

    #[test]
    fn list_orders_newest_first() {
        let base = temp_base("order");
        for (id, modified) in [("aa11", 1_000u64), ("bb22", 3_000), ("cc33", 2_000)] {
            let dir = doc_dir(&base, id);
            fs::create_dir_all(&dir).unwrap();
            let meta = DocMeta {
                id: id.into(),
                name: "문서.hwp".into(),
                source: "share".into(),
                opened_at: 500,
                modified_at: modified,
                size: 1,
                hash: None,
                favorite: false,
                folder: None,
                thumb: None,
            };
            write_meta(&dir, &meta).unwrap();
        }
        let ids: Vec<String> = list_docs_at(&base).into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["bb22", "cc33", "aa11"]);
        // meta.json이 깨진 폴더는 목록에서 빠진다.
        let dir = doc_dir(&base, "dead00");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("meta.json"), b"{oops").unwrap();
        assert_eq!(list_docs_at(&base).len(), 3);
    }

    #[test]
    fn same_bytes_same_name_reuses_doc() {
        let base = temp_base("dup");
        let first = create_doc_at(&base, "/tmp/보고서.hwp", "share", b"same-bytes").unwrap();
        let dir = doc_dir(&base, &first.id);
        // 새 문서는 받은 바이트의 해시를 meta.json에 새겨 둔다.
        assert_eq!(read_meta(&dir).unwrap().hash.as_deref(), Some(sha256_hex(b"same-bytes").as_str()));

        // 예전에 열어 둔 문서처럼 시각을 과거로 놓고 다시 받는다.
        let mut meta = read_meta(&dir).unwrap();
        meta.opened_at = 1_000;
        meta.modified_at = 1_000;
        write_meta(&dir, &meta).unwrap();

        let again = create_doc_at(&base, "/tmp/보고서.hwp", "share", b"same-bytes").unwrap();
        assert_eq!(again.id, first.id);
        assert!(again.opened_at > 1_000, "opened_at이 지금으로 바뀌어야 한다");
        assert_eq!(again.name, "보고서.hwp");
        // 폴더는 하나뿐이고 목록 맨 위로 올라온다.
        let listed = list_docs_at(&base);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, first.id);
    }

    #[test]
    fn same_bytes_other_name_is_new_doc() {
        let base = temp_base("dup-name");
        let a = create_doc_at(&base, "가격표.hwp", "share", b"same-bytes").unwrap();
        let b = create_doc_at(&base, "보고서.hwp", "share", b"same-bytes").unwrap();
        assert_ne!(a.id, b.id, "이름이 다르면 바이트가 같아도 새 문서다");
        assert_eq!(list_docs_at(&base).len(), 2);
    }

    #[test]
    fn same_name_other_bytes_is_new_doc() {
        let base = temp_base("dup-bytes");
        let a = create_doc_at(&base, "보고서.hwp", "share", b"v1").unwrap();
        let b = create_doc_at(&base, "보고서.hwp", "share", "길이도 내용도 다른 v2".as_bytes()).unwrap();
        assert_ne!(a.id, b.id, "바이트가 다르면 같은 이름이라도 새 문서다");
        assert_eq!(list_docs_at(&base).len(), 2);
    }

    #[test]
    fn dedupe_keeps_edited_working_copy() {
        let base = temp_base("dup-edit");
        let first = create_doc_at(&base, "신청서.hwp", "share", b"orig").unwrap();
        save_doc_at(&base, &first.id, "내가 고친 내용".as_bytes()).unwrap();
        // 같은 파일을 다시 받아도 새 폴더를 만들지 않는다.
        let again = create_doc_at(&base, "신청서.hwp", "share", b"orig").unwrap();
        assert_eq!(again.id, first.id);
        // 고쳐 둔 작업 사본이 그대로 열린다.
        assert_eq!(read_doc_at(&base, &first.id).unwrap(), "내가 고친 내용".as_bytes());
        assert_eq!(fs::read(doc_dir(&base, &first.id).join("orig.hwp")).unwrap(), b"orig");
        assert_eq!(list_docs_at(&base).len(), 1);
    }

    #[test]
    fn atomic_write_replaces_without_leftover_tmp() {
        let base = temp_base("atomic");
        let target = base.join("meta.json");
        fs::write(&target, b"old").unwrap();
        write_atomic(&target, b"new").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!base.join(".meta.json.tmp").exists());
        // 실패(폴더 없음)하면 옛 파일은 그대로고 임시 파일도 남지 않는다.
        let bad = base.join("nodir").join("x");
        assert!(write_atomic(&bad, b"z").is_err());
        let meta = create_doc_at(&base, "a.hwp", "share", b"1").unwrap();
        save_doc_at(&base, &meta.id, b"22").unwrap();
        let names: Vec<String> = fs::read_dir(doc_dir(&base, &meta.id)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[test]
    fn incoming_ignores_partial_copies() {
        let base = temp_base("incoming-part");
        assert_eq!(latest_incoming_in(&base), None);
        fs::write(base.join(".part-a.hwp"), b"half").unwrap();
        assert_eq!(latest_incoming_in(&base), None, "받는 중인 파일은 가져오지 않는다");
        fs::write(base.join("a.hwp"), b"full").unwrap();
        assert_eq!(latest_incoming_in(&base), Some(base.join("a.hwp")));
    }

    #[test]
    fn favorite_defaults_false_and_persists() {
        let base = temp_base("fav");
        let meta = create_doc_at(&base, "계약서.hwp", "share", b"b").unwrap();
        assert!(!meta.favorite, "새 문서는 즐겨찾기가 아니다");
        set_favorite_at(&base, &meta.id, true).unwrap();
        assert!(read_meta(&doc_dir(&base, &meta.id)).unwrap().favorite);

        // favorite 필드가 없던 예전 meta.json은 false로 읽힌다.
        let dir = doc_dir(&base, "0f0f0f0f0f0f");
        fs::create_dir_all(&dir).unwrap();
        let old = serde_json::json!({
            "id": "0f0f0f0f0f0f",
            "name": "옛문서.hwp",
            "source": "share",
            "opened_at": 1u64,
            "modified_at": 1u64,
            "size": 1u64
        });
        fs::write(dir.join("meta.json"), serde_json::to_vec(&old).unwrap()).unwrap();
        assert!(!read_meta(&dir).unwrap().favorite);

        // 목록에 즐겨찾기 표시가 함께 나오고, 다시 빼면 지워진다.
        let listed = list_docs_at(&base);
        assert_eq!(listed.iter().filter(|m| m.favorite).count(), 1);
        set_favorite_at(&base, &meta.id, false).unwrap();
        assert!(!read_meta(&doc_dir(&base, &meta.id)).unwrap().favorite);
        // 없는 문서는 실패한다.
        assert!(set_favorite_at(&base, "dead00", true).is_err());
    }

    #[test]
    fn old_doc_without_hash_is_matched_lazily() {
        let base = temp_base("dup-old");
        let bytes: &[u8] = "옛 문서".as_bytes();
        // 해시 필드가 없던 시절 meta.json으로 문서 폴더를 흉내 낸다.
        let dir = doc_dir(&base, "0a1b2c3d4e5f");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("orig.hwp"), bytes).unwrap();
        fs::write(dir.join("doc.hwp"), bytes).unwrap();
        let old = serde_json::json!({
            "id": "0a1b2c3d4e5f",
            "name": "안내문.hwp",
            "source": "share",
            "opened_at": 500u64,
            "modified_at": 500u64,
            "size": bytes.len()
        });
        fs::write(dir.join("meta.json"), serde_json::to_vec(&old).unwrap()).unwrap();

        let again = create_doc_at(&base, "안내문.hwp", "share", bytes).unwrap();
        assert_eq!(again.id, "0a1b2c3d4e5f");
        assert!(again.opened_at > 500);
        // 이때 계산한 해시를 meta.json에 새겨 다음 비교부터는 읽기만 한다.
        assert_eq!(read_meta(&dir).unwrap().hash.as_deref(), Some(sha256_hex(bytes).as_str()));
    }

    /// `scan_put` 본문: base64 JPEG을 풀어 임시 폴더에 쓴다(Android는 날 바이트
    /// 본문을 못 넘겨 base64로 받는다). JPEG 매직·크기 검사를 같이 본다.
    #[test]
    fn scan_put_at_writes_jpeg() {
        use base64::Engine;
        let base = temp_base("put");
        let bytes = vec![0xFFu8, 0xD8, 0xFF, 0xD9];
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let out = scan_put_at(&base, &b64).expect("JPEG base64는 받아야 한다");
        assert!(out.starts_with(base.join("cap")), "임시 폴더 안에 써야 한다: {}", out.display());
        assert_eq!(out.extension().and_then(|e| e.to_str()), Some("jpg"));
        assert_eq!(fs::read(&out).expect("쓴 파일"), bytes);
    }

    #[test]
    fn scan_put_at_rejects_bad_input() {
        use base64::Engine;
        let base = temp_base("put-bad");
        let enc = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        // base64가 아님.
        assert!(scan_put_at(&base, "!!!").is_err(), "깨진 base64는 거절");
        // JPEG 매직이 아님.
        assert!(scan_put_at(&base, &enc(b"hi!")).is_err(), "JPEG이 아니면 거절");
        // 너무 짧음(매직 검사 이전에 길이로 걸림).
        assert!(scan_put_at(&base, &enc(&[0xFF, 0xD8])).is_err(), "2바이트는 거절");
        // 거절된 입력은 파일을 남기지 않는다.
        assert!(!base.join("cap").exists() || fs::read_dir(base.join("cap")).map(|mut d| d.next().is_none()).unwrap_or(true));
    }
}
