//! Windows의 LibreOffice 주 스레드를 다룬다: STA로 되돌리기(`enter_sta`)와, 앞서 보낸 입력을 주
//! 스레드가 모두 처리했는지 알기(`inputs_done`).
//!
//! ## STA
//!
//! 주 스레드는 SolarMutex를 기다리는 동안에도 다른 스레드가 보낸 창 메시지를 처리해야 한다(문서를
//! 여는 스레드가 뮤텍스를 쥔 채 창 크기를 바꾸면 그 메시지를 기다린다). 그 기다림은
//! `CoWaitForMultipleHandles`인데 STA에서만 메시지를 처리한다. soffice.exe의 주 스레드는 STA지만,
//! LibreOfficeKit은 주 스레드를 osl_createThread로 새로 띄우고 거기서 만든 스레드는 모두 MTA다
//! (26.8 `sal/osl/w32/thread.cxx`, `desktop/source/lib/init.cxx`의 lo_startmain). 그대로 두면 문서를
//! 여는 중에 두 스레드가 서로를 기다리며 멈춘다(발표 문서에서 거의 늘).
//!
//! ## 입력이 끝났는지
//!
//! 엔진에 보낸 글·키는 주 스레드의 메시지 큐에서 차례를 기다린다. `.uno:ReportWhenIdle`은 큐에 남은
//! 입력을 보지 않는다(26.8 `Scheduler::CallbackTaskScheduling`은 마우스·키보드·그리기만 살핀다). 주
//! 루프는 메시지 하나마다 예약된 일도 하나씩 하므로, 큐가 밀리면 "할 일 없음"이 마지막 글보다 먼저
//! 온다. 그때 저장하면 화면에는 있는 글이 파일에 없다. 그래서 같은 큐에 표식을 넣고 주 스레드가 그것을
//! 꺼낼 때까지 기다린다. 큐는 넣은 순서를 지키므로 앞의 입력은 그때 모두 처리돼 있다.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, FindWindowExW, GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW,
    SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, HWND_MESSAGE, MSG, PM_REMOVE, SMTO_NORMAL,
    WH_CALLWNDPROC, WH_GETMESSAGE, WM_NULL,
};

/// 주 스레드가 메시지를 받을 때까지 기다리는 상한(ms). 초기화가 끝난 뒤라 놀고 있다.
const WAIT_MS: u32 = 20_000;

/// MTA를 내려 보는 상한.
const MAX_ENTRIES: usize = 8;

static ASKED: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

/// 주 스레드에서 불린다.
unsafe extern "system" fn on_main(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if ASKED.swap(false, Ordering::SeqCst) {
        // MTA는 올린 횟수만큼(26.8은 두 번) 내려야 STA로 들어갈 수 있다.
        for _ in 0..MAX_ENTRIES {
            if CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0 {
                DONE.store(true, Ordering::SeqCst);
                break;
            }
            CoUninitialize();
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// LibreOffice의 주 스레드가 가진 보이지 않는 창과 그 스레드.
fn main_window() -> Option<(HWND, u32)> {
    let class: Vec<u16> = "SALCOMWND\0".encode_utf16().collect();
    // SAFETY: 창 목록을 읽기만 한다.
    unsafe {
        for parent in [std::ptr::null_mut(), HWND_MESSAGE] {
            let mut window = std::ptr::null_mut();
            loop {
                window = FindWindowExW(parent, window, class.as_ptr(), std::ptr::null());
                if window.is_null() {
                    break;
                }
                let mut process = 0;
                let thread = GetWindowThreadProcessId(window, &mut process);
                if process == GetCurrentProcessId() {
                    return Some((window, thread));
                }
            }
        }
    }
    None
}

/// 엔진을 올린 직후, 문서를 열기 전에 부른다. 되돌리지 못했으면 false.
pub fn enter_sta() -> bool {
    let Some((window, thread)) = main_window() else {
        return false;
    };
    // SAFETY: 우리 프로세스의 스레드에만 거는 훅이고, 답을 받은 뒤 바로 뗀다.
    unsafe {
        let hook = SetWindowsHookExW(WH_CALLWNDPROC, Some(on_main), std::ptr::null_mut(), thread);
        if hook.is_null() {
            return false;
        }
        ASKED.store(true, Ordering::SeqCst);
        let mut answer = 0;
        SendMessageTimeoutW(window, WM_NULL, 0, 0, SMTO_NORMAL, WAIT_MS, &mut answer);
        UnhookWindowsHookEx(hook);
    }
    DONE.load(Ordering::SeqCst)
}

/// 표식 메시지(`WM_NULL`은 창이 무시한다)를 알아보는 값.
const MARK: LPARAM = 0x4457_4d4b;

/// (보낸 표식, 주 스레드가 꺼낸 표식)의 번호.
static MARKS: Mutex<(usize, usize)> = Mutex::new((0, 0));
static SEEN: Condvar = Condvar::new();
/// 표식을 알아채는 훅을 건 스레드(0이면 아직).
static WATCHED: Mutex<u32> = Mutex::new(0);

/// 주 스레드가 메시지를 꺼낼 때마다 불린다.
unsafe extern "system" fn on_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam == PM_REMOVE as usize {
        let message = &*(lparam as *const MSG);
        if message.message == WM_NULL && message.lParam == MARK {
            MARKS.lock().unwrap_or_else(|e| e.into_inner()).1 = message.wParam;
            SEEN.notify_all();
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// 지금까지 보낸 입력을 주 스레드가 모두 처리할 때까지 기다린다. `limit` 안에 끝나지 않으면 false.
pub fn inputs_done(limit: Duration) -> bool {
    let Some((window, thread)) = main_window() else {
        return false;
    };
    {
        let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if *watched != thread {
            // SAFETY: 우리 프로세스의 스레드에만 거는 훅이다. 도우미가 끝날 때까지 둔다.
            let hook = unsafe {
                SetWindowsHookExW(
                    WH_GETMESSAGE,
                    Some(on_message),
                    std::ptr::null_mut(),
                    thread,
                )
            };
            if hook.is_null() {
                return false;
            }
            *watched = thread;
        }
    }
    let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
    marks.0 += 1;
    let mark = marks.0;
    // SAFETY: 우리 프로세스의 창에 아무 일도 하지 않는 메시지를 넣는다.
    if unsafe { PostMessageW(window, WM_NULL, mark, MARK) } == 0 {
        return false;
    }
    let (_marks, waited) = SEEN
        .wait_timeout_while(marks, limit, |marks| marks.1 < mark)
        .unwrap_or_else(|e| e.into_inner());
    !waited.timed_out()
}
