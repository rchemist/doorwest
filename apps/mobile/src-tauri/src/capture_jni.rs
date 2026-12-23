//! Android 자체 촬영(F11c)의 윤곽 탐지 JNI 입구. `CameraBridge.kt`의
//! `private external fun nativeDetect(w: Int, h: Int, gray: ByteArray): FloatArray?`가 부른다.
//! 분석 프레임(긴 변 480 이하 휘도)을 `capture::detect_quad`에 넘기고, 찾으면 네 점 8개 값(0~1,
//! 왼위→오위→오아→왼아), 못 찾거나 입력이 틀리면 null을 돌려준다. 좌표 회전·미리보기 맞춤은 Kotlin이 한다.

use jni::objects::{JByteArray, JObject};
use jni::sys::{jfloatArray, jint};
use jni::JNIEnv;

use crate::capture;

#[no_mangle]
pub extern "system" fn Java_io_rchemist_doorwest_CameraBridge_nativeDetect<'l>(
    mut env: JNIEnv<'l>,
    _this: JObject<'l>,
    w: jint,
    h: jint,
    gray: JByteArray<'l>,
) -> jfloatArray {
    let none = std::ptr::null_mut();
    if w <= 0 || h <= 0 {
        return none;
    }
    let (w, h) = (w as usize, h as usize);
    let Ok(bytes) = env.convert_byte_array(&gray) else { return none };
    if bytes.len() < w * h {
        return none;
    }
    // 탐지 안에서 난 패닉이 JVM으로 번지면 앱이 죽는다 — 이 프레임만 못 찾은 것으로 친다.
    let found = std::panic::catch_unwind(|| capture::detect_quad(w, h, &bytes[..w * h])).ok().flatten();
    let Some(q) = found else { return none };
    let flat: [f32; 8] = [q[0].0, q[0].1, q[1].0, q[1].1, q[2].0, q[2].1, q[3].0, q[3].1];
    let Ok(arr) = env.new_float_array(8) else { return none };
    if env.set_float_array_region(&arr, 0, &flat).is_err() {
        return none;
    }
    arr.into_raw()
}
