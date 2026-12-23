//! iOS 캘린더 넣기: EventKitUI의 새 일정 화면(EKEventEditViewController)을 띄운다.
//! 제목·날짜(종일)·메모를 채워 두고 사용자가 [추가]를 눌러야 저장된다. 앱은 일정 내용을 읽지 않는다.
//!
//! 권한: iOS 17부터 새 일정 화면은 앱 밖(시스템) 프로세스에서 돌아 앱이 캘린더 권한을 요청하지 않아도 된다.
//! iOS 16 이하는 권한 질문이 필요해 여기서는 지원하지 않고(Unsupported) 웹 쪽이 .ics 공유로 대신한다.
//! 안전하게 Info.plist에 NSCalendarsWriteOnlyAccessUsageDescription(쓰기 전용 권한 문구)을 둔다.
//!
//! 앱이 EventKit을 링크하지 않으므로 처음 부를 때 dlopen으로 올리고(ios_scan의 VisionKit과 같은 방식),
//! 델리게이트만 `define_class!`로 만든다. 결과는 std 채널로 기다린다(명령 쪽에서 spawn_blocking).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{define_class, msg_send, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSString};
use objc2_ui_kit::{UIDevice, UIViewController};

use super::ios::top_controller;
use super::log_s0;

/// 새 일정 화면에 채울 내용.
pub struct Request {
    pub title: String,
    pub year: isize,
    pub month: isize,
    pub day: isize,
    pub note: String,
}

/// 새 일정 화면 한 번의 결과.
pub enum Outcome {
    /// 사용자가 [추가]를 눌러 저장했다.
    Saved,
    /// 취소·삭제·실패(조용히 돌아간다).
    Quiet,
    /// 이 기기·OS에서는 쓸 수 없다(iOS 16 이하 등).
    Unsupported,
}

/// 새 일정 화면이 떠 있는 동안 true(겹쳐 띄우지 않는다).
static BUSY: AtomicBool = AtomicBool::new(false);

struct CalState {
    tx: Mutex<Option<Sender<Outcome>>>,
}

impl CalState {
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
    #[name = "DWCalendarDelegate"]
    #[ivars = CalState]
    struct CalendarDelegate;

    // EKEventEditViewDelegate. action: 0 취소 · 1 저장 · 2 삭제.
    impl CalendarDelegate {
        #[unsafe(method(eventEditViewController:didCompleteWithAction:))]
        fn did_complete(&self, controller: &UIViewController, action: isize) {
            controller.dismissViewControllerAnimated_completion(true, None);
            HOLD.with(|h| h.borrow_mut().take());
            self.ivars().send(if action == 1 { Outcome::Saved } else { Outcome::Quiet });
        }
    }
);

thread_local! {
    /// 새 일정 화면의 delegate는 약한 참조라 끝날 때까지 여기서 붙들어 둔다(메인 스레드 전용).
    static HOLD: RefCell<Option<Retained<CalendarDelegate>>> = const { RefCell::new(None) };
}

/// EventKit·EventKitUI를 프로세스에 올린다(이미 올라 있으면 그대로).
fn load_frameworks() -> bool {
    use std::sync::OnceLock;
    static LOADED: OnceLock<bool> = OnceLock::new();
    *LOADED.get_or_init(|| {
        // SAFETY: 시스템 프레임워크 경로를 상수 C 문자열로 넘긴다. 핸들은 닫지 않는다(프로세스 수명).
        let a = unsafe { libc::dlopen(c"/System/Library/Frameworks/EventKit.framework/EventKit".as_ptr(), libc::RTLD_LAZY) };
        let b = unsafe { libc::dlopen(c"/System/Library/Frameworks/EventKitUI.framework/EventKitUI".as_ptr(), libc::RTLD_LAZY) };
        !a.is_null() && !b.is_null()
    })
}

/// 델리게이트 클래스가 EKEventEditViewDelegate를 따른다고 런타임에 밝힌다(가능할 때만).
fn adopt_protocol() {
    use objc2::runtime::AnyProtocol;
    let Some(proto) = AnyProtocol::get(c"EKEventEditViewDelegate") else { return };
    // SAFETY: 위 프로토콜을 이 클래스에 한 번 더하는 것뿐이다(중복이면 무시된다).
    unsafe {
        objc2::ffi::class_addProtocol(CalendarDelegate::class() as *const AnyClass as *mut _, proto as *const AnyProtocol as *const _);
    }
}

/// iOS 주 버전(모르면 0).
fn ios_major(mtm: MainThreadMarker) -> u32 {
    UIDevice::currentDevice(mtm).systemVersion().to_string().split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0)
}

/// 날짜(연·월·일)의 현지 자정 NSDate.
fn local_date(y: isize, m: isize, d: isize) -> Option<Retained<AnyObject>> {
    let comps_cls = AnyClass::get(c"NSDateComponents")?;
    let cal_cls = AnyClass::get(c"NSCalendar")?;
    // SAFETY: NSDateComponents·NSCalendar의 표준 메서드. 메인 스레드.
    unsafe {
        let comps: Retained<AnyObject> = msg_send![comps_cls, new];
        let _: () = msg_send![&*comps, setYear: y];
        let _: () = msg_send![&*comps, setMonth: m];
        let _: () = msg_send![&*comps, setDay: d];
        let cal: Retained<AnyObject> = msg_send![cal_cls, currentCalendar];
        msg_send![&*cal, dateFromComponents: &*comps]
    }
}

/// 새 일정 화면을 띄운다. 메인 스레드에서 부른다. 결과는 `tx`로 한 번 간다.
pub fn present(mtm: MainThreadMarker, pv: &tauri::webview::PlatformWebview, req: Request, tx: Sender<Outcome>) {
    if BUSY.swap(true, Ordering::SeqCst) {
        let _ = tx.send(Outcome::Quiet);
        return;
    }
    let fail = |tx: Sender<Outcome>, o: Outcome| {
        BUSY.store(false, Ordering::SeqCst);
        let _ = tx.send(o);
    };
    if ios_major(mtm) < 17 {
        log_s0("calendar: iOS < 17 (needs permission) -> unsupported");
        return fail(tx, Outcome::Unsupported);
    }
    if !load_frameworks() {
        log_s0("calendar: EventKit not available");
        return fail(tx, Outcome::Unsupported);
    }
    let (Some(store_cls), Some(event_cls), Some(vc_cls)) = (
        AnyClass::get(c"EKEventStore"),
        AnyClass::get(c"EKEvent"),
        AnyClass::get(c"EKEventEditViewController"),
    ) else {
        return fail(tx, Outcome::Unsupported);
    };
    let Some(date) = local_date(req.year, req.month, req.day) else { return fail(tx, Outcome::Quiet) };
    let Some(top) = top_controller(pv) else { return fail(tx, Outcome::Quiet) };
    adopt_protocol();
    // SAFETY: EventKit의 표준 초기화·속성 설정. 메인 스레드. 이벤트·저장소는 화면이 붙든다.
    let vc: Option<Retained<UIViewController>> = unsafe {
        let store: Retained<AnyObject> = msg_send![store_cls, new];
        let event: Option<Retained<AnyObject>> = msg_send![event_cls, eventWithEventStore: &*store];
        let Some(event) = event else { return fail(tx, Outcome::Quiet) };
        let title = NSString::from_str(&req.title);
        let note = NSString::from_str(&req.note);
        let _: () = msg_send![&*event, setTitle: &*title];
        let _: () = msg_send![&*event, setNotes: &*note];
        let _: () = msg_send![&*event, setAllDay: Bool::YES];
        let _: () = msg_send![&*event, setStartDate: &*date];
        let _: () = msg_send![&*event, setEndDate: &*date];
        let vc: Option<Retained<UIViewController>> = msg_send![vc_cls, new];
        if let Some(vc) = vc.as_ref() {
            let _: () = msg_send![&**vc, setEventStore: &*store];
            let _: () = msg_send![&**vc, setEvent: &*event];
        }
        vc
    };
    let Some(vc) = vc else { return fail(tx, Outcome::Quiet) };
    let delegate = CalendarDelegate::alloc(mtm).set_ivars(CalState { tx: Mutex::new(Some(tx)) });
    let delegate: Retained<CalendarDelegate> = unsafe { msg_send![super(delegate), init] };
    unsafe {
        let _: () = msg_send![&*vc, setEditViewDelegate: &*delegate];
    }
    HOLD.with(|h| *h.borrow_mut() = Some(delegate));
    top.presentViewController_animated_completion(&vc, true, None);
    log_s0("calendar: presented");
}
