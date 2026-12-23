//! 종이 스캔 다듬기의 iOS 층 — Vision `VNRecognizeTextRequest`로 쪽의 글자를 읽는다.
//!
//! 좌표 바꿈과 scan-tmp 경로 검사는 플랫폼과 상관 없는 순수 함수라 macOS 호스트에서도
//! `cargo test --lib`로 시험한다. Vision 호출만 `imp`(cfg iOS) 안에 있다. Android는
//! ScanBridge.kt가 ML Kit으로 같은 모양의 결과를 만든다. 결과를 다듬는 일(0~1로 자르기·
//! 빈 줄 버리기·읽는 순서)은 두 판을 한데 모으는 웹(scan-native.ts `ocrPage`)가 한다.
//!
//! 좌표는 쪽이 **보이는 모양**(EXIF 방향을 적용한 모양) 기준이다. 쪽 파일을 Vision에 그대로
//! 넘기면(`initWithURL:options:`) Vision이 파일을 읽으며 EXIF 방향을 같이 적용한다 — EXIF 6·8로
//! 찍힌 쪽도 바로 선 쪽과 같은 상자가 나온다(개발 맥 macOS 26 하네스에서 확인. 기기에서는
//! IT/E2E로 확인해야 한다).
//!
//! 인식은 기기 안에서만 된다(Apple: "all of Vision's processing happens on the user's
//! device"). 로그에 인식한 글은 남기지 않는다(줄 수·실패 사유만).

#![allow(dead_code)] // Android·호스트 빌드에서는 imp만 빠져 순수 함수 몫이 안 쓰인다.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// 인식한 글 한 줄. 좌표는 쪽 이미지 기준 0~1, 왼쪽 위가 원점(웹 `OcrLine`과 같은 모양).
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OcrLine {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Vision `boundingBox`(정규화 좌표, 왼쪽 **아래**가 원점)를 왼쪽 위 원점으로 바꾼다:
/// y ← 1 − (y + h). 너비·높이는 그대로다.
pub(crate) fn to_top_left(x: f64, y: f64, w: f64, h: f64) -> [f64; 4] {
    [x, 1.0 - (y + h), w, h]
}

/// `raw`가 `root` 안의 보통 파일인지 확인하고 정규화한 절대 경로를 돌려준다(`scan_read`와 같은 규칙).
/// 바깥 파일·폴더·심볼릭 링크로 밖으로 나가는 파일·없는 파일은 None이다. root는 인자로 받아
/// 호스트 시험이 `files_dir()` 없이 돈다.
pub(crate) fn scan_file_at(root: &Path, raw: &str) -> Option<PathBuf> {
    let file = fs::canonicalize(raw).ok()?;
    let root = fs::canonicalize(root).ok()?;
    if !file.starts_with(&root) || !file.is_file() {
        return None;
    }
    Some(file)
}

#[cfg(target_os = "ios")]
pub use imp::recognize;

/// 다른 판은 글자를 읽지 못한다(Android는 ScanBridge.kt가 ML Kit으로 웹에 바로 답한다).
#[cfg(not(target_os = "ios"))]
pub fn recognize(_path: &Path) -> Vec<OcrLine> {
    Vec::new()
}

/// 쪽 이미지의 글 줄을 인식한다(iOS: Vision). 한국어를 못 읽는 판·실패는 빈 목록이다.
#[cfg(target_os = "ios")]
mod imp {
    use std::ffi::{c_void, CStr};
    use std::path::Path;
    use std::ptr;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, sel};
    use objc2_core_foundation::CGRect;
    use objc2_foundation::{NSArray, NSString, NSURL};

    use super::{to_top_left, OcrLine};
    use crate::log_s0;

    /// Vision의 정확 모드(`VNRequestTextRecognitionLevelAccurate`).
    const LEVEL_ACCURATE: isize = 0;

    /// 올린 Vision.framework의 핸들. 한 번 올리면 프로세스가 끝날 때까지 닫지 않는다. 앱은 Vision을
    /// 정적으로 링크하지 않는다(ios_scan.rs가 VisionKit을 다루는 방식과 같다).
    static VISION: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

    /// 프레임워크를 프로세스에 올리고 핸들을 돌려준다(이미 올라 있으면 그대로). 못 올리면 null.
    fn framework(slot: &'static AtomicPtr<c_void>, path: &CStr) -> *mut c_void {
        let mut handle = slot.load(Ordering::Relaxed);
        if handle.is_null() {
            // SAFETY: 경로는 상수 C 문자열이고 dlopen은 스레드 안전이다. 핸들은 닫지 않는다(프로세스 수명).
            handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
            // 두 스레드가 같이 올렸으면 먼저 저장된 핸들을 쓴다(둘 다 유효하다).
            let _ = slot.compare_exchange(ptr::null_mut(), handle, Ordering::Release, Ordering::Relaxed);
            handle = slot.load(Ordering::Relaxed);
        }
        handle
    }

    /// Objective-C 오류 객체를 사람이 읽는 글로. nil이면 "no error".
    unsafe fn describe(err: *mut AnyObject) -> String {
        if err.is_null() {
            return "no error".into();
        }
        let desc: Option<Retained<NSString>> = msg_send![err, localizedDescription];
        desc.map(|d| d.to_string()).unwrap_or_else(|| "unknown error".into())
    }

    /// 쪽 이미지의 글 줄을 읽는다. 글자를 찾지 못하거나 실패하면 빈 목록 — 화면으로 예외가 나가지 않는다.
    pub fn recognize(path: &Path) -> Vec<OcrLine> {
        if framework(&VISION, c"/System/Library/Frameworks/Vision.framework/Vision").is_null() {
            log_s0("ocr: Vision not available");
            return Vec::new();
        }
        let (Some(request_cls), Some(handler_cls)) =
            (AnyClass::get(c"VNRecognizeTextRequest"), AnyClass::get(c"VNImageRequestHandler"))
        else {
            log_s0("ocr: Vision classes missing");
            return Vec::new();
        };
        // SAFETY: 아래 호출은 모두 Vision 헤더(VNRecognizeTextRequest.h·VNRequestHandler.h·VNObservation.h)의
        // 선언과 같은 셀렉터·인자형이다. 인식 결과는 풀 안에서 Rust 문자열로 만든다.
        unsafe { autoreleasepool(|_| run(path, request_cls, handler_cls)) }
    }

    unsafe fn run(path: &Path, request_cls: &AnyClass, handler_cls: &AnyClass) -> Vec<OcrLine> {
        // 요청: alloc + initWithCompletionHandler:(nil). 글자 인식은 performRequests가 끝날 때까지 기다리므로
        // 완료 블록은 쓰지 않는다.
        let request: *mut AnyObject = msg_send![request_cls, alloc];
        let no_completion: *mut AnyObject = ptr::null_mut();
        let made: Option<Retained<AnyObject>> = Retained::from_raw(msg_send![request, initWithCompletionHandler: no_completion]);
        let Some(request) = made else {
            log_s0("ocr: request init failed");
            return Vec::new();
        };
        let _: () = msg_send![&*request, setRecognitionLevel: LEVEL_ACCURATE];

        // 한국어(ko-KR)는 정확 모드 3판(iOS 16)부터다. 버전을 세는 대신 Vision에 직접 묻는다(iOS 15+).
        let can_ask: Bool = msg_send![&*request, respondsToSelector: sel!(supportedRecognitionLanguagesAndReturnError:)];
        let mut err: *mut AnyObject = ptr::null_mut();
        let languages: Option<Retained<NSArray<NSString>>> = if can_ask.as_bool() {
            msg_send![&*request, supportedRecognitionLanguagesAndReturnError: &mut err as *mut *mut AnyObject]
        } else {
            None
        };
        let korean = languages.is_some_and(|ls| ls.to_vec().iter().any(|l| l.to_string() == "ko-KR"));
        if !korean {
            log_s0(&format!("ocr: Korean not supported ({})", describe(err)));
            return Vec::new();
        }
        let ko = NSString::from_str("ko-KR");
        let en = NSString::from_str("en-US");
        let languages = NSArray::from_slice(&[&*ko, &*en]);
        let _: () = msg_send![&*request, setRecognitionLanguages: &*languages];
        let _: () = msg_send![&*request, setUsesLanguageCorrection: Bool::YES];

        // 처리기: alloc + initWithURL:options:(options 없음). 그림은 Vision이 ImageIO로 읽는다(EXIF 방향 포함).
        // 못 읽는 파일(없는 파일·그림이 아닌 파일)은 performRequests가 실패한다 → 빈 목록.
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let handler: *mut AnyObject = msg_send![handler_cls, alloc];
        let no_options: *mut AnyObject = ptr::null_mut();
        let made: Option<Retained<AnyObject>> = Retained::from_raw(msg_send![handler, initWithURL: &*url, options: no_options]);
        let Some(handler) = made else {
            log_s0("ocr: handler init failed");
            return Vec::new();
        };
        let requests = NSArray::from_slice(&[&*request]);
        err = ptr::null_mut();
        let ok: Bool = msg_send![&*handler, performRequests: &*requests, error: &mut err as *mut *mut AnyObject];
        if !ok.as_bool() {
            log_s0(&format!("ocr: Vision failed ({})", describe(err)));
            return Vec::new();
        }

        // 관찰(한 줄)마다 첫 후보의 글자와 상자를 가져온다. 상자는 정규화 좌표, 왼쪽 아래 원점.
        let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
        let mut out = Vec::new();
        for observation in results.map(|r| r.to_vec()).unwrap_or_default() {
            let candidates: Option<Retained<NSArray<AnyObject>>> = msg_send![&*observation, topCandidates: 1usize];
            let Some(candidate) = candidates.and_then(|c| c.firstObject()) else { continue };
            let text: Option<Retained<NSString>> = msg_send![&*candidate, string];
            let Some(text) = text else { continue };
            let text = text.to_string();
            let rect: CGRect = msg_send![&*observation, boundingBox];
            let [x, y, w, h] = to_top_left(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
            out.push(OcrLine { text, x, y, w, h });
        }
        log_s0(&format!("ocr: {} lines", out.len()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험용 폴더. Drop에서 지운다.
    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("dw-ios-ocr-test-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            TempRoot(dir)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn vision_box_moves_to_top_left_origin() {
        // 왼쪽 아래 원점 (x .1, y .2, w .5, h .05) → 맨 위부터 1 − (.2 + .05) = .75.
        assert_eq!(to_top_left(0.1, 0.2, 0.5, 0.05), [0.1, 0.75, 0.5, 0.05]);
        // 이미지 맨 아래에 붙은 줄: 위 y = 1 − (0 + .04) = .96.
        assert_eq!(to_top_left(0.0, 0.0, 1.0, 0.04), [0.0, 0.96, 1.0, 0.04]);
        // 이미지 맨 위에 붙은 줄: 위 y = 1 − (.96 + .04) = 0.
        assert_eq!(to_top_left(0.25, 0.96, 0.5, 0.04), [0.25, 0.0, 0.5, 0.04]);
    }

    #[test]
    fn scan_file_must_be_a_file_inside_scan_tmp() {
        let base = TempRoot::new("guard");
        let root = base.0.join("scan-tmp");
        fs::create_dir_all(root.join("sub")).unwrap();
        let page = root.join("page-001.jpg");
        fs::write(&page, b"jpg").unwrap();
        // 안(직계·깊은 하위 폴더)은 통과하고 경로를 정규화한다.
        assert_eq!(scan_file_at(&root, page.to_str().unwrap()), fs::canonicalize(&page).ok());
        let nested = root.join("sub/page-002.jpg");
        fs::write(&nested, b"jpg").unwrap();
        assert_eq!(scan_file_at(&root, nested.to_str().unwrap()), fs::canonicalize(&nested).ok());
        // 바깥 파일, 이름이 비슷한 옆 폴더(scan-tmp2), 폴더 자체, 없는 파일은 막는다.
        let outside = base.0.join("page-001.jpg");
        fs::write(&outside, b"jpg").unwrap();
        assert_eq!(scan_file_at(&root, outside.to_str().unwrap()), None);
        let decoy = base.0.join("scan-tmp2");
        fs::create_dir_all(&decoy).unwrap();
        let decoy_file = decoy.join("page-001.jpg");
        fs::write(&decoy_file, b"jpg").unwrap();
        assert_eq!(scan_file_at(&root, decoy_file.to_str().unwrap()), None);
        assert_eq!(scan_file_at(&root, root.to_str().unwrap()), None);
        assert_eq!(scan_file_at(&root, root.join("missing.jpg").to_str().unwrap()), None);
    }

    #[cfg(unix)]
    #[test]
    fn scan_file_symlink_leaving_scan_tmp_is_refused() {
        use std::os::unix::fs::symlink;
        let base = TempRoot::new("symlink");
        let root = base.0.join("scan-tmp");
        fs::create_dir_all(&root).unwrap();
        let outside = base.0.join("secret.txt");
        fs::write(&outside, b"secret").unwrap();
        let link = root.join("page-001.jpg");
        symlink(&outside, &link).unwrap();
        assert_eq!(scan_file_at(&root, link.to_str().unwrap()), None);
        // 폴더 안을 가리키는 링크도 정규화하면 밖이다.
        let link_dir = root.join("sub");
        symlink(&base.0, &link_dir).unwrap();
        assert_eq!(scan_file_at(&root, link_dir.join("secret.txt").to_str().unwrap()), None);
    }
}
