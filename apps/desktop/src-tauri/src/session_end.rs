//! Windows 종료·로그오프에서도 저장하지 않은 작업을 묻는다.
//!
//! 창 라이브러리는 `WM_QUERYENDSESSION`에 답하지 않아 시스템이 묻지 않고 앱을 끝낸다. 저장하지 않은
//! 탭이 있으면 종료를 막고(시스템이 까닭을 보여 준다) 창 닫기와 같은 확인 창을 띄운다.

use std::sync::atomic::Ordering;
use std::sync::OnceLock;

use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_ENDSESSION, WM_NCDESTROY, WM_QUERYENDSESSION,
};

use crate::{log_dw, shell, AppState};

const SUBCLASS_ID: usize = 0x4457;

static APP: OnceLock<AppHandle> = OnceLock::new();

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => {
            let app = APP
                .get()
                .filter(|app| app.state::<AppState>().unsaved.load(Ordering::Relaxed));
            if let Some(app) = app {
                let reason: Vec<u16> = shell::l(
                    "저장하지 않은 문서가 있습니다",
                    "There are unsaved documents",
                )
                .encode_utf16()
                .chain([0])
                .collect();
                // SAFETY: 이 창의 스레드에서 부르고 문자열은 호출 동안 살아 있다.
                unsafe { ShutdownBlockReasonCreate(hwnd, reason.as_ptr()) };
                log_dw("session end requested with unsaved tabs — asking webview");
                if let Err(e) = app.emit("close-request", ()) {
                    log_dw(&format!("emit close-request failed: {e}"));
                }
                return 0;
            }
        }
        // 종료가 취소됐다. 다음 종료 때 낡은 까닭이 남지 않게 한다.
        WM_ENDSESSION if wparam == 0 => {
            // SAFETY: 이 창의 스레드에서 부른다.
            unsafe { ShutdownBlockReasonDestroy(hwnd) };
        }
        WM_NCDESTROY => {
            // SAFETY: 아래 guard가 건 것을 창이 없어질 때 푼다.
            unsafe { RemoveWindowSubclass(hwnd, Some(on_message), SUBCLASS_ID) };
        }
        _ => {}
    }
    // SAFETY: 받은 메시지를 그대로 넘긴다.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

/// 메인 스레드(setup)에서 한 번 부른다.
pub fn guard(app: &AppHandle) {
    let Some(hwnd) = app
        .get_webview_window("main")
        .and_then(|window| window.hwnd().ok())
    else {
        log_dw("session end guard: no window");
        return;
    };
    if APP.set(app.clone()).is_err() {
        return;
    }
    // SAFETY: 창을 만든 스레드에서 걸고, 콜백은 정적 함수다.
    if unsafe { SetWindowSubclass(hwnd.0 as HWND, Some(on_message), SUBCLASS_ID, 0) } == 0 {
        log_dw("session end guard: subclass failed");
    }
}
