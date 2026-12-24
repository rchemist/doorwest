//! macOS 종료(⌘Q·Dock 종료·로그아웃)에서도 저장하지 않은 작업을 묻는다.
//!
//! 종료는 창 닫기 이벤트(`CloseRequested`)를 거치지 않고 `terminate:`로 곧장 끝나며, 창 라이브러리의
//! 앱 delegate에는 `applicationShouldTerminate:`가 없다. 그래서 실행 중에 그 메서드 하나를 더한다.
//! 저장하지 않은 탭이 있으면 종료를 물리고 창 닫기와 같은 확인 창을 띄운다.

use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel};
use tauri::{AppHandle, Emitter, Manager};

use crate::{log_dw, AppState};

static APP: OnceLock<AppHandle> = OnceLock::new();

// NSApplicationTerminateReply
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

unsafe extern "C-unwind" fn should_terminate(
    _this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut c_void,
) -> usize {
    let Some(app) = APP.get() else {
        return TERMINATE_NOW;
    };
    let unsaved = app.state::<AppState>().unsaved.load(Ordering::Relaxed);
    // 창이 이미 닫혔으면 물을 곳이 없다(확인 창에서 고른 뒤).
    let Some(window) = app.get_webview_window("main").filter(|_| unsaved) else {
        return TERMINATE_NOW;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    log_dw("quit requested with unsaved tabs — asking webview");
    if let Err(e) = app.emit("close-request", ()) {
        log_dw(&format!("emit close-request failed: {e}"));
    }
    TERMINATE_CANCEL
}

/// 메인 스레드(setup)에서 한 번 부른다.
pub fn guard(app: &AppHandle) {
    if APP.set(app.clone()).is_err() {
        return;
    }
    // SAFETY: 메인 스레드에서 공용 NSApplication과 그 delegate를 읽고, delegate 클래스에
    // 없는 메서드를 `NSUInteger (id, SEL, id)` 서명으로 더한다.
    unsafe {
        let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![ns_app, delegate];
        let Some(delegate) = delegate.as_ref() else {
            log_dw("quit guard: no app delegate");
            return;
        };
        let cls = delegate.class() as *const AnyClass as *mut AnyClass;
        let imp = std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut c_void) -> usize,
            Imp,
        >(should_terminate);
        let added = objc2::ffi::class_addMethod(
            cls,
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        );
        if !added.as_bool() {
            log_dw("quit guard: applicationShouldTerminate: already defined");
        }
    }
}
