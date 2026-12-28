//! iOS 전용 다리: 다른 앱이 넘긴 문서 받기, 다른 앱으로 문서 보내기.
//!
//! 받기: 파일 앱·메일의 "공유 → 도어웨스트"로 문서를 넘기면 iOS가 사본을 앱의
//! `Documents/Inbox/`에 넣고 scene의 `openURLContexts`(앱이 꺼져 있었으면 연결 옵션)로 넘긴다.
//! tao가 이를 `RunEvent::Opened`로 넘겨 주면 Android(MainActivity)와 같은 자리인
//! `files/incoming/`에 복사하고 Inbox 사본은 지운 뒤, 웹 화면에 `incoming` 이벤트를 보낸다.
//! 이벤트가 웹 화면 준비보다 먼저 오거나 빠져도 `import_incoming`이 먼저 `sweep_inbox`로
//! Inbox에 남은 문서를 incoming/으로 옮긴다. Inbox는 iOS가 넘겨 준 문서만 두는 곳이라 어느 길로 와도 같다.
//!
//! 보내기: Rust `share_copy`가 만든 `files/out/<이름>`을 UIActivityViewController
//! (iOS 공유 시트)로 띄운다.
//!
//! 인쇄: UIPrintInteractionController. PDF는 파일을 그대로, HWP·HWPX는 print.ts가 그려 둔
//! 인쇄용 DOM을 쪽 크기 그대로의 PDF로 만들어(start_pdf·pdf_step, 조각마다 `print-progress`로 N/M쪽을
//! 알린다) 그 파일을 인쇄한다.
//! 인쇄 화면의 "파일에 저장"·공유가 곧 PDF 내보내기다.
//!
//! 별점: review.ts가 조용한 순간에 `request_review`를 부르면 SKStoreReviewController로 부탁한다.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSArray, NSMutableData, NSRange, NSString, NSURL};
use objc2_ui_kit::{
    UIAction, UIActivityViewController, UIButton, UIButtonType, UIDevice, UIGraphicsBeginPDFContextToData, UIGraphicsBeginPDFPage,
    UIGraphicsEndPDFContext, UIGraphicsGetPDFContextBounds, UIPrintInfo, UIPrintInfoOutputType,
    UIPrintInteractionController, UIPrintPageRenderer, UIUserInterfaceIdiom, UIView, UIViewController,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};

use super::{files_dir, log_s0};

/// 받은 파일 이름에서 경로 구분자·금지 문자를 걷어 낸다(Android safeName과 같은 규칙).
fn safe_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    if cleaned.trim().is_empty() { "document.hwp".to_string() } else { cleaned }
}

/// 열린 파일(file:// 주소)을 incoming/에 복사한다. 복사한 개수를 돌려준다.
fn copy_to_incoming(urls: &[Url]) -> usize {
    let paths: Vec<PathBuf> = urls
        .iter()
        .filter_map(|url| {
            let p = url.to_file_path().ok();
            if p.is_none() {
                log_s0(&format!("opened non-file url ignored: {url}"));
            }
            p
        })
        .collect();
    copy_paths(&paths)
}

/// 파일들을 incoming/에 복사한다. Inbox 사본은 복사 뒤 지운다. 복사한 개수를 돌려준다.
fn copy_paths(paths: &[PathBuf]) -> usize {
    let dir = files_dir().join("incoming");
    let mut copied = 0;
    for src in paths {
        // Android와 같이 incoming/에는 마지막에 받은 문서 하나만 둔다.
        let _ = fs::remove_dir_all(&dir);
        if let Err(e) = fs::create_dir_all(&dir) {
            log_s0(&format!("receive failed mkdir: {e}"));
            continue;
        }
        let name = safe_name(&src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let out = dir.join(&name);
        match fs::copy(src, &out) {
            Ok(n) => {
                copied += 1;
                log_s0(&format!("received {name} bytes={n} from={}", src.display()));
                // iOS가 넣어 준 Inbox 사본은 우리 몫이므로 지운다(쌓이지 않게).
                if is_inbox(src) {
                    let _ = fs::remove_file(src);
                }
            }
            Err(e) => log_s0(&format!("receive failed copy {}: {e}", src.display())),
        }
    }
    copied
}

fn is_inbox(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .is_some_and(|n| n == "Inbox")
}

/// `Documents/Inbox/`에 남은 문서 중 가장 최근 것을 incoming/으로 옮긴다. 나머지는 지운다.
/// 앱 데이터 컨테이너의 HOME 아래 Documents가 iOS의 Inbox 자리다.
pub fn sweep_inbox() {
    let Some(home) = std::env::var_os("HOME") else { return };
    let inbox = PathBuf::from(home).join("Documents").join("Inbox");
    let Ok(entries) = fs::read_dir(&inbox) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .map(|p| (fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    files.sort();
    if let Some((_, newest)) = files.pop() {
        copy_paths(&[newest]);
    }
    for (_, old) in files {
        let _ = fs::remove_file(old);
    }
}

/// `RunEvent::Opened` 처리: 복사하고 웹 화면에 알린다.
pub fn on_opened(app: &AppHandle, urls: &[Url]) {
    if copy_to_incoming(urls) > 0 {
        if let Err(e) = app.emit("incoming", ()) {
            log_s0(&format!("emit incoming failed: {e}"));
        }
    }
}

/// 앱 전용 폴더(files/) 안의 실제 파일만 내보낸다.
fn checked_path(path: &str) -> Option<PathBuf> {
    let file = fs::canonicalize(path).ok()?;
    let root = fs::canonicalize(files_dir()).ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// wry가 붙인 루트 화면에서 맨 위에 떠 있는 화면(앞선 공유 시트 등)까지 내려간다.
pub(crate) fn top_controller(pv: &tauri::webview::PlatformWebview) -> Option<Retained<UIViewController>> {
    let root = pv.view_controller() as *mut UIViewController;
    // SAFETY: wry가 넘겨 준 UIViewController 포인터. 메인 스레드에서만 다룬다.
    let mut top = unsafe { Retained::retain(root) }?;
    while let Some(next) = top.presentedViewController() {
        top = next;
    }
    Some(top)
}

fn is_pad(mtm: MainThreadMarker) -> bool {
    UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad
}

/// 기준 자리 [x, y, w, h](CSS px = 웹뷰 point). 모르면 화면 아래 가운데.
fn anchor_rect(view: &UIView, anchor: Option<[f64; 4]>) -> CGRect {
    let b = view.bounds();
    let [x, y, w, h] = anchor.unwrap_or([b.size.width / 2.0, b.size.height - 1.0, 1.0, 1.0]);
    CGRect::new(CGPoint::new(x, y), CGSize::new(w.max(1.0), h.max(1.0)))
}

/// 공유 시트를 띄운다. 요청을 받아들였으면 true(띄우는 일은 메인 스레드에서 이어진다).
/// `anchor`는 공유 단추의 화면 위치 [x, y, w, h](CSS px = 웹뷰 point)다.
pub fn share_file(webview: &tauri::Webview, path: &str, anchor: Option<[f64; 4]>) -> Result<bool, String> {
    let Some(file) = checked_path(path) else {
        log_s0(&format!("share refused: {path}"));
        return Ok(false);
    };
    webview
        .with_webview(move |pv| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let Some(top) = top_controller(&pv) else { return };
            present_share_file(mtm, &top, anchor, &file);
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// 글 자체를 공유 시트로 보낸다(AI에게 넘기기). AI 앱은 공유된 글은 받지만 .txt 파일은
/// 받지 않는 경우가 많다.
pub fn share_text(webview: &tauri::Webview, text: String, anchor: Option<[f64; 4]>) -> Result<bool, String> {
    if text.trim().is_empty() {
        return Ok(false);
    }
    webview
        .with_webview(move |pv| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let Some(top) = top_controller(&pv) else { return };
            let chars = text.chars().count();
            present_share(mtm, &top, anchor, NSString::from_str(&text).into(), &format!("text chars={chars}"));
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// 파일 하나를 공유 시트로 띄운다.
fn present_share_file(mtm: MainThreadMarker, top: &UIViewController, anchor: Option<[f64; 4]>, file: &Path) {
    let file_str = file.display().to_string();
    let url = NSURL::fileURLWithPath(&NSString::from_str(&file_str));
    present_share(mtm, top, anchor, url.into(), &file_str);
}

/// 공유 시트(UIActivityViewController)에 항목 하나(파일 NSURL 또는 글 NSString)를 넘겨 띄운다.
fn present_share(mtm: MainThreadMarker, top: &UIViewController, anchor: Option<[f64; 4]>, item: Retained<AnyObject>, what: &str) {
    let items = NSArray::from_retained_slice(&[item]);
    // SAFETY: 항목은 NSURL(파일 주소) 또는 NSString(글)이며 둘 다 공유 시트가 받는 형식이다.
    let sheet = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(UIActivityViewController::alloc(mtm), &items, None)
    };
    // iPad는 기준 자리가 없으면 앱이 멈추므로 공유 단추에 붙은 말풍선으로 띄운다.
    // iPhone에는 기준을 주지 않아 화면 아래에서 올라오는 보통 공유 시트로 띄운다.
    // (iOS 26에서 시트가 반쯤 화면 밖에 엉뚱한 크기로 뜨던 것은 앱이 scene 방식이 아니었기
    // 때문이다. Info.plist의 UIApplicationSceneManifest로 고쳤다.)
    if is_pad(mtm) {
        if let (Some(pop), Some(view)) = (sheet.popoverPresentationController(), top.view()) {
            pop.setSourceView(Some(&view));
            pop.setSourceRect(anchor_rect(&view, anchor));
        }
    }
    top.presentViewController_animated_completion(&sheet, true, None);
    log_s0(&format!("share {what}"));
}

/// 그만두기(print_cancel)를 눌렀는지. PDF 만들기를 시작할 때 지운다.
static PRINT_CANCEL: AtomicBool = AtomicBool::new(false);

/// 진행 중인 PDF 만들기를 그만둔다. 다음 조각을 그리기 전에 멈추고 #print-root를 거둔다.
pub fn cancel_print() {
    log_s0("print cancel requested");
    PRINT_CANCEL.store(true, Ordering::SeqCst);
}

/// 웹 화면에 보내는 PDF 만들기 진행(`print-progress` 이벤트). finished면 끝났고 ok는 성공 여부,
/// cancelled는 그만두기로 끝났는지다.
#[derive(Clone, Serialize)]
struct PrintProgress {
    done: isize,
    total: isize,
    finished: bool,
    ok: bool,
    cancelled: bool,
    /// 사본 붙이기(hold)로 요청했을 때, 만든 PDF의 파일 경로(웹 화면이 읽어 쪽을 덧붙인다).
    path: Option<String>,
}

/// 메인 스레드에서만 다루는 UIKit 값을 `run_on_main_thread`로 다음 조각에 넘기기 위한 껍데기.
struct MainOnly<T>(T);
// SAFETY: 안의 값은 메인 스레드에서 만들고, run_on_main_thread(메인 스레드)에서만 꺼내 쓴다.
unsafe impl<T> Send for MainOnly<T> {}

/// 인쇄 화면을 띄울 자리와 이름.
struct Present {
    top: Retained<UIViewController>,
    title: String,
    anchor: Option<[f64; 4]>,
    /// true면 만든 PDF를 인쇄 화면 대신 공유 시트로 보낸다(PDF로 보내기).
    share: bool,
    /// true면 공유 시트도 인쇄 화면도 띄우지 않고 파일 경로만 웹 화면에 알린다(사본 붙이기).
    hold: bool,
}

/// 조각조각 그리는 PDF 한 벌. 그리는 동안 UIKit의 PDF 그리기 문맥이 열려 있다.
struct PdfRun {
    renderer: Retained<UIPrintPageRenderer>,
    data: Retained<NSMutableData>,
    pages: isize,
    next: isize,
    started: Instant,
    wv: tauri::Webview,
    present: Present,
    /// 웹 화면 "그만두기" 단추 위에 겹쳐 둔 투명한 네이티브 단추(cancel_button).
    cancel: Option<Retained<UIButton>>,
}

/// 한 조각에 쓸 최대 시간. 그 뒤에는 런 루프에 양보해 화면(진행 카드)이 움직이게 한다.
const PDF_SLICE: Duration = Duration::from_millis(80);

/// 조각 사이의 쉼. 다음 조각을 곧바로 메인 큐에 걸면 런 루프가 "잠들기 직전" 단계에 이르지 못해
/// Core Animation이 화면을 올리지 못하고(웹뷰가 보내는 화면 갱신도 함께 밀린다) 진행 카드가 멈춰
/// 보인다. 잠깐 쉬었다가 걸어 그 사이에 화면이 올라가게 한다.
const PDF_GAP: Duration = Duration::from_millis(20);

/// 다음 조각을 PDF_GAP 뒤 메인 스레드에 건다.
fn schedule_step(run: PdfRun) {
    let app = run.wv.app_handle().clone();
    let next = MainOnly(run);
    std::thread::spawn(move || {
        std::thread::sleep(PDF_GAP);
        if let Err(e) = app.run_on_main_thread(move || pdf_step(next)) {
            log_s0(&format!("print render: schedule failed {e}"));
        }
    });
}

fn emit_progress(wv: &tauri::Webview, done: isize, total: isize, finished: bool, ok: bool, path: Option<String>) {
    let cancelled = finished && PRINT_CANCEL.load(Ordering::SeqCst);
    let _ = wv.app_handle().emit("print-progress", PrintProgress { done, total, finished, ok, cancelled, path });
}

/// 웹뷰(print.ts가 그려 둔 #print-root)를 쪽 크기 그대로의 PDF로 그리기 시작한다.
///
/// 웹뷰를 인쇄 화면에 바로 넘기면(printFormatter) 프린터 여백 안쪽으로 다시 쪽을 나누므로,
/// 여백 없는 종이(`paperRect` = `printableRect` = 문서 쪽 크기)로 직접 PDF를 만든 뒤 그 파일을
/// 인쇄한다. WebKit은 인쇄할 때 종이보다 넓은 폭으로 배치한 뒤 줄여 그리므로, 쪽 크기를 mm로
/// 고정하면 쪽마다 넘친다. print.ts가 #print-root에 `fit-width`를 붙여 쪽을 인쇄 폭에 맞춘다.
/// 인쇄 화면의 "파일에 저장"·공유도 이 PDF를 그대로 내보낸다.
///
/// UIKit 인쇄 포매터는 메인 스레드에서만 쓸 수 있으므로, 쪽을 조각(PDF_SLICE)으로 나눠 그리고
/// 조각 사이에 런 루프에 양보한다(pdf_step). 조각마다 `print-progress`로 N/M쪽을 알린다.
fn start_pdf(pv: &tauri::webview::PlatformWebview, page_pt: CGSize) -> Option<(Retained<UIPrintPageRenderer>, Retained<NSMutableData>, isize)> {
    // SAFETY: tauri가 넘겨 준 WKWebView 포인터(UIView의 하위 형식). 메인 스레드에서만 다룬다.
    let web = unsafe { Retained::retain(pv.inner() as *mut UIView) }?;
    let t = Instant::now();
    let formatter = web.viewPrintFormatter();
    let renderer = UIPrintPageRenderer::new();
    renderer.addPrintFormatter_startingAtPageAtIndex(&formatter, 0);
    let rect = CGRect::new(CGPoint::new(0.0, 0.0), page_pt);
    // paperRect·printableRect는 읽기 전용 속성이라 KVC로 넣는다(널리 쓰는 방법).
    unsafe {
        let value: *mut AnyObject = msg_send![objc2::class!(NSValue), valueWithCGRect: rect];
        let _: () = msg_send![&*renderer, setValue: value, forKey: &*NSString::from_str("paperRect")];
        let _: () = msg_send![&*renderer, setValue: value, forKey: &*NSString::from_str("printableRect")];
    }
    let pages = renderer.numberOfPages();
    let t_count = t.elapsed().as_millis();
    if pages < 1 {
        log_s0("print render: no pages");
        return None;
    }
    let data = NSMutableData::new();
    // SAFETY: 문서 정보 사전은 넘기지 않는다.
    unsafe { UIGraphicsBeginPDFContextToData(&data, rect, None) };
    renderer.prepareForDrawingPages(NSRange::new(0, pages as usize));
    log_s0(&format!("print render start pages={pages} countMs={t_count} prepareMs={}", t.elapsed().as_millis()));
    Some((renderer, data, pages))
}

/// 한 조각을 그린다. 남은 쪽이 있으면 다음 조각을 메인 스레드 큐 뒤에 건다.
fn pdf_step(state: MainOnly<PdfRun>) {
    let mut run = state.0;
    let Some(mtm) = MainThreadMarker::new() else { return };
    if PRINT_CANCEL.load(Ordering::SeqCst) {
        UIGraphicsEndPDFContext();
        log_s0(&format!("print render cancelled at {}/{}", run.next, run.pages));
        return finish(run, None, mtm);
    }
    let t = Instant::now();
    let from = run.next;
    while run.next < run.pages {
        UIGraphicsBeginPDFPage();
        run.renderer.drawPageAtIndex_inRect(run.next, UIGraphicsGetPDFContextBounds());
        run.next += 1;
        if t.elapsed() >= PDF_SLICE {
            break;
        }
    }
    log_s0(&format!("print render slice {from}..{} ms={}", run.next, t.elapsed().as_millis()));
    emit_progress(&run.wv, run.next, run.pages, false, true, None);
    if run.next < run.pages {
        schedule_step(run);
        return;
    }
    UIGraphicsEndPDFContext();
    let out = write_pdf(&run.data, &run.present.title);
    log_s0(&format!(
        "print render pages={} bytes={} totalMs={}",
        run.pages,
        run.data.length(),
        run.started.elapsed().as_millis()
    ));
    finish(run, out, mtm)
}

fn write_pdf(data: &NSMutableData, title: &str) -> Option<PathBuf> {
    let dir = files_dir().join("out");
    fs::create_dir_all(&dir).ok()?;
    let out = dir.join(safe_name(&format!("{title}.pdf")));
    if !data.writeToFile_atomically(&NSString::from_str(&out.display().to_string()), true) {
        log_s0(&format!("print render: write failed {}", out.display()));
        return None;
    }
    Some(out)
}

/// 웹 화면의 "그만두기" 단추 자리 [x, y, w, h](CSS px = 웹뷰 point)에 투명한 네이티브 단추를 겹친다.
/// 인쇄 포매터가 그리는 동안 WebKit은 화면은 고쳐 그리지만 누름을 웹 페이지에 넘기지 않아서,
/// 웹 단추만으로는 그만둘 수 없다. 이 단추가 대신 받아 cancel_print를 부른다.
fn cancel_button(mtm: MainThreadMarker, top: &UIViewController, rect: [f64; 4]) -> Option<Retained<UIButton>> {
    let view = top.view()?;
    let handler = block2::RcBlock::new(|_: std::ptr::NonNull<UIAction>| cancel_print());
    // SAFETY: 블록은 UIAction이 복사해 간직한다. 넘기는 포인터는 이 호출 동안 살아 있다.
    let action = unsafe { UIAction::actionWithHandler(block2::RcBlock::as_ptr(&handler), mtm) };
    let button = UIButton::buttonWithType_primaryAction(UIButtonType::Custom, Some(&action), mtm);
    let [x, y, w, h] = rect;
    button.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h)));
    view.addSubview(&button);
    Some(button)
}

/// PDF 만들기가 끝났다(성공·실패·그만두기). #print-root를 거두고 웹 화면에 알린 뒤, 만들었으면 인쇄 화면을 띄운다.
fn finish(run: PdfRun, file: Option<PathBuf>, mtm: MainThreadMarker) {
    if let Some(b) = &run.cancel {
        b.removeFromSuperview();
    }
    // 웹뷰 인쇄용 DOM을 거둔다.
    let _ = run.wv.eval("window.__dwPrintDone && window.__dwPrintDone()");
    let held = if run.present.hold { file.as_ref().map(|f| f.display().to_string()) } else { None };
    emit_progress(&run.wv, run.next, run.pages, true, file.is_some(), held);
    if let Some(f) = file {
        if run.present.hold {
            // 웹 화면이 받아 사본 쪽을 붙인 뒤 직접 공유 시트를 띄운다.
        } else if run.present.share {
            present_share_file(mtm, &run.present.top, run.present.anchor, &f);
        } else {
            present_print(mtm, &run.present, &f);
        }
    }
}

/// 인쇄 화면(UIPrintInteractionController)에 파일을 넘겨 띄운다.
fn present_print(mtm: MainThreadMarker, p: &Present, file: &Path) {
    let ctl = UIPrintInteractionController::sharedPrintController(mtm);
    let info = UIPrintInfo::printInfo(mtm);
    info.setJobName(&NSString::from_str(&p.title));
    info.setOutputType(UIPrintInfoOutputType::General);
    ctl.setPrintInfo(Some(&info));
    // 앞선 인쇄에서 남은 항목을 비우고 이번 파일만 넣는다.
    ctl.setPrintFormatter(None);
    let url = NSURL::fileURLWithPath(&NSString::from_str(&file.display().to_string()));
    // SAFETY: printingItem(s)는 NSURL 등 인쇄할 수 있는 객체만 받는다. None은 비우기.
    unsafe {
        ctl.setPrintingItems(None);
        ctl.setPrintingItem(Some(&url));
    }
    // SAFETY: 완료 블록은 넘기지 않는다(null).
    let shown = unsafe {
        match (is_pad(mtm), p.top.view()) {
            (true, Some(view)) => ctl.presentFromRect_inView_animated_completionHandler(
                anchor_rect(&view, p.anchor),
                &view,
                true,
                std::ptr::null_mut(),
            ),
            _ => ctl.presentAnimated_completionHandler(true, std::ptr::null_mut()),
        }
    };
    log_s0(&format!("print shown={shown} file={}", file.display()));
}

/// 인쇄 화면(UIPrintInteractionController)을 띄운다. 요청을 받아들였으면 true.
/// - `path`가 있으면 그 PDF 파일을 그대로 인쇄한다(printingItem = 파일 주소).
/// - 없으면 print.ts가 #print-root에 그려 둔 쪽들을 `page`(CSS px, 96dpi) 크기의 PDF로 조각조각
///   만들며 `print-progress` 이벤트로 진행을 알리고, 끝나면 `window.__dwPrintDone()`으로 #print-root를
///   거둔 뒤 그 PDF를 인쇄한다. 그만두기는 `cancel_print`.
/// `anchor`는 iPad에서 인쇄 말풍선을 붙일 자리(공유 단추)다. iPhone은 아래에서 올라온다.
pub fn print(
    webview: &tauri::Webview,
    path: Option<&str>,
    title: &str,
    anchor: Option<[f64; 4]>,
    page: Option<[f64; 2]>,
    cancel: Option<[f64; 4]>,
    share: bool,
    hold: bool,
) -> Result<bool, String> {
    let file = match path {
        Some(p) => match checked_path(p) {
            Some(f) => Some(f),
            None => {
                log_s0(&format!("print refused: {p}"));
                return Ok(false);
            }
        },
        None => None,
    };
    let title = title.to_string();
    let wv = webview.clone();
    // 이 요청 뒤에 온 그만두기만 센다(명령을 받은 자리에서 지워 둔다).
    PRINT_CANCEL.store(false, Ordering::SeqCst);
    webview
        .with_webview(move |pv| {
            let fail = |wv: &tauri::Webview| {
                let _ = wv.eval("window.__dwPrintDone && window.__dwPrintDone()");
                emit_progress(wv, 0, 0, true, false, None);
            };
            let Some(mtm) = MainThreadMarker::new() else { return fail(&wv) };
            let Some(top) = top_controller(&pv) else { return fail(&wv) };
            let cancel = cancel.and_then(|r| cancel_button(mtm, &top, r));
            let present = Present { top, title, anchor, share, hold };
            if let Some(f) = file {
                return if share { present_share_file(mtm, &present.top, anchor, &f) } else { present_print(mtm, &present, &f) };
            }
            // 96dpi px → 72dpi pt. 크기를 모르면 A4.
            let [w, h] = page.unwrap_or([793.7, 1122.5]);
            let started = Instant::now();
            let Some((renderer, data, pages)) = start_pdf(&pv, CGSize::new(w * 0.75, h * 0.75)) else {
                if let Some(b) = &cancel {
                    b.removeFromSuperview();
                }
                return fail(&wv);
            };
            emit_progress(&wv, 0, pages, false, true, None);
            // 첫 조각도 런 루프에 한 번 양보한 뒤 그린다(그 사이 "0/M쪽" 카드가 화면에 오른다).
            schedule_step(PdfRun { renderer, data, pages, next: 0, started, wv, present, cancel });
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// 스토어 별점 창(SKStoreReviewController)을 부탁한다. 요청을 받아들였으면 true.
/// 창을 실제로 띄울지는 iOS가 정한다(1년에 3번까지). 시뮬레이터·개발 빌드는 흉내 창을 띄우고,
/// TestFlight에서는 뜨지 않는다. 앱이 StoreKit을 링크하지 않으므로 처음 부를 때 dlopen으로 올린다.
pub fn request_review(webview: &tauri::Webview) -> Result<bool, String> {
    if !load_store_kit() {
        log_s0("review: StoreKit not available");
        return Ok(false);
    }
    webview
        .with_webview(move |pv| {
            if MainThreadMarker::new().is_none() {
                return;
            }
            let Some(top) = top_controller(&pv) else { return };
            let Some(view) = top.view() else { return };
            let Some(class) = objc2::runtime::AnyClass::get(c"SKStoreReviewController") else {
                log_s0("review: SKStoreReviewController missing");
                return;
            };
            // SAFETY: UIView.window → UIWindow.windowScene(UIWindowScene)은 메인 스레드에서 읽는다.
            // requestReviewInScene:(iOS 14+)은 UIWindowScene을 받는 클래스 메서드다.
            unsafe {
                let window: *mut AnyObject = msg_send![&*view, window];
                if window.is_null() {
                    log_s0("review: no window");
                    return;
                }
                let scene: *mut AnyObject = msg_send![window, windowScene];
                if scene.is_null() {
                    log_s0("review: no window scene");
                    return;
                }
                let _: () = msg_send![class, requestReviewInScene: scene];
            }
            log_s0("review requested");
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// 시스템 선호 언어(NSLocale preferredLanguages)가 ko로 시작하는지.
/// `set_app_locale` 값이 없을 때의 예비 규칙이다. 못 읽으면 한국어(기존 동작).
pub fn system_is_ko() -> bool {
    let Some(class) = objc2::runtime::AnyClass::get(c"NSLocale") else { return true };
    // SAFETY: NSLocale.preferredLanguages(클래스 메서드, 문자열 배열 반환). 읽기만 한다.
    let langs: Option<Retained<NSArray<NSString>>> = unsafe { msg_send![class, preferredLanguages] };
    let Some(langs) = langs else { return true };
    langs
        .firstObject()
        .map(|s| s.to_string())
        .unwrap_or_default()
        .to_lowercase()
        .starts_with("ko")
}

/// 시스템 선호 언어 첫 값(예: "ko-KR"). 못 읽으면 "ko"(기존 예비 규칙과 같다).
pub fn system_lang() -> String {
    let Some(class) = objc2::runtime::AnyClass::get(c"NSLocale") else { return "ko".to_string() };
    // SAFETY: NSLocale.preferredLanguages(클래스 메서드, 문자열 배열 반환). 읽기만 한다.
    let langs: Option<Retained<NSArray<NSString>>> = unsafe { msg_send![class, preferredLanguages] };
    let Some(langs) = langs else { return "ko".to_string() };
    let first = langs.firstObject().map(|s| s.to_string()).unwrap_or_default();
    if first.trim().is_empty() { "ko".to_string() } else { first }
}

/// 이 앱이 Apple 칩 Mac에서 돌고 있는지. 못 읽으면 false.
pub fn app_on_mac() -> bool {
    let Some(class) = objc2::runtime::AnyClass::get(c"NSProcessInfo") else { return false };
    // SAFETY: NSProcessInfo.processInfo(공유 객체)와 isiOSAppOnMac(BOOL, iOS 14 이상). 읽기만 한다.
    unsafe {
        let info: Retained<AnyObject> = msg_send![class, processInfo];
        let known: bool = msg_send![&*info, respondsToSelector: objc2::sel!(isiOSAppOnMac)];
        known && msg_send![&*info, isiOSAppOnMac]
    }
}

/// StoreKit 프레임워크를 프로세스에 올린다(이미 올라 있으면 그대로). 시뮬레이터에서도 dyld가
/// 런타임 루트 아래의 같은 경로를 찾는다.
fn load_store_kit() -> bool {
    use std::sync::OnceLock;
    static LOADED: OnceLock<bool> = OnceLock::new();
    *LOADED.get_or_init(|| {
        // SAFETY: 시스템 프레임워크 경로를 상수 C 문자열로 넘긴다. 핸들은 닫지 않는다(프로세스 수명).
        let h = unsafe { libc::dlopen(c"/System/Library/Frameworks/StoreKit.framework/StoreKit".as_ptr(), libc::RTLD_LAZY) };
        !h.is_null()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(safe_name("보고서.hwp"), "보고서.hwp");
        assert_eq!(safe_name("a/b/c?.hwp"), "c_.hwp");
        assert_eq!(safe_name(""), "document.hwp");
        assert!(is_inbox(Path::new("/x/Documents/Inbox/a.hwp")));
        assert!(!is_inbox(Path::new("/x/Documents/a.hwp")));
    }
}
