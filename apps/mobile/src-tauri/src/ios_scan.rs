//! iOS 종이 스캔: VisionKit 문서 카메라(VNDocumentCameraViewController)를 띄우고,
//! 끝나면 쪽마다 긴 변 2000px 이하·JPEG(품질 0.95)로 `files/scan-tmp/<번호>/`에 써서 경로 목록을 돌려준다.
//! 스캔한 이미지는 기기 밖으로 나가지 않는다(VisionKit은 OS 내장·기기 안 처리).
//!
//! 앱이 VisionKit을 링크하지 않으므로 처음 부를 때 dlopen으로 올리고(request_review의 StoreKit과 같은 방식),
//! 델리게이트만 `define_class!`로 만든다. 카메라 권한 질문은 문서 카메라가 처음 뜰 때 iOS가 한다.
//! UIGraphicsBeginImageContext 계열은 deprecated지만 스레드 어디서나 쓸 수 있어 인코딩 스레드에서 쓴다.
//! 결과는 std 채널로 기다린다(명령 쪽에서 spawn_blocking).

use std::cell::RefCell;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObject;
#[allow(deprecated)]
use objc2_ui_kit::{UIGraphicsBeginImageContextWithOptions, UIGraphicsEndImageContext, UIGraphicsGetImageFromCurrentImageContext, UIImage, UIViewController};

use super::ios::top_controller;
use super::{log_s0, scan_root};

/// 쪽 이미지의 긴 변 상한(px).
const MAX_SIDE: f64 = 2000.0;
/// 쪽 JPEG 화질. 펴기 출력(`dewarp.rs` 90)과 이중 손실을 줄이려고 0.8에서 올렸다(2026-11-28).
const JPEG_QUALITY: f64 = 0.95;

/// 스캔 한 번의 결과.
pub enum Outcome {
    /// 쪽 순서대로 쓴 JPEG 경로.
    Done(Vec<String>),
    /// 취소·실패(조용히 돌아간다).
    Quiet,
    /// 이 기기에 문서 카메라가 없다(시뮬레이터 등).
    Unsupported,
}

/// 문서 카메라가 떠 있는 동안 true(겹쳐 띄우지 않는다).
static BUSY: AtomicBool = AtomicBool::new(false);

struct ScanState {
    tx: Mutex<Option<Sender<Outcome>>>,
}

impl ScanState {
    fn send(&self, o: Outcome) {
        if let Some(tx) = self.tx.lock().ok().and_then(|mut g| g.take()) {
            let _ = tx.send(o);
        }
        BUSY.store(false, Ordering::SeqCst);
    }
}

define_class!(
    // SAFETY: NSObject는 서브클래스 제약이 없고, 델리게이트는 메인 스레드에서만 만들고 쓴다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWScanDelegate"]
    #[ivars = ScanState]
    struct ScanDelegate;

    // VNDocumentCameraViewControllerDelegate(선택 메서드 3개). 프로토콜 형식은 아래 `adopt_protocol`에서 붙인다.
    impl ScanDelegate {
        #[unsafe(method(documentCameraViewController:didFinishWithScan:))]
        fn did_finish(&self, controller: &UIViewController, scan: &AnyObject) {
            // SAFETY: VNDocumentCameraScan의 pageCount·imageOfPageAtIndex: (iOS 13+). 메인 스레드.
            let count: usize = unsafe { msg_send![scan, pageCount] };
            let mut images: Vec<Retained<UIImage>> = Vec::with_capacity(count);
            for i in 0..count {
                let img: Option<Retained<UIImage>> = unsafe { msg_send![scan, imageOfPageAtIndex: i] };
                if let Some(img) = img {
                    images.push(img);
                }
            }
            controller.dismissViewControllerAnimated_completion(true, None);
            HOLD.with(|h| h.borrow_mut().take());
            // 인코딩은 메인 스레드를 붙잡지 않게 다른 스레드에서 한다(UIImage는 읽기만 한다).
            let Some(tx) = self.ivars().tx.lock().ok().and_then(|mut g| g.take()) else { return };
            let wrapped = SendImages(images);
            std::thread::spawn(move || {
                let o = match encode_pages(wrapped.0) {
                    Some(paths) if !paths.is_empty() => Outcome::Done(paths),
                    _ => Outcome::Quiet,
                };
                let _ = tx.send(o);
                BUSY.store(false, Ordering::SeqCst);
            });
        }

        #[unsafe(method(documentCameraViewControllerDidCancel:))]
        fn did_cancel(&self, controller: &UIViewController) {
            controller.dismissViewControllerAnimated_completion(true, None);
            HOLD.with(|h| h.borrow_mut().take());
            self.ivars().send(Outcome::Quiet);
        }

        #[unsafe(method(documentCameraViewController:didFailWithError:))]
        fn did_fail(&self, controller: &UIViewController, _error: &AnyObject) {
            log_s0("scan: camera failed");
            controller.dismissViewControllerAnimated_completion(true, None);
            HOLD.with(|h| h.borrow_mut().take());
            self.ivars().send(Outcome::Quiet);
        }
    }
);

thread_local! {
    /// 문서 카메라의 delegate는 약한 참조라 끝날 때까지 여기서 붙들어 둔다(메인 스레드 전용).
    static HOLD: RefCell<Option<Retained<ScanDelegate>>> = const { RefCell::new(None) };
}

struct SendImages(Vec<Retained<UIImage>>);
// SAFETY: UIImage는 만든 뒤 바뀌지 않으며, 읽고 그리는 일은 어느 스레드에서 해도 된다.
unsafe impl Send for SendImages {}

/// VisionKit 프레임워크를 프로세스에 올린다(이미 올라 있으면 그대로).
fn load_vision_kit() -> bool {
    use std::sync::OnceLock;
    static LOADED: OnceLock<bool> = OnceLock::new();
    *LOADED.get_or_init(|| {
        // SAFETY: 시스템 프레임워크 경로를 상수 C 문자열로 넘긴다. 핸들은 닫지 않는다(프로세스 수명).
        let h = unsafe { libc::dlopen(c"/System/Library/Frameworks/VisionKit.framework/VisionKit".as_ptr(), libc::RTLD_LAZY) };
        !h.is_null()
    })
}

/// 델리게이트 클래스가 VNDocumentCameraViewControllerDelegate를 따른다고 런타임에 밝힌다(가능할 때만).
fn adopt_protocol() {
    use objc2::runtime::AnyProtocol;
    let Some(proto) = AnyProtocol::get(c"VNDocumentCameraViewControllerDelegate") else { return };
    // SAFETY: 위 프로토콜을 이 클래스에 한 번 더하는 것뿐이다(중복이면 무시된다).
    unsafe {
        objc2::ffi::class_addProtocol(ScanDelegate::class() as *const AnyClass as *mut _, proto as *const AnyProtocol as *const _);
    }
}

/// 문서 카메라를 띄운다. `start`는 메인 스레드에서 부른다. 결과는 `tx`로 한 번 간다.
pub fn present(mtm: MainThreadMarker, pv: &tauri::webview::PlatformWebview, tx: Sender<Outcome>) {
    if BUSY.swap(true, Ordering::SeqCst) {
        let _ = tx.send(Outcome::Quiet);
        return;
    }
    let fail = |tx: Sender<Outcome>, o: Outcome| {
        BUSY.store(false, Ordering::SeqCst);
        let _ = tx.send(o);
    };
    if !load_vision_kit() {
        log_s0("scan: VisionKit not available");
        return fail(tx, Outcome::Unsupported);
    }
    let Some(class) = AnyClass::get(c"VNDocumentCameraViewController") else {
        return fail(tx, Outcome::Unsupported);
    };
    // SAFETY: 클래스 메서드 isSupported(iOS 13+)는 인자 없이 BOOL을 돌려준다.
    let supported: bool = unsafe { msg_send![class, isSupported] };
    if !supported {
        log_s0("scan: document camera unsupported");
        return fail(tx, Outcome::Unsupported);
    }
    let Some(top) = top_controller(pv) else { return fail(tx, Outcome::Quiet) };
    adopt_protocol();
    let delegate = ScanDelegate::alloc(mtm).set_ivars(ScanState { tx: Mutex::new(Some(tx)) });
    let delegate: Retained<ScanDelegate> = unsafe { msg_send![super(delegate), init] };
    // SAFETY: alloc/init으로 만든 UIViewController 서브클래스. delegate는 HOLD가 붙들고 있다.
    let vc: Option<Retained<UIViewController>> = unsafe {
        let obj: *mut AnyObject = msg_send![class, alloc];
        let obj: *mut AnyObject = msg_send![obj, init];
        Retained::from_raw(obj as *mut UIViewController)
    };
    let Some(vc) = vc else {
        delegate.ivars().send(Outcome::Quiet);
        return;
    };
    unsafe {
        let _: () = msg_send![&*vc, setDelegate: &*delegate];
    }
    HOLD.with(|h| *h.borrow_mut() = Some(delegate));
    top.presentViewController_animated_completion(&vc, true, None);
    log_s0("scan: presented");
}

/// 쪽 이미지들을 줄여 JPEG로 쓴다. 실패한 쪽이 있으면 전체를 실패로 본다.
fn encode_pages(images: Vec<Retained<UIImage>>) -> Option<Vec<String>> {
    let root = scan_root();
    let _ = fs::remove_dir_all(&root); // 앞선 스캔의 찌꺼기
    fs::create_dir_all(&root).ok()?;
    let mut paths = Vec::with_capacity(images.len());
    for (i, img) in images.iter().enumerate() {
        let jpeg = jpeg_of(img)?;
        let path = root.join(format!("page-{:03}.jpg", i + 1));
        fs::write(&path, jpeg).ok()?;
        paths.push(path.display().to_string());
    }
    log_s0(&format!("scan: wrote {} pages", paths.len()));
    Some(paths)
}

#[allow(deprecated)]
/// 늘 다시 그려 JPEG으로 만든다(긴 변이 MAX_SIDE를 넘으면 줄인다). 다시 그리면 방향이 픽셀에 구워져
/// EXIF 방향이 1이 된다 — pdf-lib embedJpg와 Rust 펴기(jpeg-decoder)는 EXIF 방향을 보지 않는다.
fn jpeg_of(img: &UIImage) -> Option<Vec<u8>> {
    // SAFETY: 읽기 전용 속성. size는 방향을 적용한 보이는 크기다.
    let (size, scale) = unsafe { (img.size(), img.scale()) };
    let (pw, ph) = (size.width * scale, size.height * scale);
    let long = pw.max(ph);
    if !long.is_finite() || long <= 0.0 {
        return None;
    }
    let k = (MAX_SIDE / long).min(1.0);
    let (w, h) = ((pw * k).round().max(1.0), (ph * k).round().max(1.0));
    // 배율 1의 불투명 문맥에 그려 픽셀 크기를 w×h로 맞춘다. 시작·끝을 짝지어 부른다.
    let upright = {
        UIGraphicsBeginImageContextWithOptions(CGSize::new(w, h), true, 1.0);
        img.drawInRect(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w, h)));
        let out = UIGraphicsGetImageFromCurrentImageContext();
        UIGraphicsEndImageContext();
        out
    }?;
    Some(upright.jpeg_representation(JPEG_QUALITY)?.to_vec())
}
