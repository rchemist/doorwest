//! 창이 가려지거나 숨겨져도 편집기가 제 속도로 돌게 한다. 에이전트가 문서를 쓰는 동안 사용자는
//! 다른 앱을 보고 있다 — 이때 WebKit은 웹 콘텐츠 프로세스를 배경 우선순위(ps pri 47 → 4)로 내려,
//! 기기에 부하가 있으면 `insert_blocks` 한 번이 수십 초 걸리고 도구 호출이 시간 초과했다.
//!
//! 두 가지를 함께 켜야 우선순위가 유지된다(macOS 26.5에서 하나씩 확인, 2026-12-16):
//!  - tauri.conf.json `backgroundThrottling: "disabled"` (WKPreferences.inactiveSchedulingPolicy)
//!  - 여기의 `_setPageVisibilityBasedProcessSuppressionEnabled:NO` (WebKit 비공개 API — 배포는 DMG라
//!    쓸 수 있고, 없는 macOS에서는 건너뛴다)
//! NSProcessInfo 활동 선언(App Nap 막기)만으로는 웹 콘텐츠 프로세스가 그대로 내려갔다.

#[cfg(target_os = "macos")]
pub fn keep_running_when_hidden(window: &tauri::WebviewWindow) {
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, sel};

    let applied = window.with_webview(|webview| {
        // with_webview 클로저는 메인 스레드에서 돈다. inner()는 살아 있는 WKWebView다.
        unsafe {
            let view = webview.inner() as *mut AnyObject;
            let configuration: *mut AnyObject = msg_send![view, configuration];
            let preferences: *mut AnyObject = msg_send![configuration, preferences];
            let setter = sel!(_setPageVisibilityBasedProcessSuppressionEnabled:);
            let known: bool = msg_send![preferences, respondsToSelector: setter];
            if known {
                let _: () =
                    msg_send![preferences, _setPageVisibilityBasedProcessSuppressionEnabled: false];
            } else {
                crate::log_dw("webview process suppression setter is missing");
            }
        }
    });
    if let Err(e) = applied {
        crate::log_dw(&format!("webview setup failed: {e}"));
    }
}

/// WebView2는 창이 가려지거나 최소화되면 타이머와 렌더러를 늦춘다. 브라우저 인자로만 끌 수 있어
/// 창이 만들어지기 전(`run` 첫 줄)에 환경 변수로 넘긴다.
#[cfg(windows)]
const BROWSER_ARGS: &str = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
/// `prepare_env` 전의 값. 창이 만들어진 뒤 되돌려, 에이전트·터미널 자식에게 물려주지 않는다.
#[cfg(windows)]
static GIVEN_BROWSER_ARGS: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();

#[cfg(windows)]
pub fn prepare_env() {
    const ARGS: &str = "--disable-background-timer-throttling --disable-renderer-backgrounding \
                        --disable-backgrounding-occluded-windows";
    let given = GIVEN_BROWSER_ARGS.get_or_init(|| std::env::var_os(BROWSER_ARGS));
    let value = match given.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some(given) if !given.is_empty() => format!("{given} {ARGS}"),
        _ => ARGS.to_string(),
    };
    std::env::set_var(BROWSER_ARGS, value);
}

#[cfg(windows)]
fn restore_env() {
    match GIVEN_BROWSER_ARGS.get() {
        Some(Some(given)) => std::env::set_var(BROWSER_ARGS, given),
        _ => std::env::remove_var(BROWSER_ARGS),
    }
}

#[cfg(not(windows))]
pub fn prepare_env() {}

/// Windows에서는 브라우저 단축키(Ctrl+P 인쇄, F5 새로 고침, Ctrl+F 찾기 막대 등)를 끈다. 그 키는
/// 앱 메뉴(titlebar.ts)가 받는다. 복사·붙이기 같은 편집 키는 그대로다.
#[cfg(windows)]
pub fn keep_running_when_hidden(window: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
    use windows::core::Interface;

    // 설정의 창은 `setup`보다 먼저 만들어져 브라우저 인자는 이미 읽혔다.
    restore_env();
    let applied = window.with_webview(|webview| {
        let set = (|| unsafe {
            let settings: ICoreWebView2Settings3 =
                webview.controller().CoreWebView2()?.Settings()?.cast()?;
            settings.SetAreBrowserAcceleratorKeysEnabled(false)
        })();
        if let Err(e) = set {
            crate::log_dw(&format!("webview setup failed: {e}"));
        }
    });
    if let Err(e) = applied {
        crate::log_dw(&format!("webview setup failed: {e}"));
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn keep_running_when_hidden(_window: &tauri::WebviewWindow) {}

/// 도구 막대의 붙이기: 웹뷰에 편집 > 붙이기(⌘V)와 같은 `paste:`를 보낸다. 네이티브 동작이라
/// WebKit이 클립보드 읽기를 막지 않고, 초점이 있는 입력 칸에 평소의 paste 사건이 난다.
#[tauri::command]
pub fn native_paste(window: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    window
        .with_webview(|webview| {
            use objc2::msg_send;
            use objc2::runtime::AnyObject;
            // with_webview 클로저는 메인 스레드에서 돈다. inner()는 살아 있는 WKWebView다.
            unsafe {
                let view = webview.inner() as *mut AnyObject;
                let _: () = msg_send![view, paste: std::ptr::null::<AnyObject>()];
            }
        })
        .map_err(|e| e.to_string())?;
    // WebView2에는 paste:가 없다. DevTools의 편집 명령이 초점 있는 입력 칸(iframe 안 포함)에
    // Ctrl+V와 같은 paste 사건을 낸다.
    #[cfg(windows)]
    window
        .with_webview(|webview| {
            use windows::core::HSTRING;
            let sent = (|| unsafe {
                webview.controller().CoreWebView2()?.CallDevToolsProtocolMethod(
                    &HSTRING::from("Input.dispatchKeyEvent"),
                    &HSTRING::from(r#"{"type":"rawKeyDown","commands":["paste"]}"#),
                    None,
                )
            })();
            if let Err(e) = sent {
                crate::log_dw(&format!("native_paste failed: {e}"));
            }
        })
        .map_err(|e| e.to_string())?;
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = window;
    Ok(())
}
