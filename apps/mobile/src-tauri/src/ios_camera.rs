//! iOS 자체 촬영: AVFoundation 카메라를 WKWebView 뒤에 깔고 웹이 위를 그린다.
//! 계약의 진짜 이름·값은 웹 `src/scan-camera.ts`가 정하고,
//! 행동 기준은 Android `CameraBridge.kt`다.
//!
//! 명령: `camera_open {book}` → `{ok:true}`|`{ok:false,reason:'denied'|'unavailable'}`,
//! `camera_shoot` → `{path,w,h,quad}`(스틸 Vision 윤곽·없으면 null), `camera_torch {on}`,
//! `camera_close`, `open_app_settings`(UIApplication.openSettingsURLString). 분석한 프레임마다
//! `camera-frame` 이벤트 `{quad:[8]|null, motion, sharp}`를 웹에 알린다(목표 10/s).
//!
//! 미리보기: AVCaptureSession(뒤 광각, 사진 프리셋) + AVCaptureVideoPreviewLayer(AspectFill)를
//! 웹뷰의 부모 맨 아래에 깔고, 열려 있는 동안 WKWebView를 투명하게 만든다(opaque=NO·배경 nil,
//! scrollView 배경도 nil). 닫으면 저장해 둔 값으로 되돌린다. 페이지는 `html.camera-on`으로
//! 이미 투명 배경을 그린다. 앱이 뒤로 가면(willResignActive) 세션을 멈추고 돌아오면
//! 다시 켠다. `camera_close`는 여러 번 불려도 안전하다.
//!
//! 프레임: AVCaptureVideoDataOutput(늦은 프레임 버림, 직렬 큐)에서 초당 최대 10장을 골라
//! 휘도를 긴 변 480으로 줄인다. 윤곽은 Vision `VNDetectDocumentSegmentationRequest`(iOS 15+)를
//! 먼저 쓰고, 없거나 실패하면 Rust 탐지기 `capture::detect_quad`. 날카로움은
//! Android 다리와 같은 정규화 라플라스 분산(2000이면 1.0). 움직임은 CoreMotion 자이로 크기(rad/s).
//! 사진: AVCapturePhotoOutput 최고 품질로 찍어 방향을 픽셀에 구워(EXIF를 보지 않는
//! jpeg-decoder·pdf-lib와 같은 R14 함정) `scan_root()/cap/<n>.jpg`(품질 0.95)에 쓴다.
//! 사진 기준 윤곽은 Vision이 스틸에서 찾아 같이 돌려준다(못 찾으면 null —
//! 웹이 `scan_crop`에서 Rust로 다시 찾는다). 라이브 프레임 윤곽은 Vision↔Rust 오감·
//! 손떨림을 시간 다듬기(QuadSmooth)로 흡수한 뒤 웹에 알린다.
//!
//! 프레임워크는 앱이 정적으로 링크하지 않으므로 처음 부를 때 dlopen으로 올리고
//! C 함수는 dlsym으로 찾는다(ios_speech의 AVFoundation·ios_ocr의 Vision과 같은 방식).
//! ObjC 클래스는 `AnyClass::get` + `msg_send!`로 부른다. 객체가 많지 않아 objc2-av-foundation
//! 따위의 크레이트를 더하지 않았다(디스크·빌드 시간). CoreVideo·CoreMedia·CoreMotion·
//! AVFoundation·Vision 다섯 프레임워크를 쓴다.
//!
//! 좌표: 연결(미리보기·사진·분석)의 방향을 모두 세로(Portrait)로 고정해 분석 프레임과
//! 미리보기가 같은 방향이 되게 하므로, quad의 좌표 옮김은 중앙 자르기(AspectFill) 보정뿐이다.
//! 화면이 가로로 돌아가면 미리보기·분석이 같이 돌아간다(웹 윤곽은 그 위에 일관되게 그린다).

// 줄이기·날카로움·좌표 옮김 같은 순수 로직은 이 파일의 겉면에 두고 호스트 `cargo test --lib`로
// 시험한다(ios_ocr.rs와 같은 모양). 이 로직은 iOS의 imp에서만 쓰이므로 시험판에서만 존재하고,
// iOS에서는 imp가, 그 밖의 판에서는 아래 대체 함수가 쓴다. AVFoundation 호출은 전부 imp 안에 있다.

// FramePayload(웹 camera-frame 이벤트)는 iOS에서만 만들어진다.
#[cfg(target_os = "ios")]
use serde::Serialize;

/// 윤곽 탐지 입력의 긴 변(Android CameraBridge DETECT_SIDE와 같다).
#[cfg(any(target_os = "ios", test))]
const DETECT_SIDE: usize = 480;
/// 날카로움 정규화: 라플라스 반응 분산이 이 값이면 1.0(Android SHARP_FULL과 같다).
#[cfg(any(target_os = "ios", test))]
const SHARP_FULL: f64 = 2000.0;
/// 분석 프레임의 최소 간격(ms) — 초당 최대 10장(Android MIN_INTERVAL_MS와 같다).
#[cfg(any(target_os = "ios", test))]
const MIN_INTERVAL_MS: u64 = 100;
/// 찍은 사진 JPEG 화질(ios_scan JPEG_QUALITY와 같다).
#[cfg(target_os = "ios")]
const JPEG_QUALITY: f64 = 0.95;

/// 프레임 하나를 웹에 알린다(camera-frame 이벤트). quad는 미리보기 기준 0~1 네 점
/// (왼위→오위→오아→왼아)이거나 없다(null), motion은 자이로 크기(rad/s), sharp는 0~1.
#[cfg(target_os = "ios")]
#[derive(Clone, Serialize)]
pub(crate) struct FramePayload {
    pub(crate) quad: Option<[f32; 8]>,
    pub(crate) motion: f64,
    pub(crate) sharp: f64,
}

/// 연속된 행을 주는 샘플 함수. CoreVideo 버퍼(행 간격에 패딩이 있다)와 호스트 시험의
/// 단순 Vec를 한데 묶는다.
#[cfg(any(target_os = "ios", test))]
type Rows<'a> = dyn Fn(usize) -> &'a [u8] + 'a;

/// Y 평면(픽셀 간격 1)을 긴 변 `DETECT_SIDE`까지 nearest-neighbor로 줄인다.
/// `video_range`면 16..235 범위를 0..255로 편다(420v가 420f와 같은 정규화를 쓰게).
/// Android `downscaleGray`와 같은 좌표 식이다. (줄인 폭, 높이, 휘도 버퍼)를 돌려준다.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn downscale_y(
    rows: &Rows,
    sw: usize,
    sh: usize,
    video_range: bool,
) -> (usize, usize, Vec<u8>) {
    let scale = DETECT_SIDE as f64 / sw.max(sh).max(1) as f64;
    let tw = ((sw as f64 * scale) as usize).max(1);
    let th = ((sh as f64 * scale) as usize).max(1);
    let mut out = vec![0u8; tw * th];
    for r in 0..th {
        let sy = r * sh / th;
        let src = rows(sy);
        for c in 0..tw {
            let sx = c * sw / tw;
            let mut y = src.get(sx).copied().unwrap_or(0);
            if video_range {
                y = (((i32::from(y) - 16) * 255 / 219).clamp(0, 255)) as u8;
            }
            out[r * tw + c] = y;
        }
    }
    (tw, th, out)
}

/// BGRA 버퍼(픽셀 4바이트, B·G·R·A 순서)를 휘도로 줄인다. 420f/v가 아닌 판의 예비다.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn downscale_bgra(rows: &Rows, sw: usize, sh: usize) -> (usize, usize, Vec<u8>) {
    let scale = DETECT_SIDE as f64 / sw.max(sh).max(1) as f64;
    let tw = ((sw as f64 * scale) as usize).max(1);
    let th = ((sh as f64 * scale) as usize).max(1);
    let mut out = vec![0u8; tw * th];
    for r in 0..th {
        let sy = r * sh / th;
        let src = rows(sy);
        for c in 0..tw {
            let p = c * sw / tw * 4;
            let b = src.get(p).copied().unwrap_or(0) as u32;
            let g = src.get(p + 1).copied().unwrap_or(0) as u32;
            let r8 = src.get(p + 2).copied().unwrap_or(0) as u32;
            out[r * tw + c] = ((b * 114 + g * 587 + r8 * 299) / 1000) as u8;
        }
    }
    (tw, th, out)
}

/// 날카로움: 줄인 프레임에 3×3 라플라스를 깔고 반응의 분산을 0..1로 줄인다.
/// Android `sharpness`와 같은 식·같은 정규화다.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn sharpness(g: &[u8], w: usize, h: usize) -> f64 {
    if w < 3 || h < 3 || g.len() < w * h {
        return 0.0;
    }
    let (mut sum, mut sumsq, mut n) = (0.0f64, 0.0f64, 0u64);
    for y in 1..h - 1 {
        let row = y * w;
        for x in 1..w - 1 {
            let c = f64::from(g[row + x]);
            let l = 4.0 * c
                - f64::from(g[row + x - 1])
                - f64::from(g[row + x + 1])
                - f64::from(g[row - w + x])
                - f64::from(g[row + w + x]);
            sum += l;
            sumsq += l * l;
            n += 1;
        }
    }
    if n == 0 {
        return 0.0;
    }
    let mean = sum / n as f64;
    let variance = sumsq / n as f64 - mean * mean;
    if variance <= 0.0 {
        0.0
    } else {
        (variance / SHARP_FULL).min(1.0)
    }
}

/// Vision의 좌표(왼쪽 아래 원점 네 점)를 웹 계약(왼쪽 위 원점, TL→TR→BR→BL 8개 0..1)으로 옮긴다:
/// y ← 1 − y만 하면 되고 점 순서는 같다.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn to_top_left_quad(
    tl: (f32, f32),
    tr: (f32, f32),
    br: (f32, f32),
    bl: (f32, f32),
) -> [f32; 8] {
    [tl.0, 1.0 - tl.1, tr.0, 1.0 - tr.1, br.0, 1.0 - br.1, bl.0, 1.0 - bl.1]
}

/// Rust 탐지기의 쿼드([(x,y);4])를 웹 계약의 8개로 편다(순서 TL→TR→BR→BL은 같다).
#[cfg(any(target_os = "ios", test))]
pub(crate) fn quad_to_flat(q: [(f32, f32); 4]) -> [f32; 8] {
    let mut out = [0.0f32; 8];
    for (i, (x, y)) in q.iter().enumerate() {
        out[i * 2] = *x;
        out[i * 2 + 1] = *y;
    }
    out
}

/// 웹 계약의 8개를 Rust 쿼드로 접는다(`quad_to_flat`의 역).
#[cfg(any(target_os = "ios", test))]
pub(crate) fn flat_to_quad(q: [f32; 8]) -> [(f32, f32); 4] {
    [(q[0], q[1]), (q[2], q[3]), (q[4], q[5]), (q[6], q[7])]
}

/// 네 꼭짓점 중 가장 많이 벌어진 이동(0..1 단위).
#[cfg(any(target_os = "ios", test))]
pub(crate) fn max_corner_move(a: [f32; 8], b: [f32; 8]) -> f32 {
    let mut m = 0.0f32;
    let mut i = 0;
    while i < 8 {
        m = m.max((a[i] - b[i]).hypot(a[i + 1] - b[i + 1]));
        i += 2;
    }
    m
}

/// Vision↔Rust 오감·손떨림 jitter를 흡수하는 연속 프레임 윤곽 다듬기.
/// 가까우면(꼭짓점 최대 이동이 `SMOOTH_SNAP_MOVE` 아래) 반씩 섞고, 크게
/// 움직이면(진짜 이동) 새 값을 곧장 쓴다(팬할 때 뒤처지지 않게). 몇 장 연속
/// 못 찾으면 옛 값을 잠깐 유지하다가(`SMOOTH_HOLD_FRAMES`) 놓는다 — 한두 장
/// 깜빡임에 윤곽이 사라지지 않고, 페이지를 치우면 0.4초 안에 사라진다.
#[cfg(any(target_os = "ios", test))]
pub(crate) struct QuadSmooth {
    last: Option<[f32; 8]>,
    missing: u32,
}

/// 이보다 크게 움직이면 다듬지 않고 새 값을 곧장 쓴다(0..1 단위).
#[cfg(any(target_os = "ios", test))]
const SMOOTH_SNAP_MOVE: f32 = 0.06;
/// 윤곽을 못 찾은 프레임을 몇 장까지 옛 값으로 메우는지(10/s 기준 0.3초).
#[cfg(any(target_os = "ios", test))]
const SMOOTH_HOLD_FRAMES: u32 = 3;

#[cfg(any(target_os = "ios", test))]
impl QuadSmooth {
    pub(crate) fn new() -> Self {
        QuadSmooth { last: None, missing: 0 }
    }

    /// 한 프레임의 윤곽(없으면 None)을 받아 웹에 보낼 값을 돌려준다.
    pub(crate) fn next(&mut self, q: Option<[f32; 8]>) -> Option<[f32; 8]> {
        match (q, self.last) {
            (Some(n), Some(p)) => {
                let out =
                    if max_corner_move(p, n) >= SMOOTH_SNAP_MOVE { n } else { lerp_quad(p, n) };
                self.last = Some(out);
                self.missing = 0;
                Some(out)
            }
            (Some(n), None) => {
                self.last = Some(n);
                self.missing = 0;
                Some(n)
            }
            (None, Some(p)) if self.missing < SMOOTH_HOLD_FRAMES => {
                self.missing += 1;
                Some(p)
            }
            (None, _) => {
                self.last = None;
                self.missing = 0;
                None
            }
        }
    }
}

/// 두 쿼드를 꼭짓점마다 반씩 섞는다.
#[cfg(any(target_os = "ios", test))]
fn lerp_quad(a: [f32; 8], b: [f32; 8]) -> [f32; 8] {
    let mut out = a;
    let mut i = 0;
    while i < 8 {
        out[i] = (a[i] + b[i]) / 2.0;
        out[i + 1] = (a[i + 1] + b[i + 1]) / 2.0;
        i += 2;
    }
    out
}

/// 분석 프레임(세로 방향, 0..1 왼위 원점)의 윤곽을 미리보기 좌표 0..1로 옮긴다.
/// 미리보기가 AspectFill 중앙 자르기이므로, 프레임을 뷰를 덮을 배율 s = max(vw/fw, vh/fh)로
/// 키운 뒤 중앙 맞춤 여백을 더하고 뷰 크기로 나눈다. Android `toPreviewCoords`에서
/// 회전 보정을 뺀 것(연결 방향을 세로로 고정했으므로 회전이 없다).
#[cfg(any(target_os = "ios", test))]
pub(crate) fn map_quad_to_preview(
    quad: [f32; 8],
    fw: usize,
    fh: usize,
    vw: f64,
    vh: f64,
) -> [f32; 8] {
    if fw == 0 || fh == 0 || vw <= 0.0 || vh <= 0.0 {
        return quad;
    }
    let s = (vw / fw as f64).max(vh / fh as f64);
    let dx = (vw - fw as f64 * s) / 2.0;
    let dy = (vh - fh as f64 * s) / 2.0;
    let mut q = quad;
    let mut i = 0;
    while i < 8 {
        q[i] = ((f64::from(q[i]) * fw as f64 * s + dx) / vw) as f32;
        q[i + 1] = ((f64::from(q[i + 1]) * fh as f64 * s + dy) / vh) as f32;
        i += 2;
    }
    q
}

/// 부팅 뒤 경과 시간(ms). 프레임 사이 간격을 재는 데만 쓴다.
#[cfg(any(target_os = "ios", test))]
pub(crate) fn mono_ms() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: 시계 읽기 표준 호출.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_y_picks_nearest_and_stretches_video_range() {
        // 960×600 가짜 버퍼(모든 행 같음, 값 = 열%251): 긴 변 480으로 절반에 줄인다.
        let row: Vec<u8> = (0..960).map(|x| (x % 251) as u8).collect();
        let wrapped = |_y: usize| -> &[u8] { row.as_slice() };
        let (tw, th, out) = downscale_y(&wrapped, 960, 600, false);
        assert_eq!((tw, th), (480, 300));
        // sx = c*960/480 = c*2 → 0,2,4 … · sy는 언제나 첫 행.
        assert_eq!(&out[..3], &[0, 2, 4]);

        // video-range: 16 → 0, 235 → 255 사이를 선형으로 편다(420v가 420f와 같은 정규화).
        let mut row2 = vec![0u8; 960];
        row2[0] = 16;
        row2[958] = 235;
        let wrapped2 = |_y: usize| -> &[u8] { row2.as_slice() };
        let (_, _, out2) = downscale_y(&wrapped2, 960, 600, true);
        assert_eq!(out2[0], 0); // 16 → 0
        assert_eq!(out2[479], 255); // sx = 479*2 = 958 → 235 → 255
    }

    #[test]
    fn downscale_y_long_side_is_the_cap() {
        // 긴 변이 480에 맞으면 크기가 그대로다(비율 유지).
        let row = vec![0u8; 480];
        let wrapped = |_y: usize| -> &[u8] { row.as_slice() };
        let (tw, th, _) = downscale_y(&wrapped, 480, 100, false);
        assert_eq!((tw, th), (480, 100));
    }

    #[test]
    fn downscale_bgra_luma_matches_rec709_order() {
        // BGRA 첫 픽셀(B=0, G=100, R=200, A=255): 휘도 = (0*114 + 100*587 + 200*299)/1000 = 118
        let mut row = vec![0u8; 960 * 4];
        row[1] = 100;
        row[2] = 200;
        row[3] = 255;
        let wrapped = |_y: usize| -> &[u8] { row.as_slice() };
        let (tw, th, out) = downscale_bgra(&wrapped, 960, 600);
        assert_eq!((tw, th), (480, 300));
        assert_eq!(out[0], 118);
        assert_eq!(out[1], 0); // sx = 2인 픽셀은 전부 0
    }

    #[test]
    fn sharpness_rises_with_contrast_and_caps_at_one() {
        // 같은 값: 라플라스 0 → 0.
        assert_eq!(sharpness(&[100u8; 64], 8, 8), 0.0);
        // 무늬가 거칠수록 크다(포화 전 구간): 2×2 점의 값이 높을수록 반응 분산이 커진다.
        let mut a = [100u8; 64];
        let mut b = [100u8; 64];
        for i in [9, 10, 17, 18] {
            a[i] = 110;
            b[i] = 140;
        }
        assert!(sharpness(&a, 8, 8) > 0.0);
        assert!(sharpness(&b, 8, 8) > sharpness(&a, 8, 8));
        // 큰 대비(세로 경계)는 1.0으로 정담다. 체커보드는 반응이 다 같아 분산이 0이라 못 쓴다.
        let stripe = [255u8, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0];
        assert_eq!(sharpness(&stripe, 4, 4), 1.0);
    }

    #[test]
    fn vision_bottom_left_origin_becomes_top_left() {
        // Vision 왼아래 원점: tl(0.1, 0.9) tr(0.9, 0.9) br(0.9, 0.1) bl(0.1, 0.1)
        // → 왼위 원점 8개: TL(0.1,0.1) TR(0.9,0.1) BR(0.9,0.9) BL(0.1,0.9)
        // 1.0 − y는 부동소수 오차가 있으므로 가깝게 비교한다.
        let q = to_top_left_quad((0.1, 0.9), (0.9, 0.9), (0.9, 0.1), (0.1, 0.1));
        let want = [0.1f32, 0.1, 0.9, 0.1, 0.9, 0.9, 0.1, 0.9];
        for (i, (got, want)) in q.iter().zip(want.iter()).enumerate() {
            assert!((got - want).abs() < 1e-5, "[{i}] {got} != {want}");
        }
    }

    #[test]
    fn quad_flatten_keeps_order() {
        let q = quad_to_flat([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
        assert_eq!(q, [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn flat_and_quad_round_trip() {
        let q = [(0.1f32, 0.2), (0.9, 0.2), (0.9, 0.8), (0.1, 0.8)];
        assert_eq!(flat_to_quad(quad_to_flat(q)), q);
    }

    #[test]
    fn smooth_blends_small_jitter_and_snaps_on_real_move() {
        // 가운데 안정 윤곽(화면 단위 0..1).
        let base = [0.1f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        let mut s = QuadSmooth::new();
        assert_eq!(s.next(None), None); // 처음부터 없으면 없다
        assert_eq!(s.next(Some(base)), Some(base)); // 첫 값은 그대로
        // 0.02 흔들림(Vision↔Rust 오감 수준)은 반씩 섞는다 — 튀지 않는다.
        let jitter = [0.12f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        let first = s.next(Some(jitter)).unwrap();
        assert!((first[0] - 0.11).abs() < 1e-6, "반씩: {first:?}");
        let second = s.next(Some(jitter)).unwrap();
        assert!(second[0] > first[0] && second[0] < jitter[0], "수렴: {second:?}");
        // 크게 움직이면(팬) 곧장 새 값 — 뒤처지지 않는다.
        let moved = [0.3f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        assert_eq!(s.next(Some(moved)), Some(moved));
    }

    #[test]
    fn smooth_holds_a_few_misses_then_drops() {
        let base = [0.1f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        let mut s = QuadSmooth::new();
        s.next(Some(base));
        for _ in 0..SMOOTH_HOLD_FRAMES {
            assert_eq!(s.next(None), Some(base)); // 세 장까지는 옛 값 유지
        }
        assert_eq!(s.next(None), None); // 그다음은 놓는다
        // 놓은 뒤 새 값은 섞지 않고 그대로(묵은 값과 섞이면 튄다).
        let fresh = [0.2f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        assert_eq!(s.next(Some(fresh)), Some(fresh));
    }

    #[test]
    fn preview_mapping_covers_center_crop() {
        // 세로 프레임 3×4를 가로 뷰 6×4에 AspectFill: s = max(6/3, 4/4) = 2,
        // 여백 dx = (6-3·2)/2 = 0, dy = (4-4·2)/2 = -2. TR(1,0)은 프레임 픽셀 (3,0)이
        // 뷰 픽셀 (6·1, 0·2−2) = (6,−2)가 되므로 (1.0, −0.5)다.
        let q = map_quad_to_preview([0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0], 3, 4, 6.0, 4.0);
        assert_eq!(q, [0.0, -0.5, 1.0, -0.5, 1.0, 1.5, 0.0, 1.5]);
        // 프레임과 뷰가 같은 모양이면 무보정.
        let q = map_quad_to_preview([0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8], 100, 100, 100.0, 100.0);
        assert_eq!(q, [0.1, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8]);
        // 크기를 모르면 그대로 둔다(웹이 자른다).
        let q0 = [0.1f32, 0.2, 0.9, 0.2, 0.9, 0.8, 0.1, 0.8];
        assert_eq!(map_quad_to_preview(q0, 0, 100, 100.0, 100.0), q0);
        assert_eq!(map_quad_to_preview(q0, 100, 100, 0.0, 100.0), q0);
    }

    #[test]
    fn mono_ms_increases() {
        let a = mono_ms();
        let b = mono_ms();
        assert!(b >= a);
    }
}

// ── AVFoundation 층(iOS에서만 컴파일된다) ──────────────────────────────

/// camera_open의 결과(lib.rs가 CamOpenResult로 옮겨 웹에 답한다).
/// Ok·Denied는 iOS에서만 만들어진다(그 밖의 판은 항상 Unavailable).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) enum OpenOutcome {
    /// 권한을 얻어 세션을 시작했다(또는 이미 열려 있다).
    Ok,
    /// 권한 거절·제한 — 설정 화면으로.
    Denied,
    /// 카메라가 없거나(시뮬레이터) 시작 실패 — OS 스캐너 대체로.
    Unavailable,
}

/// 찍은 사진 한 장(iOS에서만 만들어진다). quad는 스틸 기준 0..1 네 점
/// (Vision이 찾은 것, 못 찾으면 None — 웹이 `scan_crop`에서 Rust로 다시 찾는다).
#[cfg(target_os = "ios")]
pub(crate) struct Shot {
    pub(crate) path: String,
    pub(crate) w: u32,
    pub(crate) h: u32,
    pub(crate) quad: Option<[f32; 8]>,
}

#[cfg(target_os = "ios")]
pub(crate) use imp::{close, open, open_settings, shoot, torch, vision_quad_jpeg};

/// 사진 JPEG에서 Vision 문서 윤곽을 찾는다(iOS). 카메라가 없는 판은 항상 None —
/// 호출부가 Rust 탐지기로 내려간다.
#[cfg(not(target_os = "ios"))]
pub(crate) fn vision_quad_jpeg(_bytes: &[u8]) -> Option<crate::capture::Quad> {
    None
}

// ── 카메라가 없는 판(Android는 CameraBridge.kt 다리를 웹이 곧장 쓴다) ──
// 열지 못한다고 답하는 것만이 이 판의 역할이다. camera_shoot은 lib.rs가 곧장
// 오류로 답하고(Shot이 iOS에만 있으므로), torch·close·설정 화면은 조용히 무시한다.
#[cfg(not(target_os = "ios"))]
pub(crate) async fn open(_webview: &tauri::Webview) -> OpenOutcome {
    OpenOutcome::Unavailable
}

#[cfg(not(target_os = "ios"))]
pub(crate) fn torch(_on: bool) {}

#[cfg(not(target_os = "ios"))]
pub(crate) fn close() {}

#[cfg(not(target_os = "ios"))]
pub(crate) fn open_settings() {}

/// AVFoundation 호출 전부(iOS에서만 컴파일된다). 크레이트를 더하지 않고
/// `AnyClass::get` + `msg_send!`·`dlsym`으로 부른다(ios_speech의 AVFoundation·
/// ios_ocr의 Vision과 같은 방식). 객체가 적어 typed 크레이트를 감수할 이유가 없다.
#[cfg(target_os = "ios")]
mod imp {
    use std::cell::RefCell;
    use std::ffi::{c_char, c_void, CStr};
    use std::fs;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
    use std::sync::mpsc::Sender;
    use std::sync::{Mutex, OnceLock};

    use block2::{Block, RcBlock};
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSArray, NSData, NSObject, NSString, NSURL};
    #[allow(deprecated)]
    use objc2_ui_kit::{
        UIColor, UIGraphicsBeginImageContextWithOptions, UIGraphicsEndImageContext,
        UIGraphicsGetImageFromCurrentImageContext, UIImage, UIView,
    };
    use tauri::{AppHandle, Emitter, Manager, Webview};

    use super::{
        QuadSmooth, downscale_bgra, downscale_y, flat_to_quad, map_quad_to_preview, mono_ms,
        quad_to_flat, sharpness, to_top_left_quad, FramePayload, JPEG_QUALITY, MIN_INTERVAL_MS,
        OpenOutcome, Shot,
    };
    use crate::{log_s0, scan_root, user_err};

    /// AVFoundation이 던지는 NSException을 여기서 받는다. Rust 프레임을 거쳐 올라가면
    /// 외래 예외라 프로세스가 abort한다(0.2.5 iOS 26 스캔 단추 크래시). 받으면 이유를 남기고 None.
    fn guarded<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
        // 예외 뒤 상태는 호출부가 실패로 다룬다(open은 close로 걷는다).
        match objc2::exception::catch(std::panic::AssertUnwindSafe(f)) {
            Ok(r) => Some(r),
            Err(e) => {
                let why = e.map(|e| format!("{e:?}")).unwrap_or_else(|| "nil".into());
                log_s0(&format!("cam: {what} raised {why}"));
                None
            }
        }
    }

    /// 세션을 원하는 뜻. didBecomeActive가 이 값일 때만 다시 켠다.
    static WANT: AtomicBool = AtomicBool::new(false);
    /// startRunning 된 상태(배경 갔다 오기 때 다시 켜지 않게 가린다).
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    /// 찍은 사진 번호(1부터 — Android CameraBridge와 같다).
    static SHOT_NO: AtomicU32 = AtomicU32::new(1);
    /// 마지막 분석 프레임 때(monotonic ms) — 초당 최대 10장의 스로틀.
    static LAST_MS: AtomicU64 = AtomicU64::new(0);
    /// 분석 프레임 일련번호 — 30장마다 한 줄 로그용(프리뷰를 막지 않게 드물게만).
    static FRAME_NO: AtomicU64 = AtomicU64::new(0);
    /// 마지막 자이로 크기(rad/s)의 f64 비트. 블록이 !Send라 값만 원자로 옮긴다.
    static MOTION: AtomicU64 = AtomicU64::new(0);
    /// Vision 문서 탐지를 쓸 수 있는지. 클래스가 없는 판에서 1회 판정으로 끈다.
    static VISION_OK: AtomicBool = AtomicBool::new(true);
    /// 재사용 L008(한 성분 8비트) 픽셀버퍼 (w, h, 포인터). 크기가 바뀔 때만 새로 만들고
    /// 옛 것은 놓아주지 않는다 — 세션마다 한두 개(수 MB)의 상한 있는 누수.
    /// 매 프레임 버퍼를 만들었다 지웠다 하는 것보다 값싸고, Vision에 같은 버퍼를 다시 쓴다.
    static VISION_BUF: Mutex<Option<(usize, usize, usize)>> = Mutex::new(None);

    static AVFOUNDATION: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    static CORE_VIDEO: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    static CORE_MEDIA: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    static CORE_MOTION: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    static VISION: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

    /// 프레임워크를 프로세스에 올리고 핸들을 돌려준다(이미 올라 있으면 그대로). 못 올리면 null.
    fn framework(slot: &'static AtomicPtr<c_void>, path: &CStr) -> *mut c_void {
        let mut handle = slot.load(Ordering::Relaxed);
        if handle.is_null() {
            // SAFETY: 경로는 상수 C 문자열이고 dlopen은 스레드 안전이다. 핸들은 닫지 않는다(프로세스 수명).
            handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY) };
            // 두 스레드가 같이 올렸으면 먼저 저장된 핸들을 쓴다(둘 다 유효하다).
            let _ =
                slot.compare_exchange(ptr::null_mut(), handle, Ordering::Release, Ordering::Relaxed);
            handle = slot.load(Ordering::Relaxed);
        }
        handle
    }

    /// dlsym으로 찾은 C 함수를 지정한 함수 포인터형으로 옮긴다. 없으면 None.
    fn sym<T: Copy + Sized>(handle: *mut c_void, name: &CStr) -> Option<T> {
        let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
        if p.is_null() {
            return None;
        }
        // SAFETY: dlsym이 돌려준 것은 C 함수의 진입 주소 자체다. 역참조(read)하면
        // 코드 앞 8바이트를 읽어 엉뚱한 곳으로 점프한다(분석 첫 프레임 DA_ALIGN
        // 크래시). 비트를 그대로 함수 포인터형으로 옮긴다(호출부의 원형은 전부
        // 8바이트 함수 포인터다).
        debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*mut c_void>());
        Some(unsafe { *(&p as *const *mut c_void as *const T) })
    }

    /// CoreVideo·CoreMedia의 C 함수 표(처음 분석 프레임에서 한 번 찾는다).
    struct CvFns {
        /// CMSampleBufferGetImageBuffer
        sb_image_buffer: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        pb_width: unsafe extern "C" fn(*mut c_void) -> usize,
        pb_height: unsafe extern "C" fn(*mut c_void) -> usize,
        /// CVPixelBufferGetPixelFormatType — 네 글자 코드('420v' 등)
        pb_format: unsafe extern "C" fn(*mut c_void) -> u32,
        pb_lock: unsafe extern "C" fn(*mut c_void, u32),
        pb_unlock: unsafe extern "C" fn(*mut c_void, u32),
        pb_plane_base: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        pb_plane_stride: unsafe extern "C" fn(*mut c_void, usize) -> usize,
        pb_base: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
        pb_stride: unsafe extern "C" fn(*mut c_void) -> usize,
        pb_create: unsafe extern "C" fn(
            *mut c_void, // allocator (NULL)
            usize,
            usize,
            u32,         // 네 글자 픽셀 포맷
            *mut c_void, // 속성 사전 (NULL)
            *mut *mut c_void,
        ) -> i32,
    }

    static CV: OnceLock<Option<CvFns>> = OnceLock::new();

    /// CoreVideo·CoreMedia 함수 표. 하나라도 못 찾으면 None(프레임 분석만 생략한다).
    fn cv() -> Option<&'static CvFns> {
        CV.get_or_init(|| {
            let video = framework(&CORE_VIDEO, c"/System/Library/Frameworks/CoreVideo.framework/CoreVideo");
            let media = framework(&CORE_MEDIA, c"/System/Library/Frameworks/CoreMedia.framework/CoreMedia");
            if video.is_null() || media.is_null() {
                return None;
            }
            Some(CvFns {
                sb_image_buffer: sym(media, c"CMSampleBufferGetImageBuffer")?,
                pb_width: sym(video, c"CVPixelBufferGetWidth")?,
                pb_height: sym(video, c"CVPixelBufferGetHeight")?,
                pb_format: sym(video, c"CVPixelBufferGetPixelFormatType")?,
                pb_lock: sym(video, c"CVPixelBufferLockBaseAddress")?,
                pb_unlock: sym(video, c"CVPixelBufferUnlockBaseAddress")?,
                pb_plane_base: sym(video, c"CVPixelBufferGetBaseAddressOfPlane")?,
                pb_plane_stride: sym(video, c"CVPixelBufferGetBytesPerRowOfPlane")?,
                pb_base: sym(video, c"CVPixelBufferGetBaseAddress")?,
                pb_stride: sym(video, c"CVPixelBufferGetBytesPerRow")?,
                pb_create: sym(video, c"CVPixelBufferCreate")?,
            })
        })
        .as_ref()
    }

    // libdispatch는 libSystem의 일부라 언제나 링크되어 있다(별도 선언만으로 쓴다).
    extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *mut c_void) -> *mut c_void;
        fn dispatch_async(queue: *mut c_void, block: *mut Block<dyn Fn()>);
    }

    /// 직렬 큐를 한 번 만들어 두고 재사용한다(프로세스당 하나, 닫지 않는다).
    fn serial_queue(slot: &'static OnceLock<usize>, label: &'static CStr) -> *mut c_void {
        *slot.get_or_init(|| {
            // SAFETY: 상수 라벨, 속성 없음. 큐는 프로세스 수명 동안 재사용한다.
            let q: *mut c_void = unsafe { dispatch_queue_create(label.as_ptr(), ptr::null_mut()) };
            q as usize
        }) as *mut c_void
    }

    static ANALYSIS_Q: OnceLock<usize> = OnceLock::new();

    /// CMGyroData.rotationRate의 C 구조체(CoreMotion 헤더와 같다).
    #[repr(C)]
    struct CMRotationRate {
        x: f64,
        y: f64,
        z: f64,
    }

    // SAFETY: {x,y,z: double} 구조체 — ObjC 메서드가 값으로 돌려주는 크기·정렬과 같다.
    // msg_send!가 구조체 반환 ABI를 처리하려면 부호화가 필요하다(이름은 쓰지 않는다).
    unsafe impl Encode for CMRotationRate {
        const ENCODING: Encoding =
            Encoding::Struct("?", &[Encoding::Double, Encoding::Double, Encoding::Double]);
    }
    unsafe impl RefEncode for CMRotationRate {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
    }

    /// Objective-C 오류 객체를 사람이 읽는 글로. nil이면 "no error".
    unsafe fn describe(err: *mut AnyObject) -> String {
        if err.is_null() {
            return "no error".into();
        }
        let desc: Option<Retained<NSString>> = msg_send![err, localizedDescription];
        desc.map(|d| d.to_string()).unwrap_or_else(|| "unknown error".into())
    }

    /// alloc+init으로 새 객체. 실패(nil)면 None.
    unsafe fn new_object(cls: &AnyClass) -> Option<Retained<AnyObject>> {
        let raw: *mut AnyObject = msg_send![cls, alloc];
        if raw.is_null() {
            return None;
        }
        Retained::from_raw(msg_send![raw, init])
    }

    /// 열려 있는 세션의 살아 있는 값. `close`가 전부 꺼내 메인 스레드에서 놓아준다:
    /// 분석 델리게이트는 AVFoundation이 약하게 참조하므로 닫은 뒤 백그라운드 큐에서
    /// 늦게까지 살아 있을 수 있고, UIView를 백그라운드에서 놓아주면 안 되기 때문이다.
    #[derive(Default)]
    struct Live {
        session: Option<Retained<AnyObject>>,
        /// 손전등을 켜는 AVCaptureDevice.
        device: Option<Retained<AnyObject>>,
        photo_out: Option<Retained<AnyObject>>,
        motion: Option<Retained<AnyObject>>,
        /// 자이로 핸들러가 도는 NSOperationQueue(관리자가 간직하지만 함께 살려 둔다).
        motion_q: Option<Retained<AnyObject>>,
        /// 웹뷰 뒤에 깐 미리보기 컨테이너.
        container: Option<Retained<UIView>>,
        /// 투명하게 만든 웹뷰(되돌리기용 참조).
        web: Option<Retained<UIView>>,
        /// 되돌릴 웹뷰 모양(open 전 값).
        prev_opaque: bool,
        prev_web_bg: Option<Retained<UIColor>>,
        prev_scroll_bg: Option<Retained<UIColor>>,
    }

    /// 델리게이트가 붙들고 있는 세션 상태.
    struct Cam {
        /// camera-frame 이벤트를 웹에 보낸다(어느 스레드에서나).
        app: AppHandle,
        live: Mutex<Live>,
        /// 미리보기 뷰 크기(포인트)의 f64 비트. open에서 한 번 적고 분석 스레드가 읽는다.
        view_w: AtomicU64,
        view_h: AtomicU64,
        /// 연속 프레임 윤곽 다듬기(Vision↔Rust 오감·손떨림 jitter 흡수).
        smooth: Mutex<QuadSmooth>,
        /// 대기 중인 camera_shoot의 회신.
        tx_shot: Mutex<Option<Sender<Result<Shot, String>>>>,
    }

    define_class!(
        // SAFETY: NSObject는 서브클래스 제약이 없다. 메서드는 분석 큐(백그라운드)·UIApplication
        // 알림(메인)·우리 명령(메인)에서 섞여 부르므로 MainThreadOnly로 묶지 않는다.
        // ivars의 UIKit 값은 Mutex 봉투 안에 있고 메인 스레드만 꺼낸다.
        #[unsafe(super(NSObject))]
        #[name = "DWCamDelegate"]
        #[ivars = Cam]
        struct CamDelegate;

        impl CamDelegate {
            // AVCaptureVideoDataOutputSampleBufferDelegate — 분석 직렬 큐에서 온다.
            #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
            fn did_output(
                &self,
                _output: *mut AnyObject,
                sample_buffer: *mut AnyObject,
                _connection: *mut AnyObject,
            ) {
                // 백그라운드 큐: NSException이 Rust 프레임을 넘으면 abort하므로 guarded로 받는다.
                let _ = guarded("analyze", || self.analyze(sample_buffer));
            }

            // AVCapturePhotoCaptureDelegate — 사진이 찍힐 때(임의 큐).
            #[unsafe(method(captureOutput:didFinishProcessingPhoto:error:))]
            fn did_photo(
                &self,
                _output: *mut AnyObject,
                photo: *mut AnyObject,
                error: *mut AnyObject,
            ) {
                // 임의 큐: 위와 같은 이유로 프레임을 버리는 대신 여기서 받는다.
                let _ = guarded("photo", || self.finish_photo(photo, error));
            }

            // UIApplication 알림(메인 스레드) — 앱이 뒤로 가면 세션을 멈추고 돌아오면 켠다.
            #[unsafe(method(applicationWillResignActive:))]
            fn will_resign(&self, _note: *mut AnyObject) {
                let _ = guarded("resign", || {
                    let guard = self.ivars().live.lock().ok();
                    if let Some(live) = guard {
                        if let Some(session) = live.session.as_ref() {
                            // SAFETY: AVCaptureSession.stopRunning — 어느 스레드에서나(여기는 메인).
                            let _: () = unsafe { msg_send![session, stopRunning] };
                        }
                    }
                    ACTIVE.store(false, Ordering::SeqCst);
                });
            }

            #[unsafe(method(applicationDidBecomeActive:))]
            fn did_become(&self, _note: *mut AnyObject) {
                let _ = guarded("become", || {
                    if !WANT.load(Ordering::SeqCst) || ACTIVE.swap(true, Ordering::SeqCst) {
                        return;
                    }
                    let guard = self.ivars().live.lock().ok();
                    if let Some(live) = guard {
                        if let Some(session) = live.session.as_ref() {
                            // SAFETY: AVCaptureSession.startRunning — 메인을 막지 않게 알림 길에서 짧게 돌린다.
                            let _: () = unsafe { msg_send![session, startRunning] };
                        }
                    }
                });
            }
        }
    );

    impl CamDelegate {
        /// 줄인 프레임에서 윤곽을 찾아 웹에 알린다(초당 최대 10장). 실패해도 조용하다 —
        /// 다음 프레임이 온다.
        fn analyze(&self, sample_buffer: *mut AnyObject) {
            if sample_buffer.is_null() {
                return;
            }
            // 스로틀: 한 장만 시각 슬롯을 차지한다(밀린 프레임은 버린다).
            let now = mono_ms();
            let last = LAST_MS.load(Ordering::Relaxed);
            if now < last.saturating_add(u64::from(MIN_INTERVAL_MS))
                || LAST_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err()
            {
                return;
            }
            let Some(fns) = cv() else { return };
            let (vw, vh) = (
                f64::from_bits(self.ivars().view_w.load(Ordering::Relaxed)),
                f64::from_bits(self.ivars().view_h.load(Ordering::Relaxed)),
            );
            // 풀은 이 한 번의 분석 동안만 필요하다(풀 함수 자체는 안전하다).
            let _ = autoreleasepool(|_| {
                // SAFETY: 색션 버퍼가 빌려 주는 픽셀버퍼와 CoreVideo C 함수들. 잠근 버퍼의
                // 평면만 읽고 풀며 나온다. 420v(0x34323076, 휘도 16..235)·420f(0x34323066,
                // 전체 레인지)·BGRA(0x42475241)만 받는다.
                let pb = unsafe { (fns.sb_image_buffer)(sample_buffer as *mut c_void) };
                if pb.is_null() {
                    return;
                }
                let (w, h) = unsafe { ((fns.pb_width)(pb), (fns.pb_height)(pb)) };
                if w == 0 || h == 0 {
                    return;
                }
                let fmt = unsafe { (fns.pb_format)(pb) };
                let video_range = fmt == 0x3432_3076;
                let y_plane = video_range || fmt == 0x3432_3066;
                if !y_plane && fmt != 0x4247_5241 {
                    return; // 모르는 포맷은 건너뛴다
                }
                const LOCK_READ_ONLY: u32 = 1;
                unsafe { (fns.pb_lock)(pb, LOCK_READ_ONLY) };
                let rows = |y: usize| -> &[u8] {
                    if y >= h {
                        return &[];
                    }
                    // SAFETY: 잠근 픽셀버퍼의 행. 행마다 stride에 패딩이 있다.
                    unsafe {
                        let base = if y_plane { (fns.pb_plane_base)(pb, 0) } else { (fns.pb_base)(pb) };
                        let stride =
                            if y_plane { (fns.pb_plane_stride)(pb, 0) } else { (fns.pb_stride)(pb) };
                        if base.is_null() {
                            return &[];
                        }
                        let bytes = if y_plane { w } else { w * 4 };
                        std::slice::from_raw_parts(base.add(y * stride) as *const u8, bytes)
                    }
                };
                let (tw, th, gray) = if y_plane {
                    downscale_y(&rows, w, h, video_range)
                } else {
                    downscale_bgra(&rows, w, h)
                };
                unsafe { (fns.pb_unlock)(pb, LOCK_READ_ONLY) };
                let sharp = sharpness(&gray, tw, th);
                let motion = f64::from_bits(MOTION.load(Ordering::Relaxed));
                // SAFETY: Vision·Rust 탐지기 호출. 읽기 전용 입력이다.
                let (found, det) = unsafe { self.find_quad(tw, th, &gray) };
                let mapped = found.map(|q| map_quad_to_preview(q, tw, th, vw, vh));
                // 프레임 jitter 흡수(Vision↔Rust 오감·손떨림): 가까우면 섞고,
                // 몇 장 공백이면 옛 값을 메운다(웹 자동 촬영 판정도 다듬은 값으로 돈다).
                let quad = self.ivars().smooth.lock().ok().map(|mut s| s.next(mapped)).unwrap_or(mapped);
                // 탐지기 출처: V(Vision)·R(Rust)·H(공백 메움)·-(없음).
                let src = if found.is_some() { det } else if quad.is_some() { "H" } else { "-" };
                // 30장마다 한 줄만 남긴다(10/s라 매번 남기면 소음이다).
                // src=V(Vision)·R(Rust 예비)·H(공백 메움)·-(없음) — 오감 비율 진단용.
                let n = FRAME_NO.fetch_add(1, Ordering::Relaxed);
                if n % 30 == 0 {
                    log_s0(&format!(
                        "cam: frame n={n} quad={} src={src} sharp={sharp:.2} motion={motion:.2}",
                        quad.is_some()
                    ));
                }
                let _ = self.ivars().app.emit("camera-frame", FramePayload { quad, motion, sharp });
            });
        }

        /// 찍힌 사진을 JPEG로 구워 cap/에 쓰고 대기 중인 shoot에 회신한다.
        fn finish_photo(&self, photo: *mut AnyObject, error: *mut AnyObject) {
            // 기다리는 shoot이 없으면(닫은 뒤 늦게 온 사진) 조용히 버린다.
            let Some(tx) = self.ivars().tx_shot.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            if !error.is_null() {
                // SAFETY: 오류 설명 읽기.
                log_s0(&format!("cam: photo failed ({})", unsafe { describe(error) }));
                let _ = tx.send(Err(user_err("사진을 찍지 못했어요", "Could not take the photo.")));
                return;
            }
            // SAFETY: 사진 데이터를 디코드·다시 그려 JPEG로 굽는다.
            let shot = unsafe { self.photo_jpeg(photo) };
            match shot {
                Some(shot) => {
                    let _ = tx.send(Ok(shot));
                }
                None => {
                    log_s0("cam: photo encode failed");
                    let _ = tx.send(Err(user_err("사진을 찍지 못했어요", "Could not take the photo.")));
                }
            }
        }
    }

    thread_local! {
        /// 세션 델리게이트는 AVFoundation이 약하게 참조하므로 여기서 붙들어 둔다(메인 스레드만 만지고, close에서 거둔다).
        static HOLD: RefCell<Option<Retained<CamDelegate>>> = const { RefCell::new(None) };
    }

    /// 카메라 권한 판정(0 notDetermined · 1 restricted · 2 denied · 3 authorized).
    /// `Ask`는 iOS에 방금 물었다(답은 채널로 — NSString·블록이 !Send라 이 함수 안에서만 쓴다).
    fn ask_permission(device_cls: &'static AnyClass) -> Result<Option<std::sync::mpsc::Receiver<bool>>, OpenOutcome> {
        let vide = NSString::from_str("vide");
        // SAFETY: authorizationStatusForMediaType: — 클래스 메서드, 스레드 제한 없다.
        let status: isize = unsafe { msg_send![device_cls, authorizationStatusForMediaType: &*vide] };
        if status == 0 {
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let handler = RcBlock::new(move |granted: Bool| {
                let _ = tx.send(granted.as_bool());
            });
            // SAFETY: requestAccessForMediaType:completionHandler: — 블록은 iOS가 복사해 간직한다.
            let _: () = unsafe {
                msg_send![device_cls, requestAccessForMediaType: &*vide, completionHandler: &*handler]
            };
            Ok(Some(rx))
        } else if status != 3 {
            log_s0(&format!("cam: permission status={status}"));
            Err(OpenOutcome::Denied)
        } else {
            Ok(None) // 이미 승인
        }
    }

    /// 카메라 세션을 연다. 권한을 묻고(처음만) 승인되면 메인 뷰 계층에 미리보기를 깐다.
    /// 이미 열려 있으면 바로 성공(Android sessionActive 재진입과 같다).
    pub(crate) async fn open(webview: &Webview) -> OpenOutcome {
        if WANT.load(Ordering::SeqCst) {
            return OpenOutcome::Ok;
        }
        if framework(&AVFOUNDATION, c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation").is_null() {
            log_s0("cam: AVFoundation not available");
            return OpenOutcome::Unavailable;
        }
        let Some(device_cls) = AnyClass::get(c"AVCaptureDevice") else {
            log_s0("cam: AVCaptureDevice missing");
            return OpenOutcome::Unavailable;
        };
        // 권한. ObjC 객체는 ask_permission 안에서만 살고, await 사이에는 채널만 건넌다.
        let rx = match ask_permission(device_cls) {
            Err(out) => return out,
            Ok(rx) => rx,
        };
        if let Some(rx) = rx {
            let granted = tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(false))
                .await
                .unwrap_or(false);
            if !granted {
                log_s0("cam: permission denied");
                return OpenOutcome::Denied;
            }
        }

        // 세션 놓이는 일은 메인 뷰 계층에서 한다(웹뷰 뒤에 깔고 투명하게 만든다).
        let app = webview.app_handle().clone();
        let (tx, rx) = std::sync::mpsc::channel::<OpenOutcome>();
        let queued = webview.with_webview(move |pv| {
            let out = match MainThreadMarker::new() {
                // SAFETY: 메인 스레드에서만 뷰 계층과 세션을 만진다.
                // SAFETY: 메인 스레드에서만 뷰 계층과 세션을 만진다. 예외면 걷고 OS 스캐너로 간다.
                Some(mtm) => guarded("open", || unsafe { start(mtm, pv, app) }).unwrap_or_else(|| {
                    close();
                    OpenOutcome::Unavailable
                }),
                None => OpenOutcome::Unavailable,
            };
            let _ = tx.send(out);
        });
        if queued.is_err() {
            return OpenOutcome::Unavailable;
        }
        tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(OpenOutcome::Unavailable))
            .await
            .unwrap_or(OpenOutcome::Unavailable)
    }

    /// 메인 스레드: 뒤 카메라 세션을 만들고 웹뷰 뒤에 미리보기를 깐 뒤 웹뷰를 투명하게 만든다.
    ///
    /// SAFETY: 메인 스레드에서만 부른다. 웹뷰·세션·출력은 여기서 만들어 `Live`에
    /// 붙들어 두고(놓아주는 일은 `close`가 메인에서 한다) AVFoundation을 msg_send로 부른다.
    unsafe fn start(mtm: MainThreadMarker, pv: tauri::webview::PlatformWebview, app: AppHandle) -> OpenOutcome {
        if HOLD.with(|h| h.borrow().is_some()) {
            return OpenOutcome::Ok; // 이미 세션이 있다(WANT가 거짓인 경우는 없다)
        }
        let Some(web) = Retained::retain(pv.inner() as *mut UIView) else {
            log_s0("cam: webview view missing");
            return OpenOutcome::Unavailable;
        };
        let unavailable = |why: &str| -> OpenOutcome {
            log_s0(&format!("cam: {why}"));
            OpenOutcome::Unavailable
        };
        // SAFETY: 오류 객체 설명 읽기.
        let unavailable_err = |why: &str, err: *mut AnyObject| -> OpenOutcome {
            log_s0(&format!("cam: {} ({})", why, unsafe { describe(err) }));
            OpenOutcome::Unavailable
        };
        // 뒤 광각 카메라. 시뮬레이터는 nil이다 → Unavailable(OS 스캐너 대체로 간다).
        let Some(device_cls) = AnyClass::get(c"AVCaptureDevice") else {
            return unavailable("AVCaptureDevice missing");
        };
        let wide = NSString::from_str("AVCaptureDeviceTypeBuiltInWideAngleCamera");
        let vide = NSString::from_str("vide");
        // SAFETY: defaultDeviceWithDeviceType:mediaType:position: — 클래스 메서드. position 1은 뒤다.
        let device: Option<Retained<AnyObject>> =
            unsafe { msg_send![device_cls, defaultDeviceWithDeviceType: &*wide, mediaType: &*vide, position: 1isize] };
        let Some(device) = device else {
            return unavailable("no back camera");
        };
        let Some(session) = (unsafe {
            AnyClass::get(c"AVCaptureSession").and_then(|c| new_object(c))
        }) else {
            return unavailable("AVCaptureSession missing");
        };
        let Some(photo_out) = (unsafe {
            AnyClass::get(c"AVCapturePhotoOutput").and_then(|c| new_object(c))
        }) else {
            return unavailable("AVCapturePhotoOutput missing");
        };
        let Some(video_out) = (unsafe {
            AnyClass::get(c"AVCaptureVideoDataOutput").and_then(|c| new_object(c))
        }) else {
            return unavailable("AVCaptureVideoDataOutput missing");
        };

        // 분석 델리게이트(세션이 약하게 참조하므로 HOLD가 살려 둔다).
        let delegate = mtm.alloc::<CamDelegate>().set_ivars(Cam {
            app,
            live: Mutex::new(Live::default()),
            view_w: AtomicU64::new(0),
            view_h: AtomicU64::new(0),
            smooth: Mutex::new(QuadSmooth::new()),
            tx_shot: Mutex::new(None),
        });
        let delegate: Retained<CamDelegate> = unsafe { msg_send![super(delegate), init] };

        // SAFETY: 세션 구성 begin/commit 사이에서 입력·출력을 더하고 연결 방향을 고정한다.
        unsafe {
            let preset = NSString::from_str("AVCaptureSessionPresetPhoto");
            let _: () = msg_send![&*session, setSessionPreset: &*preset];
            let _: () = msg_send![&*session, beginConfiguration];

            // deviceInputWithDevice:error:는 AVCaptureDeviceInput의 클래스 메서드다.
            // AVCaptureDevice에 보내면 NSInvalidArgumentException이 난다(0.2.5 스캔 단추 크래시).
            let Some(input_cls) = AnyClass::get(c"AVCaptureDeviceInput") else {
                let _: () = msg_send![&*session, commitConfiguration];
                return unavailable("AVCaptureDeviceInput missing");
            };
            let mut err: *mut AnyObject = ptr::null_mut();
            let input: Option<Retained<AnyObject>> =
                msg_send![input_cls, deviceInputWithDevice: &*device, error: &mut err];
            let Some(input) = input else {
                let _: () = msg_send![&*session, commitConfiguration];
                return unavailable_err("device input failed", err);
            };
            let ok: Bool = msg_send![&*session, canAddInput: &*input];
            if !ok.as_bool() {
                let _: () = msg_send![&*session, commitConfiguration];
                return unavailable("input refused");
            }
            let _: () = msg_send![&*session, addInput: &*input];

            // 사진 최고 품질은 세션을 시작하기 전에 정해야 한다.
            let _: () = msg_send![&*photo_out, setMaxPhotoQualityPrioritization: 3isize];
            for output in [&photo_out, &video_out] {
                let ok: Bool = msg_send![&*session, canAddOutput: &**output];
                if !ok.as_bool() {
                    let _: () = msg_send![&*session, commitConfiguration];
                    return unavailable("output refused");
                }
                let _: () = msg_send![&*session, addOutput: &**output];
            }
            // 분석 출력 설정: 늦은 프레임은 버리고(프리뷰를 막지 않게) 420f 전범위
            // YUV로 받는다(analyze가 420v·420f·BGRA를 읽는다). 델리게이트를 분석
            // 직렬 큐(ANALYSIS_Q, dispatch 큐 — 이 API에 맞는 값)에 달지 않으면
            // analyze가 영원히 돌지 않는다(결함). typed 크레이트를 더하지 않고
            // NSNumber·NSDictionary를 클래스 조회로 만든다.
            let analysis_q = serial_queue(&ANALYSIS_Q, c"dw.cam.analysis");
            let Some(num_cls) = AnyClass::get(c"NSNumber") else {
                let _: () = msg_send![&*session, commitConfiguration];
                return unavailable("NSNumber missing");
            };
            let Some(dict_cls) = AnyClass::get(c"NSDictionary") else {
                let _: () = msg_send![&*session, commitConfiguration];
                return unavailable("NSDictionary missing");
            };
            // kCVPixelFormatType_420YpCbCr8BiPlanarFullRange('420f').
            let num: Retained<AnyObject> =
                msg_send![num_cls, numberWithUnsignedInt: 0x3432_3066u32];
            let pix_key = NSString::from_str("PixelFormatType");
            let settings: Option<Retained<AnyObject>> =
                msg_send![dict_cls, dictionaryWithObject: &*num, forKey: &*pix_key];
            if let Some(settings) = settings {
                let _: () = msg_send![&*video_out, setVideoSettings: &*settings];
            }
            let _: () =
                msg_send![&*video_out, setAlwaysDiscardsLateVideoFrames: Bool::YES];
            let _: () =
                msg_send![&*video_out, setSampleBufferDelegate: &*delegate, queue: analysis_q];
            // 연결(사진·분석)을 세로로 고정한다 — 시작 전이어야 분석 버퍼가 물리적으로 회전해 온다.
            fix_portrait(&photo_out, &vide);
            fix_portrait(&video_out, &vide);
            let _: () = msg_send![&*session, commitConfiguration];
        }

        // 미리보기 레이어(AspectFill)를 웹뷰와 같은 크기 컨테이너에 얹어 부모 맨 아래에 깐다.
        let Some(preview_cls) = AnyClass::get(c"AVCaptureVideoPreviewLayer") else {
            return unavailable("AVCaptureVideoPreviewLayer missing");
        };
        // SAFETY: layerWithSession: — 미리보기 레이어를 세션에 묶어 만든다(자동 해제 반환이다).
        let preview: Option<Retained<AnyObject>> =
            unsafe { msg_send![preview_cls, layerWithSession: &*session] };
        let Some(preview) = preview else {
            return unavailable("preview layer failed");
        };
        // SAFETY: alloc/initWithFrame: — 미리보기를 깔 컨테이너(웹뷰와 같은 크기).
        let container: Retained<UIView> =
            unsafe { msg_send![mtm.alloc::<UIView>(), initWithFrame: web.frame()] };
        unsafe {
            let gravity = NSString::from_str("AVLayerVideoGravityResizeAspectFill");
            let _: () = msg_send![&*preview, setVideoGravity: &*gravity];
            let _: () = msg_send![&*preview, setFrame: container.bounds()];
            // 미리보기 연결도 세로로 고정한다(지원할 때만 — set_conn_portrait가 가린다).
            let conn: Option<Retained<AnyObject>> = msg_send![&*preview, connection];
            if let Some(conn) = conn {
                set_conn_portrait(&conn);
            }
            // 컨테이너의 레이어는 AnyObject로 만진다(objc2-quartz-core 기능을 더하지 않았다).
            let layer: *mut AnyObject = msg_send![&*container, layer];
            let _: () = msg_send![layer, addSublayer: &*preview];
            let Some(parent) = web.superview() else {
                return unavailable("webview has no superview");
            };
            parent.insertSubview_atIndex(&container, 0);
        }

        // 웹뷰를 투명하게 만든다(되돌릴 값은 먼저 저장한다). 페이지는 html.camera-on으로 이미 투명 배경을 그린다.
        let prev_opaque = web.isOpaque();
        let prev_web_bg = web.backgroundColor();
        let scroll: *mut AnyObject = msg_send![&*web, scrollView];
        let prev_scroll_bg: Option<Retained<UIColor>> = if scroll.is_null() {
            None
        } else {
            let bg: Option<Retained<UIColor>> = msg_send![scroll, backgroundColor];
            let _: () = msg_send![scroll, setBackgroundColor: ptr::null_mut::<UIColor>()];
            bg
        };
        let _: () = msg_send![&*web, setOpaque: Bool::NO];
        web.setBackgroundColor(Some(&UIColor::clearColor()));
        let (vw, vh) = (container.bounds().size.width, container.bounds().size.height);
        let ivars = delegate.ivars();
        ivars.view_w.store(vw.to_bits(), Ordering::Relaxed);
        ivars.view_h.store(vh.to_bits(), Ordering::Relaxed);

        // 자이로(움직임). 못 쓰면 motion은 0으로 간다(웹 자동 촬영이 조금 보수적일 뿐이다).
        let motion = (!framework(
            &CORE_MOTION,
            c"/System/Library/Frameworks/CoreMotion.framework/CoreMotion",
        )
        .is_null())
        .then(|| AnyClass::get(c"CMMotionManager"))
            .flatten()
            .and_then(|c| unsafe { new_object(c) })
            .filter(|m| {
                // SAFETY: isGyroAvailable — 읽기 전용 속성.
                let avail: Bool = unsafe { msg_send![m, isGyroAvailable] };
                avail.as_bool()
            });
        // startGyroUpdatesToQueue:는 NSOperationQueue를 받는다(dispatch 큐가 아니다).
        // dispatch 큐를 넘기면 첫 자이로 샘플 때 CoreMotion이 addOperationWithBlock:을
        // 보내 못 찾아 예외가 나고, 그 스레드에서는 guarded가 없어 abort한다(수정 빌드 크래시).
        let mut motion_q: Option<Retained<AnyObject>> = None;
        if let Some(m) = &motion {
            let handler = RcBlock::new(|gyro: *mut AnyObject, _err: *mut AnyObject| {
                // CoreMotion 큐: 예외가 Rust 프레임을 넘으면 abort하므로 guarded로 받는다.
                let _ = guarded("gyro", || {
                    if gyro.is_null() {
                        return;
                    }
                    // SAFETY: CMGyroData.rotationRate는 {x,y,z: double} C 구조체.
                    let rate: CMRotationRate = unsafe { msg_send![gyro, rotationRate] };
                    let mag = (rate.x * rate.x + rate.y * rate.y + rate.z * rate.z).sqrt();
                    MOTION.store(mag.to_bits(), Ordering::Relaxed);
                });
            });
            if let Some(mq) =
                AnyClass::get(c"NSOperationQueue").and_then(|c| unsafe { new_object(c) })
            {
                // SAFETY: NSOperationQueue + 블록. 큐는 Live가 함께 살려 둔다.
                let _: () =
                    unsafe { msg_send![m, startGyroUpdatesToQueue: &*mq, withHandler: &*handler] };
                motion_q = Some(mq);
            }
        }

        // 앱 배경 알림 2개(메인 스레드에서 온다).
        // SAFETY: NSNotificationCenter 등록 — 관찰자는 HOLD가 살려 둔다.
        unsafe {
            let nc: Option<Retained<AnyObject>> =
                AnyClass::get(c"NSNotificationCenter").map(|c| msg_send![c, defaultCenter]);
            if let Some(center) = nc {
                let resign = NSString::from_str("UIApplicationWillResignActiveNotification");
                let become_note = NSString::from_str("UIApplicationDidBecomeActiveNotification");
                let _: () = msg_send![&*center,
                    addObserver: &*delegate,
                    selector: sel!(applicationWillResignActive:),
                    name: &*resign,
                    object: ptr::null_mut::<AnyObject>()
                ];
                let _: () = msg_send![&*center,
                    addObserver: &*delegate,
                    selector: sel!(applicationDidBecomeActive:),
                    name: &*become_note,
                    object: ptr::null_mut::<AnyObject>()
                ];
            }
        }

        // 세션·기기·출력·뷰를 델리게이트 ivars로 옮긴다(놓아주는 일은 close가 메인에서 한다).
        if let Ok(mut live) = ivars.live.lock() {
            *live = Live {
                session: Some(session.clone()),
                device: Some(device),
                photo_out: Some(photo_out),
                motion,
                motion_q,
                container: Some(container),
                web: Some(web),
                prev_opaque,
                prev_web_bg,
                prev_scroll_bg,
            };
        }
        HOLD.with(|h| *h.borrow_mut() = Some(delegate));
        WANT.store(true, Ordering::SeqCst);

        // startRunning은 메인을 수 초 막을 수 있으므로 분석 직렬 큐에서 돌린다. Retained는
        // !Send라 포인터만 넘기고(WANT가 거짓이면 이미 닫힌 세션이므로 무시) ivars가 살려 둔다.
        let session_ptr = Retained::as_ptr(&session) as *mut AnyObject as usize;
        let block = RcBlock::new(move || {
            if WANT.load(Ordering::SeqCst) {
                // SAFETY: AVCaptureSession.startRunning — 세션은 ivars가 살려 둔 객체다.
                let _: () = unsafe { msg_send![session_ptr as *mut AnyObject, startRunning] };
            }
        });
        let q = serial_queue(&ANALYSIS_Q, c"dw.cam.analysis");
        // SAFETY: 블록은 큐가 복사해 간직한다(RcBlock은 호출 뒤 버려도 된다).
        unsafe { dispatch_async(q, RcBlock::as_ptr(&block)) };
        ACTIVE.store(true, Ordering::SeqCst);
        log_s0("cam: session starting");
        OpenOutcome::Ok
    }

    /// 출력의 분석 연결을 세로로 고정한다. 연결이 없거나 세로를 지원하지 않으면
    /// 그만둔다(세로가 기본값이고, 사진 출력은 EXIF로 방향을 다룬다).
    ///
    /// SAFETY: 지원 여부 조회 뒤에만 대입한다. 지원하지 않는 값에 대입하면
    /// NSInvalidArgumentException이 난다(0.2.5 스캔 단추 크래시와 같은 길).
    unsafe fn fix_portrait(output: &AnyObject, media: &NSString) {
        let conn: Option<Retained<AnyObject>> = msg_send![output, connectionWithMediaType: media];
        if let Some(conn) = conn {
            set_conn_portrait(&conn);
        }
    }

    /// 연결 하나를 세로로 고정한다(fix_portrait·미리보기 공용). iOS 17+는
    /// `videoRotationAngle`(세로 = 90°), 그 전에는 `videoOrientation`(세로 = 1).
    ///
    /// SAFETY: 어느 쪽이든 지원하는 각도·값에만 대입한다.
    unsafe fn set_conn_portrait(conn: &AnyObject) {
        let modern: Bool = msg_send![conn, respondsToSelector: sel!(isVideoRotationAngleSupported:)];
        if modern.as_bool() {
            let ok: Bool = msg_send![conn, isVideoRotationAngleSupported: 90.0f64];
            if ok.as_bool() {
                let _: () = msg_send![conn, setVideoRotationAngle: 90.0f64];
                return;
            }
        }
        let supported: Bool = msg_send![conn, isVideoOrientationSupported];
        if supported.as_bool() {
            let _: () = msg_send![conn, setVideoOrientation: 1isize];
        }
    }

    impl CamDelegate {
        /// 줄인 프레임에서 쪽 윤곽(왼위 원점 0..1 네 점, TL→TR→BR→BL)을 찾는다.
        /// Vision 문서 탐지 먼저, 없거나 실패하면 Rust 탐지기.
        /// 줄인 프레임 기준 0..1 여덟 숫자(TL→TR→BR→BL)와 탐지기 출처를 돌려준다.
        ///
        /// SAFETY: Vision과 Rust 탐지기에 읽기 전용 입력을 넘긴다.
        unsafe fn find_quad(&self, w: usize, h: usize, gray: &[u8]) -> (Option<[f32; 8]>, &'static str) {
            if VISION_OK.load(Ordering::Relaxed) {
                if let Some(flat) = self.vision_quad(w, h, gray) {
                    return (Some(flat), "V");
                }
            }
            (crate::capture::detect_quad(w, h, gray).map(quad_to_flat), "R")
        }

        /// Vision `VNDetectDocumentSegmentationRequest`(iOS 15+). 못 찾거나 실패하면 None.
        /// 클래스가 없는 판은 VISION_OK를 꺼 1회 판정으로 끝낸다.
        ///
        /// SAFETY: Vision 호출은 헤더 선언과 같은 셀렉터·인자형이다. 입력은 재사용 픽셀버퍼.
        unsafe fn vision_quad(&self, w: usize, h: usize, gray: &[u8]) -> Option<[f32; 8]> {
            if framework(&VISION, c"/System/Library/Frameworks/Vision.framework/Vision").is_null() {
                VISION_OK.store(false, Ordering::Relaxed);
                return None;
            }
            let Some(handler_cls) = AnyClass::get(c"VNImageRequestHandler") else {
                VISION_OK.store(false, Ordering::Relaxed);
                return None;
            };
            let Some(request_cls) = AnyClass::get(c"VNDetectDocumentSegmentationRequest") else {
                VISION_OK.store(false, Ordering::Relaxed);
                return None;
            };
            let _ = (handler_cls, request_cls); // 가용 판정용. 본체는 run_vision이 다시 찾는다.
            // SAFETY: 아래 run_vision은 읽기 전용 입력을 같은 셀렉터·인자형으로 부른다.
            unsafe { Self::run_vision(w, h, gray) }
        }

        /// Vision 요청 본체(클래스 가용 판정은 호출부). 라이브 프레임·스틸이 같이 쓴다.
        ///
        /// SAFETY: Vision 호출은 헤더 선언과 같은 셀렉터·인자형이다. 입력은 재사용 픽셀버퍼.
        unsafe fn run_vision(w: usize, h: usize, gray: &[u8]) -> Option<[f32; 8]> {
            let Some(fns) = cv() else { return None };
            let Some(handler_cls) = AnyClass::get(c"VNImageRequestHandler") else { return None };
            let Some(request_cls) = AnyClass::get(c"VNDetectDocumentSegmentationRequest") else {
                return None;
            };
            let buf = vision_buf(w, h)?;
            // 줄인 행을 재사용 버퍼에 옮겨 담는다(행마다 버퍼 stride).
            let stride = unsafe { (fns.pb_stride)(buf) };
            let base = unsafe { (fns.pb_base)(buf) };
            if base.is_null() {
                return None;
            }
            for r in 0..h {
                unsafe {
                    ptr::copy_nonoverlapping(
                        gray.get(r * w..)?.as_ptr(),
                        (base as *mut u8).add(r * stride),
                        w,
                    );
                }
            }
            // SAFETY: 픽셀버퍼 처리기(속성 없음)와 문서 탐지 요청. 결과는 풀 안에서 읽는다.
            let handler_raw: *mut AnyObject = msg_send![handler_cls, alloc];
            let no_opts: *mut AnyObject = ptr::null_mut();
            let handler: Option<Retained<AnyObject>> =
                Retained::from_raw(msg_send![handler_raw, initWithCVPixelBuffer: buf, options: no_opts]);
            let Some(handler) = handler else {
                return None;
            };
            let Some(request) = (unsafe { new_object(request_cls) }) else {
                return None;
            };
            let requests = NSArray::from_slice(&[&*request]);
            let mut err: *mut AnyObject = ptr::null_mut();
            let ok: Bool = msg_send![&*handler, performRequests: &*requests, error: &mut err as *mut *mut AnyObject];
            if !ok.as_bool() {
                return None; // 프레임마다 로그를 남기지 않는다(10/s라 소음이다)
            }
            let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&*request, results];
            let Some(observation) = results.and_then(|r| r.firstObject()) else {
                return None;
            };
            let known: Bool = msg_send![&*observation, respondsToSelector: sel!(topLeft)];
            if !known.as_bool() {
                return None;
            }
            // Vision의 네 점은 왼쪽 아래 원점이다.
            let tl: CGPoint = msg_send![&*observation, topLeft];
            let tr: CGPoint = msg_send![&*observation, topRight];
            let br: CGPoint = msg_send![&*observation, bottomRight];
            let bl: CGPoint = msg_send![&*observation, bottomLeft];
            let f = |p: CGPoint| (p.x as f32, p.y as f32);
            Some(to_top_left_quad(f(tl), f(tr), f(br), f(bl)))
        }

        /// 사진 데이터를 방향이 구워진 JPEG로 만들어 `scan-tmp/cap/<n>.jpg`에 쓴다
        /// (센서 해상도 그대로 — 잘라 내기는 웹이 `scan_crop`으로 한다).
        ///
        /// SAFETY: UIImage 그리기 문맥은 어느 스레드에서나 쓸 수 있다(ios_scan과 같다).
        #[allow(deprecated)]
        unsafe fn photo_jpeg(&self, photo: *mut AnyObject) -> Option<Shot> {
            let data: Option<Retained<NSData>> = msg_send![photo, fileDataRepresentation];
            let Some(data) = data else { return None };
            let Some(uiimage_cls) = AnyClass::get(c"UIImage") else { return None };
            let img: Option<Retained<UIImage>> = msg_send![uiimage_cls, imageWithData: &*data];
            let Some(img) = img else { return None };
            // 다시 그려 EXIF 방향을 픽셀에 굽는다(jpeg-decoder·pdf-lib는 EXIF를 보지 않는다 — R14 함정).
            let (size, scale) = (img.size(), img.scale());
            let (pw, ph) = (size.width * scale, size.height * scale);
            if !pw.is_finite() || !ph.is_finite() || pw < 1.0 || ph < 1.0 {
                return None;
            }
            let upright = {
                UIGraphicsBeginImageContextWithOptions(CGSize::new(pw, ph), true, 1.0);
                img.drawInRect(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(pw, ph)));
                let out = UIGraphicsGetImageFromCurrentImageContext();
                UIGraphicsEndImageContext();
                out
            };
            let jpeg = upright?.jpeg_representation(JPEG_QUALITY)?.to_vec();
            let dir = scan_root().join("cap");
            fs::create_dir_all(&dir).ok()?;
            let no = SHOT_NO.fetch_add(1, Ordering::SeqCst);
            let path = dir.join(format!("{no}.jpg"));
            fs::write(&path, &jpeg).ok()?;
            // 촬영 스틸의 윤곽은 Vision으로(같은 요청, 전 해상도 still) — Rust
            // 재탐지보다 정확하다(1.jpg BL이 왼쪽으로 25% 삐져나간 사례).
            // 방향은 위에 픽셀에 구웠다(Vision에 upright). 못 찾으면 None —
            // 웹이 scan_crop에서 Rust로 다시 찾는다.
            // Vision 스틸 탐지는 풀 안에서(결과 읽기까지).
            let vquad = autoreleasepool(|_| vision_quad_jpeg(&jpeg).map(quad_to_flat));
            log_s0(&format!("cam: shot n={no} vquad={}", vquad.is_some()));
            Some(Shot {
                path: path.display().to_string(),
                w: pw as u32,
                h: ph as u32,
                quad: vquad,
            })
        }
    }

    /// 센서 해상도 사진 한 장을 찍는다(메인 스레드). 답은 `tx`로 한 번 간다.
    pub(crate) fn shoot(tx: Sender<Result<Shot, String>>) {
        let _ = guarded("shoot", move || shoot_inner(tx));
    }

    fn shoot_inner(tx: Sender<Result<Shot, String>>) {
        let Some(del) = HOLD.with(|h| h.borrow().clone()) else {
            let _ = tx.send(Err(user_err("카메라가 닫혔어요", "The camera is closed.")));
            return;
        };
        let Some(photo_out) = del.ivars().live.lock().ok().and_then(|g| g.photo_out.clone()) else {
            let _ = tx.send(Err(user_err("카메라가 닫혔어요", "The camera is closed.")));
            return;
        };
        // 찍는 동안 오는 답을 붙든다(닫으면 close가 Err로 푼다).
        if let Ok(mut g) = del.ivars().tx_shot.lock() {
            *g = Some(tx);
        }
        // SAFETY: photoSettings(기본 설정)에 최고 품질을 얹어 찍는다. 델리게이트는 HOLD가 살려 둔다.
        unsafe {
            let Some(settings_cls) = AnyClass::get(c"AVCapturePhotoSettings") else {
                return;
            };
            let settings: Option<Retained<AnyObject>> = msg_send![settings_cls, photoSettings];
            if let Some(settings) = settings {
                let _: () = msg_send![&*settings, setPhotoQualityPrioritization: 3isize];
                let _: () = msg_send![&*photo_out, capturePhotoWithSettings: &*settings, delegate: &*del];
            }
        }
    }

    /// 손전등을 켜거나 끈다(메인 스레드). 실패해도 조용하다 — 촬영은 계속한다.
    pub(crate) fn torch(on: bool) {
        let _ = guarded("torch", move || torch_inner(on));
    }

    fn torch_inner(on: bool) {
        let Some(del) = HOLD.with(|h| h.borrow().clone()) else { return };
        let Some(device) = del.ivars().live.lock().ok().and_then(|g| g.device.clone()) else {
            return;
        };
        // SAFETY: torch 속성은 잠근 뒤에 바꾼다. 토치가 없는 기기는 건드리지 않는다.
        unsafe {
            let has: Bool = msg_send![&*device, hasTorch];
            if !has.as_bool() {
                return;
            }
            let mut err: *mut AnyObject = ptr::null_mut();
            let locked: Bool = msg_send![&*device, lockForConfiguration: &mut err as *mut *mut AnyObject];
            if !locked.as_bool() {
                return;
            }
            let _: () = msg_send![&*device, setTorchMode: if on { 1isize } else { 0isize }];
            let _: () = msg_send![&*device, unlockForConfiguration];
        }
    }

    /// 미리보기를 떼고 웹뷰를 불투명으로 되돌린다(메인 스레드). 여러 번 불러도 안전하다.
    pub(crate) fn close() {
        let _ = guarded("close", close_inner);
    }

    fn close_inner() {
        // 먼저 뜻을 끊는다(늦게 도는 startRunning·didBecomeActive가 다시 켜지 않게).
        WANT.store(false, Ordering::SeqCst);
        let Some(del) = HOLD.with(|h| h.borrow_mut().take()) else { return };
        // 대기 중인 shoot을 푼다.
        if let Some(tx) = del.ivars().tx_shot.lock().ok().and_then(|mut g| g.take()) {
            let _ = tx.send(Err(user_err("카메라가 닫혔어요", "The camera is closed.")));
        }
        // SAFETY: 살아 있는 값을 메인에서 꺼내 놓아준다(UIView는 메인에서만 놓아준다).
        let Some(mut live) = del.ivars().live.lock().ok().map(|mut g| std::mem::take(&mut *g)) else {
            return;
        };
        unsafe {
            if let Some(m) = live.motion.take() {
                let _: () = msg_send![&*m, stopGyroUpdates];
            }
            if ACTIVE.swap(false, Ordering::SeqCst) {
                if let Some(session) = live.session.as_ref() {
                    let _: () = msg_send![session, stopRunning];
                }
            }
            if let Some(nc_cls) = AnyClass::get(c"NSNotificationCenter") {
                let center: Retained<AnyObject> = msg_send![nc_cls, defaultCenter];
                let resign = NSString::from_str("UIApplicationWillResignActiveNotification");
                let become_note = NSString::from_str("UIApplicationDidBecomeActiveNotification");
                let _: () = msg_send![&*center, removeObserver: &*del, name: &*resign, object: ptr::null_mut::<AnyObject>()];
                let _: () = msg_send![&*center, removeObserver: &*del, name: &*become_note, object: ptr::null_mut::<AnyObject>()];
            }
            if let Some(container) = live.container.take() {
                container.removeFromSuperview();
            }
            if let Some(web) = live.web.take() {
                let _: () = msg_send![&*web, setOpaque: Bool::from(live.prev_opaque)];
                web.setBackgroundColor(live.prev_web_bg.as_deref());
                let scroll: *mut AnyObject = msg_send![&*web, scrollView];
                if !scroll.is_null() {
                    let prev: *mut UIColor = live
                        .prev_scroll_bg
                        .as_deref()
                        .map_or_else(ptr::null_mut, |c| c as *const UIColor as *mut UIColor);
                    let _: () = msg_send![scroll, setBackgroundColor: prev];
                }
            }
        }
        log_s0("cam: closed");
    }

    /// 앱 설정 화면(카메라 권한)을 연다(메인 스레드).
    pub(crate) fn open_settings() {
        let Some(ui_cls) = AnyClass::get(c"UIApplication") else { return };
        // SAFETY: sharedApplication·openURL은 메인 스레드에서만.
        let app: Option<Retained<AnyObject>> = unsafe { msg_send![ui_cls, sharedApplication] };
        let Some(app) = app else { return };
        // UIApplicationOpenSettingsURLString의 값("app-settings:")으로 설정 화면을 연다.
        let s = NSString::from_str("app-settings:");
        let url: Option<Retained<NSURL>> = unsafe { msg_send![objc2::class!(NSURL), URLWithString: &*s] };
        let Some(url) = url else { return };
        // SAFETY: openURL:options:completionHandler: — 옵션·완료는 넘기지 않는다.
        unsafe {
            let _: () = msg_send![&*app,
                openURL: &*url,
                options: ptr::null_mut::<AnyObject>(),
                completionHandler: ptr::null_mut::<AnyObject>()
            ];
        }
    }

    /// 스틸 1회 Vision 탐지의 긴 변 한도. 3024×4032 스틸은 1008×1344로 —
    /// 1.3MP라 기기에서 수백 ms, 모서리는 크기 무관이라 정확도는 유지된다.
    const VIS_STILL_SIDE: usize = 1600;

    /// 사진 JPEG 1장에서 Vision 문서 윤곽을 찾는다(촬영 직후·`scan_crop` 예비).
    /// 바이트는 방향이 이미 구워진 upright다(photo_jpeg가 다시 그린다) —
    /// Vision에 방향 옵션 없이 그대로 준다. Vision이 없거나 못 찾으면 None —
    /// 호출부가 Rust 탐지기로 내려간다(읽기 전용 입력이라 unsafe 호출은 안에서 감싼다).
    pub(crate) fn vision_quad_jpeg(bytes: &[u8]) -> Option<crate::capture::Quad> {
        let (w, h, rgb) = crate::dewarp::decode_jpeg(bytes)?;
        let gray = crate::capture::rgb_to_gray(&rgb);
        let (sw, sh, small) = crate::capture::shrink_gray(w, h, &gray, VIS_STILL_SIDE);
        // SAFETY: run_vision은 잠근 재사용 버퍼에만 쓰고 읽기 전용 입력을 같은
        // 셀렉터·인자형으로 부른다(라이브 프레임과 같은 계약).
        unsafe { CamDelegate::run_vision(sw, sh, &small) }.map(flat_to_quad)
    }

    /// 줄인 프레임을 담을 재사용 L008(한 성분 8비트) 픽셀버퍼. 크기가 다르면 새로 만들고
    /// 옛 것은 놓아주지 않는다 — 세션마다 한두 개(수 MB)의 상한 있는 누수(위 VISION_BUF 주석).
    fn vision_buf(w: usize, h: usize) -> Option<*mut c_void> {
        let fns = cv()?;
        let mut slot = VISION_BUF.lock().ok()?;
        if let Some((bw, bh, p)) = *slot {
            if bw == w && bh == h {
                return Some(p as *mut c_void);
            }
        }
        let mut out: *mut c_void = ptr::null_mut();
        // SAFETY: CVPixelBufferCreate — allocator·속성 없음. kCVPixelFormatType_OneComponent8('L008').
        let rc = unsafe { (fns.pb_create)(ptr::null_mut(), w, h, 0x4C30_3038, ptr::null_mut(), &mut out) };
        if rc != 0 || out.is_null() {
            return None;
        }
        *slot = Some((w, h, out as usize));
        Some(out)
    }
}
