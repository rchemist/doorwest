//! 인쇄·PDF 내보내기: 웹뷰(print.ts가 쪽 SVG를 인쇄 매체에만 보이게 깔아 둔 상태)를
//! macOS는 WKWebView 인쇄 작업으로, Windows는 WebView2 인쇄(print_win.rs)로 돌린다. 인쇄는 macOS 인쇄 창을 띄우고, PDF는 창 없이
//! 고른 경로에 쓴다. 판형은 문서 첫 쪽 크기, 여백 0(여백은 쪽 SVG 안에 있다).
//!
//! WKWebView 인쇄는 `runOperation`(동기)으로 돌리면 빈 쪽이 나오므로 창에 붙여
//! `runOperationModalForWindow`로 돌리고, 끝남은 위임 객체의 콜백으로 받는다.

use crate::store::StoreError;
use tauri::WebviewWindow;

#[tauri::command]
pub async fn print_document(
    window: WebviewWindow,
    pdf_path: Option<String>,
    width_mm: f64,
    height_mm: f64,
) -> Result<bool, StoreError> {
    if !(width_mm > 0.0 && height_mm > 0.0) {
        return Err(StoreError("bad-size"));
    }
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        window
            .with_webview(move |wv| {
                // with_webview 클로저는 메인 스레드에서 돈다.
                mac::run(wv.inner(), wv.ns_window(), pdf_path, width_mm, height_mm, tx);
            })
            .map_err(|_| StoreError("io"))?;
        let ok = tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(false))
            .await
            .map_err(|_| StoreError("io"))?;
        crate::log_dw(&format!("print_document ok={}", ok));
        Ok(ok)
    }
    #[cfg(windows)]
    {
        let ok = match pdf_path {
            Some(path) => win::export_pdf(&window, path, width_mm, height_mm).await?,
            // 미리 보기 창은 끝남을 알리지 않는다. 쪽은 print.ts가 afterprint에 치운다.
            None => win::show_print_ui(&window).await?,
        };
        crate::log_dw(&format!("print_document ok={ok}"));
        Ok(ok)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, pdf_path);
        Err(StoreError("unsupported"))
    }
}

/// Office 문서 인쇄: 엔진이 뽑은 PDF를 PDFKit으로 인쇄 창에 넘긴다. 인쇄하면 true, 취소하면 false.
/// `page_sized`면 문서 첫 쪽 크기를 용지로 쓰고, 아니면(슬라이드) 프린터 기본 용지에 맞춰 줄인다.
#[tauri::command]
pub async fn print_office(window: WebviewWindow, key: u64, page_sized: bool) -> Result<bool, StoreError> {
    #[cfg(target_os = "macos")]
    {
        let pdf = TempPdf::new();
        crate::engine::lok::office_export_pdf(key, pdf.0.to_string_lossy().into_owned())
            .await
            .map_err(|e| StoreError(e.0))?;
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let path = pdf.0.clone();
        window
            .with_webview(move |wv| mac::run_pdf(wv.ns_window(), &path, page_sized, tx))
            .map_err(|_| StoreError("io"))?;
        let ok = tauri::async_runtime::spawn_blocking(move || rx.recv())
            .await
            .map_err(|_| StoreError("io"))?
            .map_err(|_| StoreError("io"))?;
        crate::log_dw(&format!("print_office ok={ok}"));
        Ok(ok)
    }
    #[cfg(windows)]
    {
        let pdf = TempPdf::new();
        crate::engine::lok::office_export_pdf(key, pdf.0.to_string_lossy().into_owned())
            .await
            .map_err(|e| StoreError(e.0))?;
        let owner = window.hwnd().map_err(|_| StoreError("io"))?.0 as isize;
        let ok = tauri::async_runtime::spawn_blocking(move || win::print_pdf(owner, &pdf.0, page_sized))
            .await
            .map_err(|_| StoreError("io"))?
            .map_err(|e| {
                crate::log_dw(&format!("print_office failed: {e}"));
                StoreError("io")
            })?;
        crate::log_dw(&format!("print_office ok={ok}"));
        Ok(ok)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, key, page_sized);
        Err(StoreError("unsupported"))
    }
}

/// PDF 탭 인쇄: 화면이 넘긴 PDF 바이트를 임시 파일로 두고 OS 인쇄 창에 넘긴다. 용지는 프린터 기본에 맞춘다.
#[tauri::command]
pub async fn print_pdf_bytes(window: WebviewWindow, b64: String) -> Result<bool, StoreError> {
    #[cfg(any(target_os = "macos", windows))]
    {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| StoreError("io"))?;
        let pdf = TempPdf::new();
        std::fs::write(&pdf.0, bytes).map_err(|_| StoreError("io"))?;
        #[cfg(target_os = "macos")]
        let ok = {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let path = pdf.0.clone();
            window
                .with_webview(move |wv| mac::run_pdf(wv.ns_window(), &path, false, tx))
                .map_err(|_| StoreError("io"))?;
            tauri::async_runtime::spawn_blocking(move || rx.recv())
                .await
                .map_err(|_| StoreError("io"))?
                .map_err(|_| StoreError("io"))?
        };
        #[cfg(windows)]
        let ok = {
            let owner = window.hwnd().map_err(|_| StoreError("io"))?.0 as isize;
            tauri::async_runtime::spawn_blocking(move || win::print_pdf(owner, &pdf.0, false))
                .await
                .map_err(|_| StoreError("io"))?
                .map_err(|e| {
                    crate::log_dw(&format!("print_pdf_bytes failed: {e}"));
                    StoreError("io")
                })?
        };
        crate::log_dw(&format!("print_pdf_bytes ok={ok}"));
        Ok(ok)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window, b64);
        Err(StoreError("unsupported"))
    }
}

/// 인쇄가 끝날 때까지만 두는 PDF. 문서 내용이 담기므로 어느 길로 끝나든 지운다.
#[cfg(any(target_os = "macos", windows))]
struct TempPdf(std::path::PathBuf);

#[cfg(any(target_os = "macos", windows))]
impl TempPdf {
    fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Self(std::env::temp_dir().join(format!("doorwest-print-{}-{nanos}.pdf", std::process::id())))
    }
}

#[cfg(any(target_os = "macos", windows))]
impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(windows)]
#[path = "print_win.rs"]
mod win;

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::sync::mpsc::Sender;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool, NSObject};
    use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadMarker};
    use objc2_app_kit::{
        NSPaperOrientation, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob,
        NSPrintingPaginationMode, NSWindow,
    };
    use objc2_foundation::{NSSize, NSString, NSURL};
    use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPrintScalingMode};
    use objc2_web_kit::WKWebView;

    pub struct Ivars {
        done: RefCell<Option<Sender<bool>>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "DWPrintDelegate"]
        #[ivars = Ivars]
        struct PrintDelegate;

        impl PrintDelegate {
            #[unsafe(method(printOperationDidRun:success:contextInfo:))]
            fn did_run(&self, _op: &NSPrintOperation, success: Bool, _ctx: *mut c_void) {
                if let Some(tx) = self.ivars().done.borrow_mut().take() {
                    let _ = tx.send(success.as_bool());
                }
            }
        }
    );

    impl PrintDelegate {
        fn new(done: Sender<bool>) -> Retained<Self> {
            let this = Self::alloc().set_ivars(Ivars { done: RefCell::new(Some(done)) });
            unsafe { msg_send![super(this), init] }
        }
    }

    thread_local! {
        // NSPrintOperation은 위임을 붙잡지 않으므로 다음 인쇄까지 여기서 붙잡아 둔다.
        static LAST_DELEGATE: RefCell<Option<Retained<PrintDelegate>>> = const { RefCell::new(None) };
    }

    const PT_PER_MM: f64 = 72.0 / 25.4;

    pub fn run(
        webview: *mut c_void,
        ns_window: *mut c_void,
        pdf_path: Option<String>,
        width_mm: f64,
        height_mm: f64,
        done: Sender<bool>,
    ) {
        if webview.is_null() || ns_window.is_null() {
            let _ = done.send(false);
            return;
        }
        // SAFETY: wry가 준 포인터는 이 창의 WKWebView·NSWindow이고, 메인 스레드에서 쓴다.
        let webview: &WKWebView = unsafe { &*(webview as *const WKWebView) };
        let window: &NSWindow = unsafe { &*(ns_window as *const NSWindow) };

        let info = copied_info();
        set_full_page(&info, width_mm * PT_PER_MM, height_mm * PT_PER_MM);
        info.setHorizontallyCentered(false);
        info.setVerticallyCentered(false);
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Automatic);

        let to_pdf = pdf_path.is_some();
        if let Some(path) = pdf_path {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
            unsafe {
                info.setJobDisposition(NSPrintSaveJob);
                let dict = info.dictionary();
                let obj: &AnyObject = &url;
                dict.insert(NSPrintJobSavingURL, obj);
            }
        }

        let op = unsafe { webview.printOperationWithPrintInfo(&info) };
        op.setShowsPrintPanel(!to_pdf);
        op.setShowsProgressPanel(true);
        // WKWebView 인쇄 뷰는 크기가 0이면 빈 쪽을 낸다.
        if let Some(view) = op.view() {
            view.setFrame(webview.bounds());
        }

        start(&op, window, done);
    }

    /// 이 인쇄에서만 바꿔 쓸 설정(공용 설정은 그대로 둔다).
    fn copied_info() -> Retained<NSPrintInfo> {
        unsafe {
            let shared = NSPrintInfo::sharedPrintInfo();
            NSPrintInfo::initWithDictionary(NSPrintInfo::alloc(), &shared.dictionary())
        }
    }

    fn set_orientation(info: &NSPrintInfo, w: f64, h: f64) {
        info.setOrientation(if w > h {
            NSPaperOrientation::Landscape
        } else {
            NSPaperOrientation::Portrait
        });
    }

    /// 용지를 문서 쪽 크기(pt)로 하고 여백을 없앤다(여백은 쪽 안에 있다).
    fn set_full_page(info: &NSPrintInfo, w: f64, h: f64) {
        info.setPaperSize(NSSize::new(w, h));
        set_orientation(info, w, h);
        info.setTopMargin(0.0);
        info.setBottomMargin(0.0);
        info.setLeftMargin(0.0);
        info.setRightMargin(0.0);
    }

    /// 읽지 못하는 PDF면 `done`을 버린다(받는 쪽은 실패로 본다 — 취소의 false와 가른다).
    pub fn run_pdf(ns_window: *mut c_void, path: &std::path::Path, page_sized: bool, done: Sender<bool>) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        if ns_window.is_null() {
            return;
        }
        // SAFETY: wry가 준 이 창의 NSWindow이고, 메인 스레드에서 쓴다.
        let window: &NSWindow = unsafe { &*(ns_window as *const NSWindow) };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let info = copied_info();
        let op = unsafe {
            let Some(doc) = PDFDocument::initWithURL(PDFDocument::alloc(), &url) else { return };
            let Some(first) = doc.pageAtIndex(0) else { return };
            let size = first.boundsForBox(PDFDisplayBox::MediaBox).size;
            if page_sized {
                set_full_page(&info, size.width, size.height);
            } else {
                set_orientation(&info, size.width, size.height);
            }
            let scaling = PDFPrintScalingMode::PageScaleDownToFit;
            doc.printOperationForPrintInfo_scalingMode_autoRotate(Some(&info), scaling, true, mtm)
        };
        let Some(op) = op else { return };
        op.setShowsPrintPanel(true);
        op.setShowsProgressPanel(true);
        start(&op, window, done);
    }

    fn start(op: &NSPrintOperation, window: &NSWindow, done: Sender<bool>) {
        let delegate = PrintDelegate::new(done);
        unsafe {
            op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                window,
                Some(&delegate),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                std::ptr::null_mut(),
            );
        }
        LAST_DELEGATE.with(|d| *d.borrow_mut() = Some(delegate));
    }
}
