//! iOS 읽어 주기: AVSpeechSynthesizer로 글 하나씩 읽어 준다. 어느 글을 언제 읽을지·강조는 웹 화면이 정한다.
//! 웹은 `speak`로 한 번에 하나씩 맡기고, 시작·끝·실패는 Tauri 이벤트 "dw-speech"({kind, id})로 받는다.
//! 종류: start · end · fallback(문서 언어 음성이 없어 기기 기본 음성으로 읽음) · error(읽다 취소·중단 포함). 번호(id)는 웹이 정한 요청 번호다. 웹이 `speak_stop`으로 멈춘 뒤 오는 늦은 소식은 번호를 지워 두어 보내지 않는다.
//!
//! 앱이 AVFoundation을 링크하지 않으므로 처음 부를 때 dlopen으로 올린다(ios_calendar의 EventKit과 같은 방식).
//! 오디오 세션은 재생(playback, 무음 스위치 무시) + 말소리(spokenAudio) + 다른 앱 소리 낮춤(duckOthers).
//! 백그라운드 오디오 모드는 쓰지 않는다: 화면을 떠나면 웹이 멈춘다. 멈추면 세션을 놓아 다른 앱 소리를 되돌린다.
//! AVSpeechSynthesizer와 델리게이트는 메인 스레드에서만 만들고 쓴다.

use std::cell::RefCell;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool};
use objc2::{define_class, msg_send, ClassType, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSString};
use serde::Serialize;
use tauri::Emitter;

use super::log_s0;

#[derive(Clone, Serialize)]
struct Payload {
    kind: &'static str,
    id: u32,
}

static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
/// 말하는 중인 말(AVSpeechUtterance 주소) → 웹이 정한 요청 번호.
static IDS: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

pub fn init(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

fn emit(kind: &'static str, id: u32) {
    if let Some(app) = APP.get() {
        let _ = app.emit("dw-speech", Payload { kind, id });
    }
}

/// 말 하나의 소식을 웹에 보낸다. `done`이면 번호를 목록에서 뺀다. 목록에 없으면(웹이 이미 멈춤) 보내지 않는다.
fn tell(kind: &'static str, utterance: &AnyObject, done: bool) {
    let key = utterance as *const AnyObject as usize;
    let id = {
        let Ok(mut ids) = IDS.lock() else { return };
        let Some(pos) = ids.iter().position(|(k, _)| *k == key) else { return };
        if done { ids.remove(pos).1 } else { ids[pos].1 }
    };
    emit(kind, id);
}

define_class!(
    // SAFETY: NSObject는 서브클래스 제약이 없고, 델리게이트는 메인 스레드에서만 만들고 쓴다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DWSpeechDelegate"]
    struct SpeechDelegate;

    // AVSpeechSynthesizerDelegate
    impl SpeechDelegate {
        #[unsafe(method(speechSynthesizer:didStartSpeechUtterance:))]
        fn did_start(&self, _s: &AnyObject, u: &AnyObject) {
            tell("start", u, false);
        }
        #[unsafe(method(speechSynthesizer:didFinishSpeechUtterance:))]
        fn did_finish(&self, _s: &AnyObject, u: &AnyObject) {
            tell("end", u, true);
        }
        #[unsafe(method(speechSynthesizer:didCancelSpeechUtterance:))]
        fn did_cancel(&self, _s: &AnyObject, u: &AnyObject) {
            tell("error", u, true);
        }
    }
);

thread_local! {
    /// 합성기와 그 델리게이트(델리게이트는 약한 참조라 함께 붙들어 둔다). 메인 스레드 전용.
    static SYNTH: RefCell<Option<(Retained<AnyObject>, Retained<SpeechDelegate>)>> = const { RefCell::new(None) };
}

/// AVFoundation을 프로세스에 올린다(이미 올라 있으면 그대로).
fn load_framework() -> bool {
    static LOADED: OnceLock<bool> = OnceLock::new();
    *LOADED.get_or_init(|| {
        // SAFETY: 시스템 프레임워크 경로를 상수 C 문자열로 넘긴다. 핸들은 닫지 않는다(프로세스 수명).
        let a = unsafe { libc::dlopen(c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation".as_ptr(), libc::RTLD_LAZY) };
        !a.is_null()
    })
}

/// 이 기기에서 읽어 줄 수 있는가(AVSpeechSynthesizer가 있는가).
pub fn supported() -> bool {
    load_framework() && AnyClass::get(c"AVSpeechSynthesizer").is_some() && AnyClass::get(c"AVSpeechUtterance").is_some()
}

/// 웹의 속도(0.8·1.0·1.2배)를 AVSpeechUtterance.rate(0~1, 보통 0.5)로.
pub fn map_rate(x: f32) -> f32 {
    (0.5 + (x.clamp(0.5, 2.0) - 1.0) * 0.3).clamp(0.1, 0.9)
}

fn session() -> Option<Retained<AnyObject>> {
    let cls = AnyClass::get(c"AVAudioSession")?;
    // SAFETY: AVAudioSession의 표준 싱글턴.
    unsafe { msg_send![cls, sharedInstance] }
}

fn activate() {
    let Some(s) = session() else { return };
    let cat = NSString::from_str("AVAudioSessionCategoryPlayback");
    let mode = NSString::from_str("AVAudioSessionModeSpokenAudio");
    let mut err: *mut AnyObject = ptr::null_mut();
    // SAFETY: AVAudioSession 표준 메서드. 오류 출력 인자는 쓰고 버린다. duckOthers = 2.
    unsafe {
        let ok: Bool = msg_send![&*s, setCategory: &*cat, mode: &*mode, options: 2usize, error: &mut err as *mut *mut AnyObject];
        if !ok.as_bool() {
            log_s0("speech: setCategory failed");
        }
        let _: Bool = msg_send![&*s, setActive: Bool::YES, error: &mut err as *mut *mut AnyObject];
    }
}

fn deactivate() {
    let Some(s) = session() else { return };
    let mut err: *mut AnyObject = ptr::null_mut();
    // SAFETY: 세션을 놓으며 다른 앱에 알린다(notifyOthersOnDeactivation = 1). 말하는 중이면 실패할 수 있어 무시한다.
    unsafe {
        let _: Bool = msg_send![&*s, setActive: Bool::NO, withOptions: 1usize, error: &mut err as *mut *mut AnyObject];
    }
}

fn synth(mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    if let Some(s) = SYNTH.with(|c| c.borrow().as_ref().map(|(s, _)| s.clone())) {
        return Some(s);
    }
    if !supported() {
        return None;
    }
    let cls = AnyClass::get(c"AVSpeechSynthesizer")?;
    if let Some(proto) = AnyProtocol::get(c"AVSpeechSynthesizerDelegate") {
        // SAFETY: 위 프로토콜을 이 클래스에 더하는 것뿐이다(중복이면 무시된다).
        unsafe {
            objc2::ffi::class_addProtocol(SpeechDelegate::class() as *const AnyClass as *mut _, proto as *const AnyProtocol as *const _);
        }
    }
    // SAFETY: 표준 초기화·델리게이트 지정. 메인 스레드.
    unsafe {
        let s: Retained<AnyObject> = msg_send![cls, new];
        let d = SpeechDelegate::alloc(mtm).set_ivars(());
        let d: Retained<SpeechDelegate> = msg_send![super(d), init];
        let _: () = msg_send![&*s, setDelegate: &*d];
        SYNTH.with(|c| *c.borrow_mut() = Some((s.clone(), d)));
        Some(s)
    }
}

/// 문서 언어로 읽기 시작한다(말하던 것은 끊는다). 못 읽으면 웹에 "error"를 보낸다. 메인 스레드에서 부른다.
/// `lang`은 BCP-47 태그("vi-VN" 등)로, 그 언어 음성이 이 기기에 없으면 voice를 비워 기기 기본 음성으로
/// 읽고 "fallback"을 보낸다. 없으면 한국어 음성으로 읽는다(예전 호출과 같다).
pub fn speak_lang(mtm: MainThreadMarker, text: &str, rate: f32, id: u32, lang: Option<&str>) {
    let Some(s) = synth(mtm) else { return emit("error", id) };
    let Some(utt_cls) = AnyClass::get(c"AVSpeechUtterance") else { return emit("error", id) };
    // SAFETY: AVFoundation의 표준 메서드. 메인 스레드. 말은 합성기가 끝날 때까지 붙든다.
    unsafe {
        let _: Bool = msg_send![&*s, stopSpeakingAtBoundary: 0isize]; // AVSpeechBoundaryImmediate
        if let Ok(mut ids) = IDS.lock() {
            ids.clear(); // 끊긴 말의 늦은 소식은 보내지 않는다
        }
        activate();
        let ns = NSString::from_str(text);
        let utt: Option<Retained<AnyObject>> = msg_send![utt_cls, speechUtteranceWithString: &*ns];
        let Some(utt) = utt else { return emit("error", id) };
        let _: () = msg_send![&*utt, setRate: map_rate(rate)];
        // 문서 언어 음성. 이 기기에 그 언어 음성이 없으면 voice를 비워 기기 기본 음성으로 읽고 fallback을 알린다.
        let mut fallback = false;
        if let Some(voice_cls) = AnyClass::get(c"AVSpeechSynthesisVoice") {
            let lang = NSString::from_str(lang.unwrap_or("ko-KR"));
            let voice: Option<Retained<AnyObject>> = msg_send![voice_cls, voiceWithLanguage: &*lang];
            match voice {
                Some(v) => {
                    let _: () = msg_send![&*utt, setVoice: &*v];
                }
                None => fallback = true,
            }
        }
        if let Ok(mut ids) = IDS.lock() {
            ids.push((&*utt as *const AnyObject as usize, id));
        }
        let _: () = msg_send![&*s, speakUtterance: &*utt];
        if fallback {
            emit("fallback", id);
        }
    }
}

/// 읽기를 멈추고 오디오 세션을 놓는다. 메인 스레드에서 부른다.
pub fn stop(_mtm: MainThreadMarker) {
    let s = SYNTH.with(|c| c.borrow().as_ref().map(|(s, _)| s.clone()));
    if let Ok(mut ids) = IDS.lock() {
        ids.clear();
    }
    if let Some(s) = s {
        // SAFETY: 표준 메서드. 메인 스레드.
        unsafe {
            let _: Bool = msg_send![&*s, stopSpeakingAtBoundary: 0isize];
        }
        deactivate();
    }
}

#[cfg(test)]
mod tests {
    use super::map_rate;

    #[test]
    fn rate_maps_around_default() {
        assert!((map_rate(1.0) - 0.5).abs() < 1e-6);
        assert!(map_rate(0.8) < 0.5 && map_rate(1.2) > 0.5);
    }
}
