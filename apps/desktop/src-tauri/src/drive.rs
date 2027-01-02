//! 시험용 구동 장치(cargo feature `drive`, 배포 빌드에는 없다). 창을 보이지 않게 화면 밖에 두고, 시험 스크립트가
//! `DW_DRIVE` 폴더에 넣은 일을 차례로 한다:
//!  - `<번호>.js`: 메인 웹뷰에서 비동기 함수 본문으로 돌리고 결과를 `<번호>.out`에 JSON으로 적는다.
//!  - `<번호>.shot`: 웹뷰의 지금 모습을 적힌 경로에 TIFF로 적는다.
//!  - `<번호>.rec`: 적힌 폴더에 웹뷰의 모습을 `<시작부터 밀리초>.jpg`로 이어서 적는다. 빈 글이면 멈춘다.
//!  - `<번호>.open`: 줄마다 적힌 파일을 Finder에서 연 것처럼 연다.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

const DIR: &str = "DW_DRIVE";

/// 시험 앱 여러 개가 함께 돌 때 자료 폴더를 가른다.
pub fn separate(context: &mut tauri::Context) {
    if let Ok(name) = std::env::var("DW_DRIVE_ID") {
        context.config_mut().identifier = format!("io.rchemist.doorwest.drive.{name}");
    }
}

fn dir() -> Option<PathBuf> {
    std::env::var_os(DIR).map(PathBuf::from)
}

#[tauri::command]
pub fn drive_out(id: String, body: String) {
    let Some(dir) = dir() else { return };
    if id.chars().all(|c| c.is_ascii_digit()) {
        let part = dir.join(format!("{id}.part"));
        let _ =
            fs::write(&part, body).and_then(|_| fs::rename(&part, dir.join(format!("{id}.out"))));
    }
}

/// 화면과 포커스를 뺏지 않게 Dock에 없는 앱으로 바꾸고 창을 화면 밖에 둔다.
#[cfg(target_os = "macos")]
fn put_away(app: &AppHandle) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSPoint;

    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if let Ok(ns) = window.ns_window() {
        let ns = ns as *mut AnyObject;
        // setup은 메인 스레드에서 돈다. ns_window()는 살아 있는 NSWindow다.
        unsafe {
            let nil: *const AnyObject = std::ptr::null();
            let _: () = msg_send![ns, setAlphaValue: 0.0f64];
            let _: () = msg_send![ns, setIgnoresMouseEvents: true];
            let _: () = msg_send![ns, setFrameOrigin: NSPoint::new(-20_000.0, -20_000.0)];
            let _: () = msg_send![ns, orderBack: nil];
        }
    }
    // 화면 밖 창은 1배로 그려진다. 찍을 때만 적힌 배율로 그린다(WebKit 시험용 호출).
    let scale = std::env::var("DW_DRIVE_SCALE").ok().and_then(|s| s.parse::<f64>().ok());
    if let Some(scale) = scale {
        let _ = window.with_webview(move |webview| unsafe {
            let view = webview.inner().cast::<AnyObject>();
            let _: () = msg_send![view, _setOverrideDeviceScaleFactor: scale];
        });
    }
}

#[cfg(not(target_os = "macos"))]
fn put_away(_app: &AppHandle) {}

/// 웹뷰의 지금 모습을 메인 스레드에서 건넨다.
#[cfg(target_os = "macos")]
fn snapshot(
    window: &tauri::WebviewWindow,
    then: impl Fn(&objc2_app_kit::NSImage) + Send + 'static,
) {
    let _ = window.with_webview(move |webview| {
        // with_webview 클로저는 메인 스레드에서 돈다. inner()는 살아 있는 WKWebView다.
        let view = unsafe { &*webview.inner().cast::<objc2_web_kit::WKWebView>() };
        let done = block2::RcBlock::new(
            move |image: *mut objc2_app_kit::NSImage, _: *mut objc2_foundation::NSError| {
                // SAFETY: 성공하면 살아 있는 그림이고 실패하면 null이다.
                if let Some(image) = unsafe { image.as_ref() } {
                    then(image);
                }
            },
        );
        unsafe { view.takeSnapshotWithConfiguration_completionHandler(None, &done) };
    });
}

/// 그림 바이트. CGImage는 바뀌지 않는 자료라 다른 스레드로 넘겨도 된다.
#[cfg(target_os = "macos")]
struct Frame(objc2::rc::Retained<objc2_core_graphics::CGImage>);
#[cfg(target_os = "macos")]
unsafe impl Send for Frame {}

#[cfg(target_os = "macos")]
fn jpeg(frame: Frame) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_foundation::NSDictionary;
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &frame.0);
    // SAFETY: 빈 속성 사전은 어느 형식에나 맞다.
    unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &NSDictionary::new())
    }
    .map(|d| d.to_vec())
}

/// 지금 도는 녹화의 번호. 바뀌면 앞의 녹화는 멈춘다.
static REC: AtomicU64 = AtomicU64::new(0);

/// 앞 장이 나와야 다음 장을 찍는다. 2배 1280x860에서 초당 5장(WebKit이 한 장에 0.2초, 겹쳐 찍어도 같음).
#[cfg(target_os = "macos")]
fn record(window: tauri::WebviewWindow, to: PathBuf) {
    let me = REC.fetch_add(1, Ordering::SeqCst) + 1;
    if to.as_os_str().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _ = fs::create_dir_all(&to);
        let start = Instant::now();
        while REC.load(Ordering::SeqCst) == me {
            let at = Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            snapshot(&window, move |image| {
                // SAFETY: 널 사각형과 빈 힌트는 허용된 값이다.
                let cg = unsafe {
                    image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
                };
                if let Some(cg) = cg {
                    let _ = tx.send(Frame(cg));
                }
            });
            if let Ok(frame) = rx.recv_timeout(Duration::from_secs(5)) {
                let file = to.join(format!("{:07}.jpg", (at - start).as_millis()));
                std::thread::spawn(move || jpeg(frame).map(|j| fs::write(file, j)));
            }
            std::thread::sleep(Duration::from_millis(66).saturating_sub(at.elapsed()));
        }
    });
}

fn run(app: &AppHandle, job: &Path) {
    let (Some(id), Ok(body)) = (
        job.file_stem().and_then(|s| s.to_str()),
        fs::read_to_string(job),
    ) else {
        return;
    };
    let _ = fs::remove_file(job);
    if job.extension().is_some_and(|e| e == "open") {
        #[cfg(target_os = "macos")]
        {
            let urls: Vec<tauri::Url> = body
                .lines()
                .filter_map(|l| tauri::Url::from_file_path(l).ok())
                .collect();
            crate::shell::on_opened(app, &urls);
        }
        #[cfg(windows)]
        crate::shell::on_launched_with(app, body.lines().map(Into::into));
        return drive_out(id.into(), "null".into());
    }
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if job.extension().is_some_and(|e| e == "shot") {
        #[cfg(target_os = "macos")]
        {
            let to = PathBuf::from(body.trim());
            snapshot(&window, move |image| {
                if let Some(tiff) = image.TIFFRepresentation() {
                    let _ = fs::write(&to, tiff.to_vec());
                }
            });
        }
        return drive_out(id.into(), "null".into());
    }
    if job.extension().is_some_and(|e| e == "rec") {
        #[cfg(target_os = "macos")]
        record(window, body.trim().into());
        return drive_out(id.into(), "null".into());
    }
    let script = format!(
        "(async()=>{{let r;try{{r={{ok:await (async()=>{{{body}\n}})()}}}}catch(e){{r={{error:String(e&&e.stack||e)}}}}\
         window.__TAURI_INTERNALS__.invoke('drive_out',{{id:'{id}',body:JSON.stringify(r)??'null'}})}})()"
    );
    if let Err(e) = window.eval(script) {
        crate::log_dw(&format!("drive eval failed: {e}"));
    }
}

pub fn start(app: &AppHandle) {
    let Some(dir) = dir() else { return };
    put_away(app);
    let app = app.clone();
    std::thread::spawn(move || loop {
        let mut jobs: Vec<PathBuf> = fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| ["js", "open", "shot", "rec"].iter().any(|k| e == *k)))
            .collect();
        jobs.sort();
        for job in &jobs {
            run(&app, job);
        }
        std::thread::sleep(Duration::from_millis(100));
    });
}
