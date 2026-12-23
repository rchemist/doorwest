//! 종이 스캔 휜 종이 펴기: 글줄 기반 세로 재배치(S).
//!
//! 순수 Rust로 짰다. 모델·서버·네트워크 없이 글줄의 세로 휨을 읽어 3차 B스플라인
//! 면으로 세로 변위장을 맞추고 다시 읽어 편다. 실패 조건(아래 문턱)을 하나라도
//! 어기면 `None`을 돌려 스캔 흐름이 원본을 쓰게 한다.
//!
//! iOS·Android 양쪽에서 같은 Rust 코드로 돈다. JPEG 입출력만 외부 크레이트
//! (`jpeg-decoder`, `jpeg-encoder`)를 쓴다.
//!
//! 정밀 펴기(UVDoc, `dewarp_ml.rs`)는 이 모듈 앞에 놓인다. `dewarp_chain`이
//! **정밀 → 기본(S) → 원본** 순서로 내려가고, 글줄 측정·S 맞춤·통과 규칙은 두 방법이
//! 같은 것을 쓴다.

use std::io::Cursor;

// ── 문턱: 합성 8쪽으로 정한 초기값. ─────────────────────
// 실문서에서 다시 조정해야 한다(미검증).
// 시간 예산은 두지 않는다. 사용자가 펴기를 켠 쪽은 오래 걸려도 끝까지 편다(진행 카드가 보인다).
/// 말도 안 되게 큰 입력의 메모리 보호. 스캐너는 긴 변 2000px 이하를 준다.
const MAX_SIDE: usize = 4096;
/// 같은 목적의 화소 수 상한.
const MAX_PIXELS: u64 = 16_777_216;
/// 쓸 만한 글줄 수. 미만이면 원본.
const MIN_ROWS: usize = 8;
/// 이미 곧은 쪽: 입력 `rms_all`이 이하면 원본.
const FLAT_MAX_RMS: f64 = 1.5;
/// 통과 규칙: 출력이 입력의 절반
/// 이하면서 이 값 이하일 때만 저장한다.
const PASS_MAX_RMS: f64 = 2.5;
/// 통과에 필요한 개선 비율(출력 ≤ 입력 × 이 값).
const PASS_RATIO: f64 = 0.5;
/// 변위 상한(쪽 높이 비율). 넘으면 원본.
const DMAX_FRAC: f64 = 0.15;
/// 야코비(1 + d(d)/dy) 허용 범위. 벗어나면 원본.
const JAC_MIN: f64 = 0.5;
const JAC_MAX: f64 = 1.5;
/// 출력 곧음을 잴 때 최소 글줄 수. 이보다 적으면 검증 불가로 원본.
const OUT_MIN_ROWS: usize = 3;
/// B스플라인 그물과 맞춤 상수.
const SPLINE_NX: usize = 12;
const SPLINE_NY: usize = 8;
const SPLINE_LAM: f64 = 0.03;
/// 둘째 차분 대비 첫째 차분 항의 무게.
const SPLINE_MU1: f64 = 0.05;
const SPLINE_RIDGE: f64 = 1e-4;
const SPLINE_ITERS: usize = 4;
/// 변위장 coarse 그물 간격(px).
const FIELD_STEP: usize = 8;
/// 출력 JPEG 화질. 스캔 원본(`ios_scan.rs`의 0.95)보다 살짝 낮은 90. 펴기 전후 이중
/// 손실을 줄이려고 원본 0.8·출력 80에서 함께 올렸다(2026-11-28).
const JPEG_QUALITY: u8 = 90;
/// 맞춤·검증용 축소 상한(긴 변 px). 글줄 검출·B스플라인 맞춤·곧음 검증은 이 크기에서
/// 돌리고 변위장만 원본 크기로 키워 다시 읽는다. 가우시안 블러(반경 15)와 연결 성분
/// 같은 O(화소) 단계가 12MP에서 수십 초 걸리던 것을 1/10로 줄인다. 잔차·변위는
/// 균일 축소라 원본 px로 되돌려(×k) 문턱을 그대로 쓴다.
const FIT_MAX_SIDE: usize = 1200;

/// 편 결과의 측정값(보고·시험용).
#[derive(Debug, Clone, Default)]
pub struct DewarpStats {
    /// 검출 글줄 수.
    pub rows: usize,
    /// 로버스트 맞춤 뒤 살린 글줄 수(무게 > 0.5).
    pub rows_used: usize,
    /// 검출 글자 칸 수.
    pub cells: usize,
    /// 입력 `rms_all`(px).
    pub rms_in: f64,
    /// 출력 `rms_all`(px).
    pub rms_out: f64,
    /// 최대 변위(px).
    pub d_max: f32,
    /// 야코비 최소값.
    pub j_min: f32,
    /// 야코비 최대값.
    pub j_max: f32,
}

/// JPEG 바이트를 펴서 새 JPEG 바이트로 돌려준다(기본 S). 실패는 `None`.
pub fn dewarp_jpeg(input: &[u8]) -> Option<Vec<u8>> {
    dewarp_jpeg_chain(input, false, None)
}

/// 정밀 단계: (입력 w, h, RGB)를 받아 (출력 w, h, RGB)를 돌려준다. 출력 크기는 정밀 단계가
/// 그물에서 잰 종이의 자연 크기라 입력과 다를 수 있다. 못 하면 `None`(모델이 없다, 그물을
/// 버렸다). `dewarp_ml::rectify`가 그것이다.
pub(crate) type UvStage<'a> = &'a dyn Fn(usize, usize, &[u8]) -> Option<(usize, usize, Vec<u8>)>;

/// 사슬이 고른 방법.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DewarpPath {
    /// 펴지 않음(원본).
    Original,
    /// 기본(S).
    Basic,
    /// 정밀(UVDoc, 또는 UVDoc 위에 S).
    Precise,
}

/// 사슬 결과와 측정값(보고·시험용).
#[derive(Debug, Clone)]
pub(crate) struct ChainResult {
    /// 편 JPEG. `None`이면 원본을 쓴다.
    pub jpeg: Option<Vec<u8>>,
    pub stats: DewarpStats,
    pub path: DewarpPath,
}

impl ChainResult {
    fn original(stats: DewarpStats) -> Self {
        ChainResult { jpeg: None, stats, path: DewarpPath::Original }
    }
}

/// JPEG 바이트를 펴서 새 JPEG 바이트로 돌려준다. `precise`가 참이고 정밀 단계(`uv`)가 있으면
/// **정밀 → 기본 → 원본** 순서로 내려간다. 시간 제한 없이 끝까지 편다.
///
/// * 정밀: `uv`(UVDoc)가 종이 단위로 편 그림을 준다. 그물 검사(접힘·경계·종횡·야코비)를 통과한
///   결과는 믿고 쓴다. 글줄 곧음은 실제 사진에서 잡음이 커서(기울기·원근·바닥 무늬) 모형 결과를
///   버리는 잣대로 쓰지 않는다(DocUNet 130장: 곧음 잣대가 잘 편 결과의 대부분을 버렸다).
///   휨이 남았고 글줄이 촘촘하면 그 위에 S를 얹되, S가 통과 못 하면 모형 결과다.
/// * 정밀이 못 하면(모델 없음, 그물 버림) 원본에 S(기본)를 시도한다.
pub fn dewarp_jpeg_chain(input: &[u8], precise: bool, uv: Option<UvStage<'_>>) -> Option<Vec<u8>> {
    dewarp_chain(input, precise, uv).jpeg
}

/// `dewarp_jpeg_chain`의 본문. 어느 방법을 썼는지도 돌려준다.
pub(crate) fn dewarp_chain(input: &[u8], precise: bool, uv: Option<UvStage<'_>>) -> ChainResult {
    let mut stats = DewarpStats::default();
    let (w, h, rgb) = match decode_jpeg(input) {
        Some(v) => v,
        None => return ChainResult::original(stats),
    };
    let gray = rgb_to_gray(&rgb);
    // 원본의 글줄은 한 번만 잰다(기본으로 내려갈 때도 그대로 쓴다). 정밀은 글줄을 못 재는 쪽
    // (사진·표가 많은 쪽)에도 돈다.
    let page = measure(w, h, &gray);
    if let Some(m) = &page {
        stats.rows = m.rows.len();
        stats.cells = m.rows.iter().map(|r| r.xs.len()).sum();
        stats.rms_in = m.rms;
    }

    if precise {
        if let Some((ow, oh, uv_rgb)) = uv.and_then(|uv| uv(w, h, &rgb)) {
            let (flat, rms) = precise_on(ow, oh, uv_rgb, &mut stats);
            return finish(ow, oh, flat, rms, DewarpPath::Precise, stats);
        }
    }
    // 기본(S)은 글줄이 촘촘하고 휨이 있는 쪽에만 쓴다.
    let Some(page) = page.filter(s_applies) else {
        return ChainResult::original(stats);
    };
    match flatten_with_s(w, h, &rgb, &page, &mut stats, |rms| accepted(rms, page.rms)) {
        Some((flat, rms)) => finish(w, h, flat, rms, DewarpPath::Basic, stats),
        None => ChainResult::original(stats),
    }
}

/// 곧음을 기록하고, 편 쪽을 스캔처럼 다듬어(그늘·색조·대비·선명화, `enhance`) JPEG로 묶는다.
fn finish(w: usize, h: usize, mut flat: Vec<u8>, rms: f64, path: DewarpPath, mut stats: DewarpStats) -> ChainResult {
    stats.rms_out = rms;
    crate::enhance::enhance(w, h, &mut flat);
    ChainResult {
        jpeg: encode_jpeg(w, h, &flat),
        stats,
        path,
    }
}

/// UVDoc이 편 그림(`uv_rgb`, `ow`×`oh`, 그물 검사 통과)으로 정밀 후보를 만든다. 모형 결과는 원본 화소를
/// 다시 놓은 것이라 내용이 사라지지 않고, 접힘·과한 늘림은 그물 검사가 이미 걸렀다. 그래서
/// 글줄 곧음으로 버리지 않는다(DocUNet 130장에서 곧음·글줄 수 잣대는 기울기·원근·바닥 무늬에
/// 속아 잘 편 결과만 버렸다). 휨이 남았고 글줄이 촘촘하면 그 위에 S를 얹고, S가 통과 못 하면
/// 모형 결과를 쓴다. 측정·재배치는 모두 출력 크기(`ow`×`oh`)에서 한다.
fn precise_on(ow: usize, oh: usize, uv_rgb: Vec<u8>, stats: &mut DewarpStats) -> (Vec<u8>, f64) {
    // 돌려주는 것: (편 RGB, 출력 곧음. 잴 수 없으면 0).
    let uv_gray = rgb_to_gray(&uv_rgb);
    let after = measure_flat(ow, oh, &uv_gray);
    let Some(after) = after else {
        return (uv_rgb, 0.0);
    };
    if after.rows.len() >= MIN_ROWS && after.rms > FLAT_MAX_RMS {
        let mut s = DewarpStats::default();
        let pass = |rms: f64| accepted(rms, after.rms);
        if let Some((flat, rms)) = flatten_with_s(ow, oh, &uv_rgb, &after, &mut s, pass) {
            stats.rows_used = s.rows_used;
            stats.d_max = s.d_max;
            stats.j_min = s.j_min;
            stats.j_max = s.j_max;
            return (flat, rms);
        }
    }
    (uv_rgb, after.rms)
}

/// 통과 규칙: 출력이 입력의 절반 이하이면서 `PASS_MAX_RMS` 이하.
fn accepted(rms_out: f64, rms_in: f64) -> bool {
    rms_out <= rms_in * PASS_RATIO && rms_out <= PASS_MAX_RMS
}

/// S 입력이 쪽 자른 그림인지(네 테두리가 종이 밝기인지). 전체 사진(스툴·바닥이
/// 테두리까지 보인다)에 S를 걸면 행 맞춤이 사진 전체를 휘게 편다 — 그런 입력은
/// 원본(`None`)을 쓴다. 자른 쪽의 테두리는 종이라 밝고, 옅은 그림자·중간값
/// 바깥의 얇은 잘라 먹기 띠에는 중앙값이라 눈감는다. 어두운 방에서 찍어 종이
/// 자체가 어두운 쪽은 펴지 않고 원본을 쓴다(구부리는 것보다 낫다).
fn page_framed(w: usize, h: usize, gray: &[u8]) -> bool {
    if w == 0 || h == 0 || gray.len() != w.checked_mul(h).unwrap_or(0) {
        return false;
    }
    /// 테두리 띠 두께(px). JPEG 되울림·1px 어긋남에 눈감는다.
    const BAND: usize = 4;
    /// 이보다 어두운 테두리 중앙값은 배경이 보이는 것이다.
    const DARK: u8 = 128;
    let band = BAND.min(h).min(w).max(1);
    let median_of = |mut vs: Vec<u8>| -> u8 {
        vs.sort_unstable();
        vs[vs.len() / 2]
    };
    let (mut top, mut bottom, mut left, mut right) = (
        Vec::with_capacity(band * w),
        Vec::with_capacity(band * w),
        Vec::with_capacity(band * h),
        Vec::with_capacity(band * h),
    );
    for x in 0..w {
        for y in 0..band {
            top.push(gray[y * w + x]);
            bottom.push(gray[(h - 1 - y) * w + x]);
        }
    }
    for y in 0..h {
        for x in 0..band {
            left.push(gray[y * w + x]);
            right.push(gray[y * w + w - 1 - x]);
        }
    }
    [top, bottom, left, right].into_iter().all(|v| median_of(v) >= DARK)
}

/// S로 편다. `src`는 글줄을 잰 그림(`m`)이다. 펴 낸 뒤 곧음을 다시 재서 `pass(출력 곧음)`가
/// 참이어야 한다. (편 RGB, 출력 곧음). 문턱 실패는 `None`.
fn flatten_with_s(
    w: usize,
    h: usize,
    src: &[u8],
    m: &Measured,
    stats: &mut DewarpStats,
    pass: impl Fn(f64) -> bool,
) -> Option<(Vec<u8>, f64)> {
    // S는 쪽 자른 그림에만 건다. 전체 사진이면 사진 전체를 휘게 편다.
    if !page_framed(w, h, &rgb_to_gray(src)) {
        return None;
    }
    let fit = fit_measured(m, w, h, stats)?;
    let flat = remap_rgb(w, h, src, &fit.d);
    let (rms_out, _) = straightness_scaled(w, h, &rgb_to_gray(&flat))?;
    stats.rms_out = rms_out;
    if !pass(rms_out) {
        return None;
    }
    Some((flat, rms_out))
}

/// 글줄로 잰 쪽의 상태. 검출·맞춤은 축소 크기(`sw`×`sh`)에서 돌고, `rms`는
/// 원본 px로 되돌린 값이라 문턱(`FLAT_MAX_RMS`·`accepted`)을 그대로 쓴다.
struct Measured {
    rows: Vec<Row>,
    hmed: f64,
    /// `rms_all`(원본 px).
    rms: f64,
    /// 검출·맞춤 크기.
    sw: usize,
    sh: usize,
    /// 원본/축소 배율(`rms`·변위 되돌림). 축소 없으면 1.
    k: f64,
}

/// 맞춤·검증 크기(긴 변 ≤ `FIT_MAX_SIDE`)와 되돌림 배율. 작으면 그대로(배율 1)라
/// 작은 시험 쪽은 예전과 한 치도 안 다르게 돈다. 시험 벤치에서 옛날 길과 견주려고
/// `SCANPERF_NO_DOWNSCALE`이 있으면 축소하지 않는다(시험 빌드에서만 본다).
fn fit_size(w: usize, h: usize) -> (usize, usize, f64) {
    #[cfg(test)]
    if std::env::var("SCANPERF_NO_DOWNSCALE").is_ok() {
        return (w, h, 1.0);
    }
    let long = w.max(h);
    if long <= FIT_MAX_SIDE || long == 0 {
        return (w, h, 1.0);
    }
    let sw = ((w as u64 * FIT_MAX_SIDE as u64) / long as u64).max(1) as usize;
    let sh = ((h as u64 * FIT_MAX_SIDE as u64) / long as u64).max(1) as usize;
    (sw, sh, long as f64 / FIT_MAX_SIDE as f64)
}

/// 정수 칸 박스 평균 축소(회색). 맞춤 전 글줄 검출용이라 계단·떨림이 없다.
fn downscale_gray(w: usize, h: usize, gray: &[u8], sw: usize, sh: usize) -> Vec<u8> {
    let mut out = vec![0u8; sw * sh];
    par_rows(sh, &mut out, |base, chunk| {
        for (r, row) in chunk.chunks_mut(sw).enumerate() {
            let sy = base + r;
            let y0 = (sy * h / sh).min(h.saturating_sub(1));
            let y1 = (((sy + 1) * h / sh).max(y0 + 1)).min(h);
            for (sx, px) in row.iter_mut().enumerate() {
                let x0 = (sx * w / sw).min(w.saturating_sub(1));
                let x1 = (((sx + 1) * w / sw).max(x0 + 1)).min(w);
                let mut sum = 0u64;
                for y in y0..y1 {
                    for x in x0..x1 {
                        sum += gray[y * w + x] as u64;
                    }
                }
                *px = (sum / ((y1 - y0) * (x1 - x0)) as u64) as u8;
            }
        }
    });
    out
}

/// 입력에서 글줄을 검출·측정한다. 잴 줄이 없으면 `None`.
fn measure(w: usize, h: usize, gray: &[u8]) -> Option<Measured> {
    let (sw, sh, k) = fit_size(w, h);
    let owned;
    let g: &[u8] = if k == 1.0 {
        gray
    } else {
        owned = downscale_gray(w, h, gray, sw, sh);
        &owned
    };
    let (rows, hmed) = text_rows(sw, sh, g);
    let (rms, _) = straightness_rows(&rows)?;
    Some(Measured { rows, hmed, rms: rms * k, sw, sh, k })
}

/// S를 돌릴 수 있는 입력인지: 글줄이 촘촘하고(`MIN_ROWS`) 휨이 있다(`FLAT_MAX_RMS` 초과).
fn s_applies(m: &Measured) -> bool {
    m.rows.len() >= MIN_ROWS && m.rms > FLAT_MAX_RMS
}

/// 펴 낸 쪽의 글줄과 곧음. 잴 줄이 `OUT_MIN_ROWS`보다 적으면 `None`(검증 불가).
fn measure_flat(w: usize, h: usize, gray: &[u8]) -> Option<Measured> {
    let (sw, sh, k) = fit_size(w, h);
    let owned;
    let g: &[u8] = if k == 1.0 {
        gray
    } else {
        owned = downscale_gray(w, h, gray, sw, sh);
        &owned
    };
    let (rows, hmed) = text_rows(sw, sh, g);
    if rows.len() < OUT_MIN_ROWS {
        return None;
    }
    let (rms, _) = straightness_rows(&rows)?;
    Some(Measured { rows, hmed, rms: rms * k, sw, sh, k })
}

/// 측정한 글줄(`m`)로 변위장을 맞춘다. 변위·야코비 문턱을 어기면 `None`.
/// 맞춤은 축소 크기(`m.sw`×`m.sh`)에서 돌린다. 변위장·야코비는 균일 축소에
/// 그대로라 작은 장에서 검사하고, 다시 읽을 장만 원본 크기로 키워 ×k 한다.
fn fit_measured(m: &Measured, w: usize, h: usize, stats: &mut DewarpStats) -> Option<Fit> {
    let (c, _rms, wgt) = fit_field(&m.rows, m.hmed, m.sw, m.sh)?;
    stats.rows_used = wgt.iter().filter(|v| **v > 0.5).count();
    let small = field_image(&c, m.sw, m.sh);
    stats.d_max = small.iter().fold(0.0f32, |a, v| a.max(v.abs())) * m.k as f32;
    if stats.d_max as f64 > DMAX_FRAC * h as f64 {
        return None;
    }
    let (j_min, j_max) = jacobian_range(&small, m.sw, m.sh);
    stats.j_min = j_min;
    stats.j_max = j_max;
    if j_min < JAC_MIN as f32 || j_max > JAC_MAX as f32 {
        return None;
    }
    if m.k == 1.0 {
        return Some(Fit { d: small });
    }
    let mut d = field_image(&c, w, h);
    let k = m.k as f32;
    for v in d.iter_mut() {
        *v *= k;
    }
    Some(Fit { d })
}

/// 회색 입력에서 글줄을 검출·측정하고 변위장을 맞춘다(기본 S 한 단, 시험용).
#[cfg(test)]
fn analyze_gray(w: usize, h: usize, gray: &[u8], stats: &mut DewarpStats) -> Option<Fit> {
    let m = measure(w, h, gray)?;
    stats.rows = m.rows.len();
    stats.cells = m.rows.iter().map(|r| r.xs.len()).sum();
    stats.rms_in = m.rms;
    if !s_applies(&m) {
        return None;
    }
    // S는 쪽 자른 그림에만 건다(flatten_with_s와 같은 가드).
    if !page_framed(w, h, gray) {
        return None;
    }
    fit_measured(&m, w, h, stats)
}

/// 회색 그림 전체 파이프라인(시험용).
#[cfg(test)]
pub(crate) fn dewarp_gray(w: usize, h: usize, gray: &[u8]) -> Option<(Vec<u8>, DewarpStats)> {
    let mut stats = DewarpStats::default();
    let fit = analyze_gray(w, h, gray, &mut stats)?;
    let out = remap_gray(w, h, gray, &fit.d);
    let (rms_out, _) = straightness(w, h, &out)?;
    stats.rms_out = rms_out;
    if !accepted(stats.rms_out, stats.rms_in) {
        return None;
    }
    Some((out, stats))
}

/// 맞춘 변위장(출력과 같은 크기의 f32).
struct Fit {
    d: Vec<f32>,
}

// ── JPEG 입출력 ──────────────────────────────────────────────────────────

/// JPEG → (너비, 높이, RGB). 색(3채널)·회색(1채널)만 받고 나머지는 `None`.
pub(crate) fn decode_jpeg(input: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let mut dec = jpeg_decoder::Decoder::new(Cursor::new(input));
    // 헤더만 읽어 크기 상한부터 건다. 화소를 다 푼 뒤에 검사하면 거대한 JPEG가 메모리를 먼저 채운다.
    dec.read_info().ok()?;
    let info = dec.info()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    if (w as u64) * (h as u64) > MAX_PIXELS {
        return None;
    }
    let px = dec.decode().ok()?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => px,
        jpeg_decoder::PixelFormat::L8 => {
            let mut rgb = Vec::with_capacity(px.len() * 3);
            for g in px {
                rgb.extend_from_slice(&[g, g, g]);
            }
            rgb
        }
        _ => return None,
    };
    if rgb.len() != w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    Some((w, h, rgb))
}

pub(crate) fn encode_jpeg(w: usize, h: usize, rgb: &[u8]) -> Option<Vec<u8>> {
    if rgb.len() != w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    let w16: u16 = w.try_into().ok()?;
    let h16: u16 = h.try_into().ok()?;
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, JPEG_QUALITY);
    enc.encode(rgb, w16, h16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(out)
}

/// RGB → 회색(OpenCV BGR2GRAY와 같은 BT.601).
fn rgb_to_gray(rgb: &[u8]) -> Vec<u8> {
    let n = rgb.len() / 3;
    let mut out = vec![0u8; n];
    par_rows(n, &mut out, |base, chunk| {
        for (i, g) in chunk.iter_mut().enumerate() {
            let p = &rgb[(base + i) * 3..(base + i) * 3 + 3];
            *g = ((77u32 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32 + 128) >> 8) as u8;
        }
    });
    out
}

/// `[0, rows)` 행 구간을 코어 수만큼 나눠 `f(행_시작, 그 구간)`으로 돌린다.
/// 구간이 겹치지 않아 바이트가 한 치도 안 달라진다(결정적). 행이 적으면(64 미만)
/// 그대로 돌려 스레드 값을 아낀다.
fn par_rows<T, F>(rows: usize, data: &mut [T], f: F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync,
{
    if rows == 0 || data.is_empty() {
        return;
    }
    let stride = data.len().div_ceil(rows);
    if stride == 0 {
        return;
    }
    let nt = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let nt = nt.min(rows).max(1);
    if rows < 64 || nt <= 1 {
        f(0, data);
        return;
    }
    let chunk = rows.div_ceil(nt);
    // 스레드마다 빌린 셈(`&F`)만 넘긴다: `F: Sync`라 나눠 부를 수 있다.
    let fr = &f;
    std::thread::scope(|s| {
        for (i, piece) in data.chunks_mut(chunk * stride).enumerate() {
            // 마지막 조각이 짧아도 `base + piece.len()`까지만 만진다.
            let base = i * chunk;
            s.spawn(move || fr(base, piece));
        }
    });
}

// ── 글줄 검출(`textlines.py` 포팅) ─────────────────────────────────────────

/// 글자 칸 [x0, y0, x1, y1].
type Box4 = [f32; 4];

/// 검출된 글줄 하나(칸 중심 좌표).
struct Row {
    xs: Vec<f64>,
    ys: Vec<f64>,
}

/// 적응 임계값(가우시안 블러, 블록 31, C=10, BINARY_INV).
fn adaptive_threshold(w: usize, h: usize, gray: &[u8]) -> Vec<u8> {
    let mean = gaussian_blur(w, h, gray, 5.0, 15);
    gray.iter()
        .zip(mean.iter())
        .map(|(g, m)| if (*g as f32) <= m - 10.0 { 1 } else { 0 })
        .collect()
}

/// 분리형 가우시안 블러(f32, reflect101 경계).
fn gaussian_blur(w: usize, h: usize, gray: &[u8], sigma: f32, radius: usize) -> Vec<f32> {
    let mut kernel = vec![0.0f32; 2 * radius + 1];
    for (i, k) in kernel.iter_mut().enumerate() {
        let x = i as f32 - radius as f32;
        *k = (-x * x / (2.0 * sigma * sigma)).exp();
    }
    let sum: f32 = kernel.iter().sum();
    if sum > 0.0 {
        for k in kernel.iter_mut() {
            *k /= sum;
        }
    }
    // reflect101 경계(OpenCV BORDER_DEFAULT와 같은 규칙). 그림보다
    // 반경이 클 때도 맞게 주기 2*(n-1)로 접는다.
    fn edge(idx: isize, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        let p = 2 * n as isize - 2;
        let mut r = idx % p;
        if r < 0 {
            r += p;
        }
        if r >= n as isize {
            r = p - r;
        }
        r as usize
    }
    let at = |row: isize| edge(row, h);
    let ax = |col: isize| edge(col, w);
    // 가로·세로 패스는 줄마다 독립이라 나눈다. 같은 칸의 셈 순서는 그대로다.
    let mut tmp = vec![0.0f32; w * h];
    par_rows(h, &mut tmp, |base, chunk| {
        for (r, row) in chunk.chunks_mut(w).enumerate() {
            let y = base + r;
            for (x, v) in row.iter_mut().enumerate() {
                let mut acc = 0.0f32;
                for (i, k) in kernel.iter().enumerate() {
                    let xx = ax(x as isize + i as isize - radius as isize);
                    acc += gray[y * w + xx] as f32 * k;
                }
                *v = acc;
            }
        }
    });
    let mut out = vec![0.0f32; w * h];
    par_rows(h, &mut out, |base, chunk| {
        for (r, row) in chunk.chunks_mut(w).enumerate() {
            let y = base + r;
            for (x, v) in row.iter_mut().enumerate() {
                let mut acc = 0.0f32;
                for (i, k) in kernel.iter().enumerate() {
                    let yy = at(y as isize + i as isize - radius as isize);
                    acc += tmp[yy * w + x] * k;
                }
                *v = acc;
            }
        }
    });
    out
}

/// 8연결 연결 성분 → 글자 칸. (`find_cells`의 합치기까지 포함)
fn find_cells(w: usize, h: usize, gray: &[u8]) -> Vec<Box4> {
    let bw = adaptive_threshold(w, h, gray);
    // 1차: 합집합 찾기.
    let n = w.checked_mul(h).unwrap_or(0);
    if n == 0 || bw.iter().all(|v| *v == 0) {
        return Vec::new();
    }
    let mut labels = vec![0u32; n];
    let mut parent = vec![0u32; 1];
    let mut next = 1u32;
    for y in 0..h {
        for x in 0..w {
            if bw[y * w + x] == 0 {
                continue;
            }
            let mut best = 0u32;
            // 8연결: 왼쪽 위·위·오른쪽 위·왼쪽.
            if x > 0 && bw[y * w + x - 1] != 0 {
                best = labels[y * w + x - 1];
            }
            if y > 0 {
                for dx in -1isize..=1 {
                    let xx = x as isize + dx;
                    if xx >= 0 && xx < w as isize && bw[(y - 1) * w + xx as usize] != 0 {
                        let l = labels[(y - 1) * w + xx as usize];
                        best = if best == 0 { l } else { best.min(l) };
                    }
                }
            }
            if best == 0 {
                parent.push(next);
                labels[y * w + x] = next;
                next += 1;
            } else {
                labels[y * w + x] = best;
                // 이웃 라벨들을 합친다.
                let mut neigh = [0u32; 4];
                let mut m = 0;
                if x > 0 && bw[y * w + x - 1] != 0 {
                    neigh[m] = labels[y * w + x - 1];
                    m += 1;
                }
                if y > 0 {
                    for dx in -1isize..=1 {
                        let xx = x as isize + dx;
                        if xx >= 0 && xx < w as isize && bw[(y - 1) * w + xx as usize] != 0 {
                            neigh[m] = labels[(y - 1) * w + xx as usize];
                            m += 1;
                        }
                    }
                }
                for l in neigh.into_iter().take(m) {
                    union_labels(&mut parent, best, l);
                }
            }
        }
    }
    // 2차: 라벨 다지기 + 통계.
    let mut remap = vec![0u32; next as usize];
    let mut count = 0u32;
    #[derive(Clone, Default)]
    struct Stat {
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
        area: u64,
    }
    let mut stats: Vec<Stat> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let l = labels[y * w + x];
            if l == 0 {
                continue;
            }
            let r = find_root(&mut parent, l);
            if remap[r as usize] == 0 {
                count += 1;
                remap[r as usize] = count;
                stats.push(Stat { x0: x, y0: y, x1: x, y1: y, area: 0 });
            }
            let s = &mut stats[remap[r as usize] as usize - 1];
            s.x0 = s.x0.min(x);
            s.y0 = s.y0.min(y);
            s.x1 = s.x1.max(x);
            s.y1 = s.y1.max(y);
            s.area += 1;
        }
    }
    let wf = w as f32;
    let hf = h as f32;
    let mut boxes: Vec<Box4> = stats
        .into_iter()
        .filter(|s| {
            let bw_ = (s.x1 - s.x0 + 1) as f32;
            let bh_ = (s.y1 - s.y0 + 1) as f32;
            s.area >= 6
                && bw_ >= 2.0
                && bh_ >= 4.0
                && bw_ <= 0.08 * wf
                && bh_ <= 0.08 * hf
                && bw_.max(bh_) <= 8.0 * bw_.min(bh_)
        })
        .map(|s| [s.x0 as f32, s.y0 as f32, (s.x1 + 1) as f32, (s.y1 + 1) as f32])
        .collect();
    if boxes.is_empty() {
        return boxes;
    }
    // 세로로 포개진 성분 합치기(x0 순, 앞뒤 40개).
    boxes.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    let m = boxes.len();
    let mut mparent: Vec<usize> = (0..m).collect();
    for i in 0..m {
        for jj in (i + 1)..m.min(i + 40) {
            let ox = boxes[i][2].min(boxes[jj][2]) - boxes[i][0].max(boxes[jj][0]);
            let gap = (boxes[i][1] - boxes[jj][3]).max(boxes[jj][1] - boxes[i][3]);
            let wi = boxes[i][2] - boxes[i][0];
            let wj = boxes[jj][2] - boxes[jj][0];
            if ox >= 0.5 * wi.min(wj) && gap <= 2.0 {
                let (a, b) = (find_usize(&mut mparent, i), find_usize(&mut mparent, jj));
                if a != b {
                    mparent[a] = b;
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); m];
    for i in 0..m {
        let r = find_usize(&mut mparent, i);
        groups[r].push(i);
    }
    groups
        .into_iter()
        .filter(|g| !g.is_empty())
        .map(|g| {
            let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
            for i in g {
                b[0] = b[0].min(boxes[i][0]);
                b[1] = b[1].min(boxes[i][1]);
                b[2] = b[2].max(boxes[i][2]);
                b[3] = b[3].max(boxes[i][3]);
            }
            b
        })
        .collect()
}

fn find_root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

fn union_labels(parent: &mut [u32], a: u32, b: u32) {
    let (ra, rb) = (find_root(parent, a), find_root(parent, b));
    if ra != rb {
        if ra < rb {
            parent[rb as usize] = ra;
        } else {
            parent[ra as usize] = rb;
        }
    }
}

fn find_usize(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// 표준 글자 높이와 그 범위에 드는 칸 번호.
fn text_cells(boxes: &[Box4]) -> (f64, Vec<usize>) {
    if boxes.is_empty() {
        return (10.0, Vec::new());
    }
    let mut hs: Vec<f32> = boxes.iter().map(|b| b[3] - b[1]).collect();
    hs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let in_range: Vec<f32> = hs.iter().copied().filter(|v| *v >= 5.0 && *v <= 80.0).collect();
    let hmed = if in_range.is_empty() {
        10.0
    } else {
        in_range[in_range.len() / 2] as f64
    };
    let idx: Vec<usize> = boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            let hh = (b[3] - b[1]) as f64;
            let ww = (b[2] - b[0]) as f64;
            hh >= 0.4 * hmed && hh <= 2.2 * hmed && ww <= 4.0 * hmed
        })
        .map(|(i, _)| i)
        .collect();
    (hmed, idx)
}

/// 칸들을 글줄 조각으로 잇는다(국소 기울기 추적).
fn chain(boxes: &[Box4], idx: &[usize], hmed: f64, min_cells: usize) -> Vec<Vec<usize>> {
    if idx.len() < min_cells {
        return Vec::new();
    }
    let cx = |i: usize| ((boxes[i][0] + boxes[i][2]) / 2.0) as f64;
    let cy = |i: usize| ((boxes[i][1] + boxes[i][3]) / 2.0) as f64;
    let hh = |i: usize| ((boxes[i][3] - boxes[i][1]).max(0.0)) as f64;
    let ww = |i: usize| ((boxes[i][2] - boxes[i][0]).max(0.0)) as f64;
    let gap_max = 2.5 * hmed;
    let mut order: Vec<usize> = idx.to_vec();
    order.sort_by(|a, b| cx(*a).partial_cmp(&cx(*b)).unwrap_or(std::cmp::Ordering::Equal));
    let slope_of = |seg: &[usize], cx: &dyn Fn(usize) -> f64, cy: &dyn Fn(usize) -> f64| -> f64 {
        if seg.len() >= 2 {
            let (a, b) = (seg[seg.len() - 2], seg[seg.len() - 1]);
            if cx(b) > cx(a) {
                return ((cy(b) - cy(a)) / (cx(b) - cx(a))).clamp(-1.5, 1.5);
            }
        }
        0.0
    };
    let mut done: Vec<Vec<usize>> = Vec::new();
    let mut active: Vec<Vec<usize>> = Vec::new();
    for i in order {
        // 끝난 조각은 치운다.
        let mut k = 0;
        while k < active.len() {
            let j = *active[k].last().unwrap();
            if (boxes[j][2] as f64) + gap_max < boxes[i][0] as f64 {
                done.push(active.remove(k));
            } else {
                k += 1;
            }
        }
        let mut best: Option<usize> = None;
        let mut best_score = f64::INFINITY;
        for (k, seg) in active.iter().enumerate() {
            let j = *seg.last().unwrap();
            let gap = boxes[i][0] as f64 - boxes[j][2] as f64;
            if gap > gap_max || gap < -0.5 * ww(i).min(ww(j)) {
                continue;
            }
            let slope = slope_of(seg, &cx, &cy);
            let d = (cy(i) - (cy(j) + slope * (cx(i) - cx(j)))).abs();
            if d <= 0.6 * hh(i).min(hh(j)) {
                let score = d + 0.3 * gap.max(0.0);
                if score < best_score {
                    best_score = score;
                    best = Some(k);
                }
            }
        }
        if let Some(k) = best {
            active[k].push(i);
        } else {
            active.push(vec![i]);
        }
    }
    done.into_iter()
        .chain(active)
        .filter(|s| s.len() >= min_cells)
        .collect()
}

/// 최소제곱 직선 (기울기, 절편). 이상치는 빼지 않는다.
fn fit_line(xs: &[f64], ys: &[f64]) -> (f64, f64) {
    let n = xs.len() as f64;
    if n == 0.0 {
        return (0.0, 0.0);
    }
    let (sx, sy): (f64, f64) = (xs.iter().sum(), ys.iter().sum());
    let (sxx, sxy): (f64, f64) = xs
        .iter()
        .zip(ys.iter())
        .map(|(x, y)| (x * x, x * y))
        .fold((0.0, 0.0), |(a, b), (c, d)| (a + c, b + d));
    let denom = n * sxx - sx * sx;
    if denom.abs() < 1e-12 {
        return (0.0, sy / n);
    }
    let slope = (n * sxy - sx * sy) / denom;
    (slope, (sy - slope * sx) / n)
}

/// 같은 줄의 조각들을 잇는다(서로 가장 잘 맞는 상대일 때만).
fn link_rows(boxes: &[Box4], segs: Vec<Vec<usize>>, hmed: f64) -> Vec<Vec<usize>> {
    let n = segs.len();
    if n == 0 {
        return Vec::new();
    }
    let cx = |i: usize| ((boxes[i][0] + boxes[i][2]) / 2.0) as f64;
    let cy = |i: usize| ((boxes[i][1] + boxes[i][3]) / 2.0) as f64;
    let hh = |i: usize| ((boxes[i][3] - boxes[i][1]).max(0.0)) as f64;
    // (x_first, y_first, x_last, y_last, slope_tail, slope_head, med_h)
    let mut info: Vec<(f64, f64, f64, f64, f64, f64, f64)> = Vec::with_capacity(n);
    let mut sorted: Vec<Vec<usize>> = Vec::with_capacity(n);
    for s in &segs {
        let mut o = s.clone();
        o.sort_by(|a, b| cx(*a).partial_cmp(&cx(*b)).unwrap_or(std::cmp::Ordering::Equal));
        let head = &o[..o.len().min(4)];
        let tail = &o[o.len().saturating_sub(4)..];
        let tail_xs: Vec<f64> = tail.iter().map(|i| cx(*i)).collect();
        let tail_ys: Vec<f64> = tail.iter().map(|i| cy(*i)).collect();
        let head_xs: Vec<f64> = head.iter().map(|i| cx(*i)).collect();
        let head_ys: Vec<f64> = head.iter().map(|i| cy(*i)).collect();
        let st = fit_line(&tail_xs, &tail_ys).0.clamp(-1.5, 1.5);
        let sh = fit_line(&head_xs, &head_ys).0.clamp(-1.5, 1.5);
        let mut hs: Vec<f64> = s.iter().map(|i| hh(*i)).collect();
        hs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        info.push((cx(o[0]), cy(o[0]), cx(o[o.len() - 1]), cy(o[o.len() - 1]), st, sh, hs[hs.len() / 2]));
        sorted.push(o);
    }
    let mut best_r: Vec<Option<(usize, f64)>> = vec![None; n];
    let mut best_l: Vec<Option<(usize, f64)>> = vec![None; n];
    for a in 0..n {
        for b in 0..n {
            if a == b {
                continue;
            }
            let gap = info[b].0 - info[a].2;
            if gap <= 0.0 || gap > 40.0 * hmed {
                continue;
            }
            let d = ((info[a].3 + info[a].4 * gap / 2.0) - (info[b].1 - info[b].5 * gap / 2.0)).abs();
            if d > (0.9 * hmed).max(info[a].6.min(info[b].6)).max(0.06 * gap) {
                continue;
            }
            if best_r[a].is_none_or(|(_, old)| d < old) {
                best_r[a] = Some((b, d));
            }
            if best_l[b].is_none_or(|(_, old)| d < old) {
                best_l[b] = Some((a, d));
            }
        }
    }
    let mut parent: Vec<usize> = (0..n).collect();
    for (a, rb) in best_r.iter().enumerate() {
        if let Some((b, _)) = rb {
            if best_l[*b].is_some_and(|(x, _)| x == a) {
                let (pa, pb) = (find_usize(&mut parent, a), find_usize(&mut parent, *b));
                if pa != pb {
                    parent[pa] = pb;
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let r = find_usize(&mut parent, i);
        groups[r].push(i);
    }
    groups
        .into_iter()
        .filter(|g| !g.is_empty())
        .map(|g| {
            let mut out = Vec::new();
            for i in g {
                out.extend_from_slice(&sorted[i]);
            }
            out
        })
        .collect()
}

/// 글줄 검출 전체: 8칸 이상·폭이 글자 높이 10배 이상인 줄만.
/// (줄 목록, 표준 글자 높이)를 돌려준다.
fn text_rows(w: usize, h: usize, gray: &[u8]) -> (Vec<Row>, f64) {
    let boxes = find_cells(w, h, gray);
    let (hmed, idx) = text_cells(&boxes);
    let rows = link_rows(&boxes, chain(&boxes, &idx, hmed, 3), hmed);
    let mut out = Vec::new();
    for s in rows {
        if s.len() < 8 {
            continue;
        }
        let (mut xmin, mut xmax) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut xs, mut ys) = (Vec::with_capacity(s.len()), Vec::with_capacity(s.len()));
        for i in s {
            let (x, y) = (
                ((boxes[i][0] + boxes[i][2]) / 2.0) as f64,
                ((boxes[i][1] + boxes[i][3]) / 2.0) as f64,
            );
            xmin = xmin.min(x);
            xmax = xmax.max(x);
            xs.push(x);
            ys.push(y);
        }
        if xmax - xmin >= 10.0 * hmed {
            out.push(Row { xs, ys });
        }
    }
    (out, hmed)
}

/// 글줄 곧음: 가중 RMS와 중앙값. 잴 줄이 없으면 `None`.
fn straightness_rows(rows: &[Row]) -> Option<(f64, f64)> {
    let mut weighted = 0.0;
    let mut total = 0usize;
    let mut rmss = Vec::with_capacity(rows.len());
    for r in rows {
        let (slope, icept) = fit_line(&r.xs, &r.ys);
        let mse: f64 =
            r.xs.iter().zip(r.ys.iter()).map(|(x, y)| (slope * x + icept - y).powi(2)).sum::<f64>()
                / r.xs.len() as f64;
        let rms = mse.sqrt();
        weighted += r.xs.len() as f64 * mse;
        total += r.xs.len();
        rmss.push(rms);
    }
    if total == 0 || rmss.is_empty() {
        return None;
    }
    rmss.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(((weighted / total as f64).sqrt(), rmss[rmss.len() / 2]))
}

/// 회색 그림의 글줄 곧음. (`dewarp_ml`의 실제 모형 시험이 결과를 재는 데도 쓴다.)
pub(crate) fn straightness(w: usize, h: usize, gray: &[u8]) -> Option<(f64, f64)> {
    let (rows, _) = text_rows(w, h, gray);
    if rows.len() < OUT_MIN_ROWS {
        return None;
    }
    straightness_rows(&rows)
}

/// 펴 낸 그림의 곧음(검증용). 큰 그림은 축소해서 재고 원본 px로 되돌린다.
fn straightness_scaled(w: usize, h: usize, gray: &[u8]) -> Option<(f64, f64)> {
    let (sw, sh, k) = fit_size(w, h);
    if k == 1.0 {
        return straightness(w, h, gray);
    }
    let small = downscale_gray(w, h, gray, sw, sh);
    let (rows, _) = text_rows(sw, sh, &small);
    if rows.len() < OUT_MIN_ROWS {
        return None;
    }
    straightness_rows(&rows).map(|(rms, med)| (rms * k, med * k))
}

// ── B스플라인 변위장 맞춤(`dewarp_s.py` 포팅) ───────────────────────────────

/// 매듭 벡터: [0,0,0] + linspace(0,1,n+1) + [1,1,1].
fn knots(n: usize) -> Vec<f64> {
    let mut t = vec![0.0; 3];
    for i in 0..=n {
        t.push(i as f64 / n as f64);
    }
    t.extend_from_slice(&[1.0; 3]);
    t
}

/// 스팬 s에서 0이 아닌 3차 B스플라인 기저 4개(NURBS 책 A2.2).
/// 돌아오는 `n[r]` = N_{s-3+r, 3}(u).
fn bspline_nz(u: f64, t: &[f64], s: usize) -> [f64; 4] {
    let mut n = [0.0f64; 4];
    let mut left = [0.0f64; 4];
    let mut right = [0.0f64; 4];
    n[0] = 1.0;
    for j in 1..=3 {
        left[j] = u - t[s + 1 - j];
        right[j] = t[s + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom.abs() < 1e-300 { 0.0 } else { n[r] / denom };
            n[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        n[j] = saved;
    }
    n
}

/// u(0..1 클리핑됨)의 스팬. 기저 수는 `t.len() - 4`.
fn find_span(u: f64, t: &[f64]) -> usize {
    let m = t.len();
    let lo = 3usize;
    let hi = m - 5;
    if u >= t[m - 4] {
        return hi;
    }
    let mut s = hi;
    while s > lo && t[s] > u {
        s -= 1;
    }
    s
}

/// 2D 기저 행 (길이 kx*ky, ix*ky+iy 순).
fn basis_row(u: f64, v: f64, tx: &[f64], ty: &[f64], _kx: usize, ky: usize, out: &mut [f64]) {
    for v_ in out.iter_mut() {
        *v_ = 0.0;
    }
    let sx = find_span(u, tx);
    let sy = find_span(v, ty);
    let nx = bspline_nz(u, tx, sx);
    let ny = bspline_nz(v, ty, sy);
    for r in 0..4 {
        for c in 0..4 {
            out[(sx - 3 + r) * ky + (sy - 3 + c)] = nx[r] * ny[c];
        }
    }
}

/// 차분 행렬의 그람(DᵀD). `order` 1·2만 쓴다.
fn diff_gram(m: usize, order: usize) -> Vec<f64> {
    // D (행: m-order): order=1이면 [-1, 1], 2이면 [1, -2, 1].
    let (rows, taps): (usize, &[f64]) = match order {
        1 => (m - 1, &[-1.0, 1.0]),
        _ => (m - 2, &[1.0, -2.0, 1.0]),
    };
    let mut g = vec![0.0; m * m];
    for r in 0..rows {
        for (t, v) in taps.iter().enumerate() {
            for (t2, v2) in taps.iter().enumerate() {
                g[(r + t) * m + (r + t2)] += v * v2;
            }
        }
    }
    g
}

/// 정규화 행렬: λ·(둘째 차분 + MU1·첫째 차분) + 능선.
fn regularization(kx: usize, ky: usize, lam: f64, mu1: f64, ridge: f64) -> Vec<f64> {
    let k = kx * ky;
    let p2x = diff_gram(kx, 2);
    let p2y = diff_gram(ky, 2);
    let p1x = diff_gram(kx, 1);
    let p1y = diff_gram(ky, 1);
    let mut reg = vec![0.0; k * k];
    for ix in 0..kx {
        for iy in 0..ky {
            for jx in 0..kx {
                for jy in 0..ky {
                    let mut v = p2x[ix * kx + jx] * (if iy == jy { 1.0 } else { 0.0 })
                        + (if ix == jx { 1.0 } else { 0.0 }) * p2y[iy * ky + jy];
                    v += mu1
                        * (p1x[ix * kx + jx] * (if iy == jy { 1.0 } else { 0.0 })
                            + (if ix == jx { 1.0 } else { 0.0 }) * p1y[iy * ky + jy]);
                    reg[(ix * ky + iy) * k + (jx * ky + jy)] = lam * v;
                }
            }
        }
    }
    for i in 0..k {
        reg[i * k + i] += ridge;
    }
    reg
}

/// 대칭 양정치 행렬의 풀이(콜레스키). 실패하면 `None`.
fn solve_spd(a: &[f64], g: &[f64], k: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; k * k];
    for i in 0..k {
        for j in 0..=i {
            let mut s = a[i * k + j];
            for t in 0..j {
                s -= l[i * k + t] * l[j * k + t];
            }
            if i == j {
                if s <= 1e-18 {
                    return None;
                }
                l[i * k + j] = s.sqrt();
            } else {
                let d = l[j * k + j];
                if d == 0.0 || !d.is_finite() {
                    return None;
                }
                l[i * k + j] = s / d;
            }
        }
    }
    // 전진 대입.
    let mut y = vec![0.0; k];
    for i in 0..k {
        let mut s = g[i];
        for t in 0..i {
            s -= l[i * k + t] * y[t];
        }
        let d = l[i * k + i];
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        y[i] = s / d;
    }
    // 후진 대입.
    let mut c = vec![0.0; k];
    for i in (0..k).rev() {
        let mut s = y[i];
        for t in (i + 1)..k {
            s -= l[t * k + i] * c[t];
        }
        let d = l[i * k + i];
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        c[i] = s / d;
    }
    if c.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some(c)
}

/// 줄별 투영 행렬과 잔차. (PB, PBy, py, 유효 여부)
struct RowPrep {
    pb: Vec<f64>, // n*k
    n: usize,
    pby: Vec<f64>, // k
    py: Vec<f64>,  // n
}

/// B스플라인 그물(맞춤이 공유).
struct Grid<'a> {
    w: usize,
    h: usize,
    tx: &'a [f64],
    ty: &'a [f64],
    kx: usize,
    ky: usize,
}

/// 한 줄의 준비물. x가 한 점에 몰리면(특이) `None`.
fn prep_row(xs: &[f64], ys: &[f64], grid: &Grid) -> Option<RowPrep> {
    let (w, h, kx, ky) = (grid.w, grid.h, grid.kx, grid.ky);
    let n = xs.len();
    let k = kx * ky;
    let mut b = vec![0.0; n * k];
    let mut brow = vec![0.0; k];
    for (i, (x, y)) in xs.iter().zip(ys.iter()).enumerate() {
        let u = (x / (w as f64 - 1.0)).clamp(0.0, 1.0);
        let v = (y / (h as f64 - 1.0)).clamp(0.0, 1.0);
        basis_row(u, v, grid.tx, grid.ty, kx, ky, &mut brow);
        b[i * k..(i + 1) * k].copy_from_slice(&brow);
    }
    // pinv([xs 1]) (2x2 정규방정식).
    let (mut sxx, mut sx, mut sy) = (0.0, 0.0, 0.0);
    for (x, y) in xs.iter().zip(ys.iter()) {
        sxx += x * x;
        sx += x;
        sy += y;
    }
    let det = n as f64 * sxx - sx * sx;
    if det.abs() < 1e-12 {
        return None;
    }
    // pinv = inv(X'X) X': 행 [a*x+b], [c*x+d].
    let (ia, ib, ic, id) = (n as f64 / det, -sx / det, -sx / det, sxx / det);
    // q = pinv * B (2xk), r = pinv * y (2).
    let mut q = vec![0.0; 2 * k];
    let mut r = [0.0; 2];
    for i in 0..n {
        let (a, b2) = (ia * xs[i] + ib, ic * xs[i] + id);
        for j in 0..k {
            q[j] += a * b[i * k + j];
            q[k + j] += b2 * b[i * k + j];
        }
        r[0] += a * ys[i];
        r[1] += b2 * ys[i];
    }
    // PB = B - X q, PBy = PB'y, py = y - X r.
    let mut pb = vec![0.0; n * k];
    let mut pby = vec![0.0; k];
    let mut py = vec![0.0; n];
    for i in 0..n {
        py[i] = ys[i] - (xs[i] * r[0] + r[1]);
        for j in 0..k {
            let v = b[i * k + j] - (xs[i] * q[j] + q[k + j]);
            pb[i * k + j] = v;
            pby[j] += v * ys[i];
        }
    }
    Some(RowPrep { pb, n, pby, py })
}

/// 변위장 맞춤. (계수, 줄별 RMS, 줄별 무게)
/// `hmed`는 글자 검출에서 온 표준 글자 높이(로버스트 가중의 기준)다.
fn fit_field(rows: &[Row], hmed: f64, w: usize, h: usize) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    let kx = SPLINE_NX + 3;
    let ky = SPLINE_NY + 3;
    let k = kx * ky;
    let tx = knots(SPLINE_NX);
    let ty = knots(SPLINE_NY);
    let hmed = hmed.max(1.0);
    let grid = Grid { w, h, tx: &tx, ty: &ty, kx, ky };
    let mut preps: Vec<RowPrep> = Vec::new();
    for r in rows {
        if let Some(p) = prep_row(&r.xs, &r.ys, &grid) {
            preps.push(p);
        }
    }
    if preps.is_empty() {
        return None;
    }
    let reg = regularization(kx, ky, SPLINE_LAM, SPLINE_MU1, SPLINE_RIDGE);
    let mut wgt = vec![1.0; preps.len()];
    let mut c = vec![0.0; k];
    let mut rms = vec![0.0; preps.len()];
    for _ in 0..SPLINE_ITERS {
        let mut a = reg.clone();
        let mut g = vec![0.0; k];
        for (p, w) in preps.iter().zip(wgt.iter()) {
            for i in 0..p.n {
                let row = &p.pb[i * k..(i + 1) * k];
                for j in 0..k {
                    if row[j] != 0.0 {
                        for t in 0..k {
                            a[j * k + t] += w * row[j] * row[t];
                        }
                    }
                }
            }
            for (gj, pj) in g.iter_mut().zip(p.pby.iter()) {
                *gj -= w * pj;
            }
        }
        c = solve_spd(&a, &g, k)?;
        for (idx, p) in preps.iter().enumerate() {
            let mut mse = 0.0;
            for i in 0..p.n {
                let row = &p.pb[i * k..(i + 1) * k];
                let mut v = p.py[i];
                for j in 0..k {
                    v += row[j] * c[j];
                }
                mse += v * v;
            }
            rms[idx] = (mse / p.n as f64).sqrt();
        }
        for (w, r) in wgt.iter_mut().zip(rms.iter()) {
            *w = (hmed / r.max(1e-6)).powi(2).min(1.0);
        }
    }
    Some((c, rms, wgt))
}

// ── 변위장 그림과 재배치 ─────────────────────────────────────────────────────

/// 계수에서 coarse 그물(간격 `FIELD_STEP`, 중심 +step/2)을 평가하고
/// 쌍선형으로 전체 크기로 늘린다.
fn field_image(c: &[f64], w: usize, h: usize) -> Vec<f32> {
    let kx = SPLINE_NX + 3;
    let ky = SPLINE_NY + 3;
    let tx = knots(SPLINE_NX);
    let ty = knots(SPLINE_NY);
    let gw = w.div_ceil(FIELD_STEP);
    let gh = h.div_ceil(FIELD_STEP);
    let mut coarse = vec![0.0f32; gw * gh];
    // coarse 그물 평가는 줄마다 독립이라 나눈다. 스레드마다 셈 버퍼를 따로 둔다.
    par_rows(gh, &mut coarse, |base, chunk| {
        let mut brow = vec![0.0; kx * ky];
        for (r, row) in chunk.chunks_mut(gw).enumerate() {
            let gy = base + r;
            for (gx, v_) in row.iter_mut().enumerate() {
                let u = ((gx * FIELD_STEP + FIELD_STEP / 2) as f64 / (w as f64 - 1.0)).clamp(0.0, 1.0);
                let vv = ((gy * FIELD_STEP + FIELD_STEP / 2) as f64 / (h as f64 - 1.0)).clamp(0.0, 1.0);
                basis_row(u, vv, &tx, &ty, kx, ky, &mut brow);
                let mut acc = 0.0;
                for (b, cc) in brow.iter().zip(c.iter()) {
                    acc += b * cc;
                }
                *v_ = acc as f32;
            }
        }
    });
    // 전체 크기로 쌍선형 확대(cv2.resize INTER_LINEAR와 같은 자리).
    let mut d = vec![0.0f32; w * h];
    par_rows(h, &mut d, |base, chunk| {
        for (r, row) in chunk.chunks_mut(w).enumerate() {
            let y = base + r;
            // coarse 격자 위의 실수 자리.
            let fy = ((y as f32 + 0.5) * gh as f32 / h as f32 - 0.5).clamp(0.0, (gh - 1) as f32);
            let y0 = (fy as usize).min(gh - 1);
            let y1 = (y0 + 1).min(gh - 1);
            let ty_ = fy - y0 as f32;
            for (x, v_) in row.iter_mut().enumerate() {
                let fx =
                    ((x as f32 + 0.5) * gw as f32 / w as f32 - 0.5).clamp(0.0, (gw - 1) as f32);
                let x0 = (fx as usize).min(gw - 1);
                let x1 = (x0 + 1).min(gw - 1);
                let tx_ = fx - x0 as f32;
                let a = coarse[y0 * gw + x0];
                let b = coarse[y0 * gw + x1];
                let cc = coarse[y1 * gw + x0];
                let e = coarse[y1 * gw + x1];
                *v_ = a * (1.0 - tx_) * (1.0 - ty_) + b * tx_ * (1.0 - ty_)
                    + cc * (1.0 - tx_) * ty_
                    + e * tx_ * ty_;
            }
        }
    });
    d
}

/// 야코비(1 + d(d)/dy)의 최소·최대. Sobel(3x3, /8)과 같은 기울기다.
fn jacobian_range(d: &[f32], w: usize, h: usize) -> (f32, f32) {
    // Sobel y 커널 [-1,-2,-1; 0,0,0; 1,2,1]/8, 경계는 복제.
    let at = |x: isize, y: isize| -> f32 {
        let xx = x.clamp(0, w as isize - 1) as usize;
        let yy = y.clamp(0, h as isize - 1) as usize;
        d[yy * w + xx]
    };
    let mut jmin = f32::INFINITY;
    let mut jmax = f32::NEG_INFINITY;
    for y in 0..h {
        let yy = y as isize;
        for x in 0..w {
            let xx = x as isize;
            let gy = (-at(xx - 1, yy - 1) - 2.0 * at(xx, yy - 1) - at(xx + 1, yy - 1)
                + at(xx - 1, yy + 1)
                + 2.0 * at(xx, yy + 1)
                + at(xx + 1, yy + 1))
                / 8.0;
            let j = 1.0 + gy;
            jmin = jmin.min(j);
            jmax = jmax.max(j);
        }
    }
    (jmin, jmax)
}

/// 출력 칸 (x, Y)가 입력의 어디(y)에서 왔는지. 고정점 3번.
fn source_rows(d: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut y = vec![0.0f32; w * h];
    par_rows(h, &mut y, |base, chunk| {
        for (r, row) in chunk.chunks_mut(w).enumerate() {
            let yy = (base + r) as f32;
            for v in row.iter_mut() {
                *v = yy;
            }
        }
    });
    // 앞에서 다 채운 `y`를 그 자리에서 고친다: 같은 행은 같은 스레드가 만진다.
    let upd = |base: usize, chunk: &mut [f32]| {
        for (r, row) in chunk.chunks_mut(w).enumerate() {
            let yy = (base + r) as f32;
            for (x, v) in row.iter_mut().enumerate() {
                let rr = v.round().clamp(0.0, (h - 1) as f32) as usize;
                *v = yy - d[rr * w + x];
            }
        }
    };
    for _ in 0..3 {
        par_rows(h, &mut y, &upd);
    }
    y
}

/// 쌍선형 채취(경계 복제). 시험용 회색 재배치만 쓴다.
#[cfg(test)]
fn sample_bilinear(src: &[u8], w: usize, h: usize, x: f32, y: f32) -> f32 {
    // 바깥이면 가장자리 값(복제 경계).
    let xc = x.clamp(0.0, (w - 1) as f32);
    let yc = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (xc.floor() as usize, yc.floor() as usize);
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let (fx, fy) = (xc - x0 as f32, yc - y0 as f32);
    let a = src[y0 * w + x0] as f32;
    let b = src[y0 * w + x1] as f32;
    let cc = src[y1 * w + x0] as f32;
    let e = src[y1 * w + x1] as f32;
    a * (1.0 - fx) * (1.0 - fy) + b * fx * (1.0 - fy) + cc * (1.0 - fx) * fy + e * fx * fy
}

/// 회색 재배치. 출력 크기는 입력과 같다(시험용).
#[cfg(test)]
fn remap_gray(w: usize, h: usize, gray: &[u8], d: &[f32]) -> Vec<u8> {
    let ymap = source_rows(d, w, h);
    let mut out = vec![0u8; w * h];
    for yy in 0..h {
        for x in 0..w {
            out[yy * w + x] = sample_bilinear(gray, w, h, x as f32, ymap[yy * w + x]).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// 컬러 재배치. 같은 변위장으로 R·G·B를 각각 읽는다. 옮긴 자리가 그림 위·아래를
/// 0.5px 넘게 벗어난 칸은 가장자리 행 복제(열마다 색이 달라 세로 줄무늬가 된다, DocUNet
/// 56_2·62_2) 대신 그쪽 가장자리 띠의 중앙값 색 하나로 채운다.
/// 한 번에 섞어 읽는다(채널 평면을 따로 뽑지 않는다): `ymap`을 세 번 다시 읽던 것을
/// 한 번으로 줄여 캐시를 살린다. 채널별 셈 순서는 `sample_bilinear`과 같아 바이트가 같다.
fn remap_rgb(w: usize, h: usize, rgb: &[u8], d: &[f32]) -> Vec<u8> {
    let ymap = source_rows(d, w, h);
    let top = edge_band_median(w, h, rgb, true);
    let bottom = edge_band_median(w, h, rgb, false);
    let ymax = (h - 1) as f32;
    let mut out = vec![0u8; w * h * 3];
    // 줄마다 독립이라 나눈다. 같은 칸의 셈 순서는 그대로라 바이트가 같다.
    par_rows(h, &mut out, |base, chunk| {
        for (r, orow) in chunk.chunks_mut(w * 3).enumerate() {
            let yy = base + r;
            for (x, opx) in orow.chunks_exact_mut(3).enumerate() {
                let sy = ymap[yy * w + x];
                if sy < -0.5 {
                    opx.copy_from_slice(&top);
                    continue;
                }
                if sy > ymax + 0.5 {
                    opx.copy_from_slice(&bottom);
                    continue;
                }
                let yc = sy.clamp(0.0, ymax);
                let y0 = yc.floor() as usize;
                let y1 = (y0 + 1).min(h - 1);
                let fy = yc - y0 as f32;
                let xf = x as f32;
                let x0 = xf.floor() as usize;
                let x1 = (x0 + 1).min(w - 1);
                let fx = xf - x0 as f32;
                let r0 = (y0 * w + x0) * 3;
                let r1 = (y0 * w + x1) * 3;
                let r2 = (y1 * w + x0) * 3;
                let r3 = (y1 * w + x1) * 3;
                for c in 0..3 {
                    let a = rgb[r0 + c] as f32;
                    let b = rgb[r1 + c] as f32;
                    let cc = rgb[r2 + c] as f32;
                    let e = rgb[r3 + c] as f32;
                    opx[c] = (a * (1.0 - fx) * (1.0 - fy) + b * fx * (1.0 - fy)
                        + cc * (1.0 - fx) * fy
                        + e * fx * fy)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    });
    out
}

/// 위(`top`) 또는 아래 가장자리 띠(높이의 2%, 최소 1행)의 채널별 중앙값.
fn edge_band_median(w: usize, h: usize, rgb: &[u8], top: bool) -> [u8; 3] {
    let band = (h / 50).max(1).min(h);
    let rows = if top { 0..band } else { h - band..h };
    let mut hist = [[0u32; 256]; 3];
    for y in rows {
        for x in 0..w {
            let i = (y * w + x) * 3;
            for c in 0..3 {
                hist[c][rgb[i + c] as usize] += 1;
            }
        }
    }
    let half = (band * w).div_ceil(2) as u32;
    hist.map(|hc| {
        let mut acc = 0u32;
        hc.iter().position(|&n| {
            acc += n;
            acc >= half
        })
        .unwrap_or(255) as u8
    })
}

/// 합성 글줄 쪽(회색): 흰 바탕에 검은 단어 막대(글꼴 없음). 저장소에는 합성 문서만 둔다.
/// `warp_amp=0`이면 평면, 크면 세로 휨. `dewarp_ml`의 실제 모형 시험이 쓰므로 모듈 쪽에 둔다.
#[cfg(test)]
pub(crate) fn synth_page(w: usize, h: usize, rows: usize, warp_amp: f64) -> Vec<u8> {
    let mut flat = vec![255u8; w * h];
    // 글줄 자리.
    let top = (h as f64 * 0.08) as usize;
    let bottom = (h as f64 * 0.94) as usize;
    let pitch = (bottom - top) / rows.max(1);
    let bar_h = pitch * 3 / 10 + 2;
    for r in 0..rows {
        let y0 = top + r * pitch + pitch / 4;
        let mut x = (w as f64 * 0.08) as usize;
        let mut k = 0usize;
        while x < (w as f64 * 0.90) as usize {
            // 단어 막대 너비·틈을 바꿔 글자처럼 보이게 한다.
            // 작은 시험 쪽에서도 줄에 칸 8개가 들게 촘촘히 둔다.
            let bw = 6 + (r * 37 + k * 53) % 9;
            for yy in y0..(y0 + bar_h).min(h) {
                for xx in x..(x + bw).min(w) {
                    flat[yy * w + xx] = 0;
                }
            }
            x += bw + 3 + (r * 11 + k * 29) % 6;
            k += 1;
        }
    }
    if warp_amp == 0.0 {
        return flat;
    }
    // 매끈한 세로 변위로 휘게 한다: curved(x, Y) = flat(x, Y - d).
    let mut out = vec![255u8; w * h];
    for yy in 0..h {
        for x in 0..w {
            let u = x as f64 / (w - 1).max(1) as f64;
            let v = yy as f64 / (h - 1).max(1) as f64;
            let d = warp_amp * (2.0 * std::f64::consts::PI * (u + 0.1)).sin() * (0.5 + 0.5 * v);
            let sy = (yy as f64 - d).round().clamp(0.0, (h - 1) as f64) as usize;
            out[yy * w + x] = flat[sy * w + x];
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn oversized_jpeg_is_refused() {
        let rgb = vec![200u8; 5000 * 2 * 3];
        let jpeg = encode_jpeg(5000, 2, &rgb).expect("encode");
        assert!(decode_jpeg(&jpeg).is_none(), "긴 변 상한(4096)을 넘으면 거절");
        let ok = encode_jpeg(40, 30, &vec![200u8; 40 * 30 * 3]).unwrap();
        assert!(decode_jpeg(&ok).is_some());
    }
    use super::*;
    use std::cell::Cell;
    use std::time::Instant;

    /// 줄 중심선의 rms(시험 쪽 직선 잔차).
    fn centerline_rms(w: usize, h: usize, gray: &[u8]) -> Option<f64> {
        straightness(w, h, gray).map(|(r, _)| r)
    }

    #[test]
    fn curved_page_flattens() {
        let (w, h) = (384, 512);
        let curved = synth_page(w, h, 14, 16.0);
        let rms_in = centerline_rms(w, h, &curved).expect("입력에서 줄이 보여야 한다");
        assert!(rms_in > FLAT_MAX_RMS, "휨이 있어야 한다: {rms_in}");
        let (out, stats) = dewarp_gray(w, h, &curved).expect("휜 쪽은 펴야 한다");
        assert_eq!(out.len(), w * h, "출력 크기는 입력과 같다");
        assert!(stats.rms_out <= stats.rms_in * PASS_RATIO, "절반 이하로 줄어야 한다");
        assert!(stats.rms_out <= PASS_MAX_RMS, "통과선 아래여야 한다");
    }

    #[test]
    fn flat_page_returns_none() {
        let (w, h) = (384, 512);
        let flat = synth_page(w, h, 14, 0.0);
        assert!(dewarp_gray(w, h, &flat).is_none(), "평면 쪽은 원본(None)");
    }

    #[test]
    fn few_lines_returns_none() {
        let (w, h) = (384, 512);
        let few = synth_page(w, h, 3, 16.0);
        assert!(dewarp_gray(w, h, &few).is_none(), "줄이 드문 쪽은 원본(None)");
    }

    #[test]
    fn full_photo_with_background_is_left_alone() {
        // 쪽 정리 증상(펴기 켬이 전체 사진을 구부린다): 배경(스툴·바닥)이 테두리까지
        // 보이는 전체 사진에 S를 걸면 행 맞춤이 사진 전체를 휘게 편다. 쪽 자른
        // 그림이 아니면 원본(None)이어야 한다 — 펴기 입력은 자른 쪽이다.
        let (pw, ph) = (288usize, 384usize);
        let page = synth_page(pw, ph, 14, 16.0);
        let (w, h) = (384usize, 512usize);
        let mut gray = vec![70u8; w * h];
        // 배경 얼룩(스툴 천 느낌의 규칙 무늬 + 잡음).
        for y in 0..h {
            for x in 0..w {
                let weave = ((x * 7 + y * 13) % 23) as u8;
                gray[y * w + x] = gray[y * w + x].saturating_add(weave);
            }
        }
        let (ox, oy) = ((w - pw) / 2, (h - ph) / 2);
        for y in 0..ph {
            for x in 0..pw {
                gray[(oy + y) * w + ox + x] = page[y * pw + x];
            }
        }
        assert!(dewarp_gray(w, h, &gray).is_none(), "전체 사진에 S를 걸면 원본이어야 한다");
        let jpeg = encode_jpeg(w, h, &rgb_of(&gray)).expect("인코딩");
        assert_eq!(dewarp_chain(&jpeg, false, None).path, DewarpPath::Original);
    }

    #[test]
    fn cropped_page_with_shadowed_border_still_flattens() {
        // 자른 쪽의 테두리에 옅은 그림자(160)가 둘러도 쪽 자른 그림으로 보고 펴야 한다.
        // 가드 문턱(DARK)보다 밝은 그림자는 넘긴다.
        let (w, h) = (384usize, 512usize);
        let mut page = synth_page(w, h, 14, 16.0);
        for y in 0..h {
            for x in 0..w {
                if x < 6 || y < 6 || x + 6 >= w || y + 6 >= h {
                    page[y * w + x] = page[y * w + x].min(160);
                }
            }
        }
        let (out, stats) = dewarp_gray(w, h, &page).expect("그림자 테두리 쪽도 펴야 한다");
        assert_eq!(out.len(), w * h);
        assert!(stats.rms_out <= stats.rms_in * PASS_RATIO, "절반 이하로 줄어야 한다");
    }

    #[test]
    fn tiny_blank_odd_sizes_never_panic() {
        // 빈 쪽.
        assert!(dewarp_gray(64, 64, &vec![255u8; 64 * 64]).is_none());
        assert!(dewarp_gray(64, 64, &vec![0u8; 64 * 64]).is_none());
        // 아주 작거나 홀수 크기.
        for (w, h) in [(8, 8), (7, 13), (1, 64), (64, 1), (33, 47), (2, 2)] {
            let gray = synth_page(w, h, 14, 0.0);
            let _ = dewarp_gray(w, h, &gray);
            let _ = straightness(w, h, &gray);
        }
        // 깨진 JPEG은 None(패닉 없음).
        assert!(dewarp_jpeg(&[]).is_none());
        assert!(dewarp_jpeg(&[0xff, 0xd8, 0x00]).is_none());
        assert!(dewarp_jpeg(b"not a jpeg at all....................").is_none());
    }

    #[test]
    fn jpeg_roundtrip_keeps_size() {
        // debug 빌드에서도 빨리 끝나게 작은 쪽으로 돈다.
        let (w, h) = (288, 384);
        let curved = synth_page(w, h, 14, 16.0);
        let rgb: Vec<u8> = curved.iter().flat_map(|g| [*g, *g, *g]).collect();
        let jpeg = encode_jpeg(w, h, &rgb).expect("인코딩");
        let (dw, dh, back) = decode_jpeg(&jpeg).expect("디코딩");
        assert_eq!((dw, dh), (w, h));
        assert_eq!(back.len(), w * h * 3);
        let flat = dewarp_jpeg(&jpeg).expect("휜 쪽 JPEG은 펴야 한다");
        let (_, _, rgb_out) = decode_jpeg(&flat).expect("출력도 JPEG");
        assert_eq!((dw, dh), (w, h));
        let _ = rgb_out;
    }

    #[test]
    fn basis_partitions_unity() {
        // 기저 합이 1(분할 통일)인지 본다.
        let tx = knots(12);
        let ty = knots(8);
        let (kx, ky) = (15, 11);
        let mut row = vec![0.0; kx * ky];
        for i in 0..=20 {
            let u = i as f64 / 20.0;
            for j in 0..=20 {
                let v = j as f64 / 20.0;
                basis_row(u, v, &tx, &ty, kx, ky, &mut row);
                let s: f64 = row.iter().sum();
                assert!((s - 1.0).abs() < 1e-9, "u={u} v={v} sum={s}");
            }
        }
    }

    #[test]
    fn line_fit_is_exact_on_straight() {
        let xs: Vec<f64> = (0..20).map(|i| i as f64 * 5.0).collect();
        let ys: Vec<f64> = xs.iter().map(|x| 2.0 * x + 7.0).collect();
        let (slope, icept) = fit_line(&xs, &ys);
        assert!((slope - 2.0).abs() < 1e-9);
        assert!((icept - 7.0).abs() < 1e-9);
    }

    // ── 정밀 → 기본 → 원본 사슬. 정밀 단계는 가짜(모형 없음), 뒤의 검사는 진짜다. ──

    /// 합성 쪽(회색)을 RGB로 감싼다.
    fn rgb_of(gray: &[u8]) -> Vec<u8> {
        gray.iter().flat_map(|g| [*g, *g, *g]).collect()
    }

    /// 휨 `amp`인 합성 쪽의 JPEG.
    fn jpeg_of(w: usize, h: usize, amp: f64) -> Vec<u8> {
        encode_jpeg(w, h, &rgb_of(&synth_page(w, h, 14, amp))).expect("인코딩")
    }

    /// 늘 같은 그림을 주는 가짜 정밀 단계(출력 크기는 입력과 같다).
    fn fake_stage(flat: Vec<u8>) -> impl Fn(usize, usize, &[u8]) -> Option<(usize, usize, Vec<u8>)> {
        move |w, h, _| Some((w, h, flat.clone()))
    }

    /// JPEG 결과를 다시 재서 곧음(`rms_all`)을 돌려준다.
    fn straightness_of_jpeg(jpeg: &[u8]) -> f64 {
        let (w, h, rgb) = decode_jpeg(jpeg).expect("출력 JPEG");
        centerline_rms(w, h, &rgb_to_gray(&rgb)).expect("출력에서 줄이 보여야 한다")
    }

    #[test]
    fn chain_without_precise_is_basic() {
        let (w, h) = (288, 384);
        let jpeg = jpeg_of(w, h, 16.0);
        let basic = dewarp_chain(&jpeg, false, None);
        assert_eq!(basic.path, DewarpPath::Basic);
        assert_eq!(dewarp_jpeg(&jpeg), basic.jpeg, "dewarp_jpeg는 기본만 도는 사슬이다");
        let no_model = dewarp_chain(&jpeg, true, None);
        assert_eq!(no_model.path, DewarpPath::Basic, "모델이 없으면 기본으로 내려간다");
        assert_eq!(no_model.jpeg, basic.jpeg);
        fn refuse(_: usize, _: usize, _: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
            None
        }
        let failed = dewarp_chain(&jpeg, true, Some(&refuse));
        assert_eq!(failed.path, DewarpPath::Basic, "정밀 단계가 못 하면 기본으로 내려간다");
        assert_eq!(failed.jpeg, basic.jpeg);
    }

    #[test]
    fn chain_takes_flat_precise_output_as_is() {
        // 정밀 단계가 완벽히 편 그림을 주면 S를 얹지 않고 그대로 쓴다.
        let (w, h) = (288, 384);
        let jpeg = jpeg_of(w, h, 16.0);
        let stage = fake_stage(rgb_of(&synth_page(w, h, 14, 0.0)));
        let r = dewarp_chain(&jpeg, true, Some(&stage));
        assert_eq!(r.path, DewarpPath::Precise);
        assert_eq!(r.stats.rows_used, 0, "이미 곧으면 S를 얹지 않는다");
        let rms = straightness_of_jpeg(r.jpeg.as_ref().expect("정밀 결과"));
        assert!(rms <= PASS_MAX_RMS && rms <= r.stats.rms_in * PASS_RATIO, "입력 {} → {rms}", r.stats.rms_in);
    }

    #[test]
    fn chain_stacks_s_on_partly_flattened_precise_output() {
        // 정밀 단계가 절반만 편 그림을 주면(통과선에는 못 미치고 S 문턱에는 든다) 그 위에
        // S가 나머지를 편다.
        let (w, h) = (288, 384);
        let jpeg = jpeg_of(w, h, 16.0);
        let half = rgb_of(&synth_page(w, h, 14, 9.0));
        let half_rms = centerline_rms(w, h, &rgb_to_gray(&half)).expect("절반 쪽 곧음");
        let stage = fake_stage(half);
        let r = dewarp_chain(&jpeg, true, Some(&stage));
        assert_eq!(r.path, DewarpPath::Precise);
        assert!(r.stats.rows_used > 0, "S가 돌았어야 한다");
        let rms = straightness_of_jpeg(r.jpeg.as_ref().expect("정밀 결과"));
        assert!(
            rms <= PASS_MAX_RMS && rms <= r.stats.rms_in * PASS_RATIO,
            "입력 {} → 절반 {half_rms} → {rms}",
            r.stats.rms_in
        );
        assert!(rms < half_rms, "S를 얹은 결과는 정밀 결과({half_rms})보다 곧아야 한다: {rms}");
    }

    #[test]
    fn chain_trusts_precise_output_that_passed_grid_checks() {
        // 그물 검사를 통과한 모형 결과는 곧음 수치가 나빠 보여도 쓴다(실제 사진에서 곧음 잣대는
        // 기울기·원근에 속는다).
        let (w, h) = (288, 384);
        let jpeg = jpeg_of(w, h, 16.0);
        let worse = fake_stage(rgb_of(&synth_page(w, h, 14, 30.0)));
        assert_eq!(dewarp_chain(&jpeg, true, Some(&worse)).path, DewarpPath::Precise);
        let flat = jpeg_of(w, h, 0.0);
        let bent = fake_stage(rgb_of(&synth_page(w, h, 14, 3.0)));
        assert_eq!(
            dewarp_chain(&flat, true, Some(&bent)).path,
            DewarpPath::Precise,
            "곧아 보이는 쪽도 정밀을 고르면 모형 결과"
        );
        assert_eq!(
            dewarp_chain(&flat, false, None).path,
            DewarpPath::Original,
            "곧은 쪽은 기본이 건너뛴다"
        );
    }

    #[test]
    fn chain_uses_precise_on_pages_without_text_rows() {
        // 글줄을 잴 수 없는 쪽(사진·빈 종이)도 정밀은 모형 결과를 쓴다. 기본은 원본이다.
        let (w, h) = (288, 384);
        let plain = encode_jpeg(w, h, &vec![200u8; w * h * 3]).expect("인코딩");
        assert_eq!(dewarp_chain(&plain, false, None).path, DewarpPath::Original);
        let stage = fake_stage(vec![210u8; w * h * 3]);
        let r = dewarp_chain(&plain, true, Some(&stage));
        assert_eq!(r.path, DewarpPath::Precise);
    }

    #[test]
    fn chain_runs_precise_on_pages_s_skips() {
        // 기본(S)이 건너뛰는 쪽(글줄이 드문 쪽)도 정밀 모드에서는 모형을 부른다. 정밀 결과가
        // 통과 규칙을 채우면 그것을 쓴다. 줄 수는 S 문턱(MIN_ROWS)보다 적되 글줄로 잴 수
        // 있어야 한다(너무 드물면 글줄 자체가 안 잡혀 어떤 방법도 검증할 수 없다).
        let (w, h) = (288, 384);
        let few = encode_jpeg(w, h, &rgb_of(&synth_page(w, h, 5, 16.0))).expect("인코딩");
        assert_eq!(dewarp_chain(&few, false, None).path, DewarpPath::Original, "줄이 드문 쪽은 기본이 건너뛴다");
        let calls = Cell::new(0usize);
        let stage = |w: usize, h: usize, _rgb: &[u8]| -> Option<(usize, usize, Vec<u8>)> {
            calls.set(calls.get() + 1);
            Some((w, h, rgb_of(&synth_page(w, h, 5, 0.0))))
        };
        let r = dewarp_chain(&few, true, Some(&stage));
        assert_eq!(calls.get(), 1);
        assert_eq!(r.path, DewarpPath::Precise);
        assert_eq!(r.stats.rows_used, 0, "글줄이 드문 결과에는 S를 얹지 않는다");
        let rms = straightness_of_jpeg(r.jpeg.as_ref().expect("정밀 결과"));
        assert!(rms <= r.stats.rms_in * PASS_RATIO, "입력 {} → {rms}", r.stats.rms_in);
    }
    /// 두 RGB 그림의 PSNR(dB). 길이·내용이 다르면 `None`.
    pub(crate) fn psnr(a: &[u8], b: &[u8]) -> Option<f64> {
        if a.len() != b.len() || a.is_empty() {
            return None;
        }
        let mse: f64 =
            a.iter().zip(b.iter()).map(|(x, y)| (*x as f64 - *y as f64).powi(2)).sum::<f64>()
                / a.len() as f64;
        if mse == 0.0 {
            return Some(f64::INFINITY);
        }
        Some(10.0 * (255.0 * 255.0 / mse).log10())
    }

    /// 실해상도 벤치: 합성 휜 쪽(12MP)을 `scan_dewarp` 기본 사슬에 그대로 넣고
    /// 단계별 시간을 잰다. 기본 `cargo test`에서는 돌지 않는다:
    /// `cargo test --lib -- --ignored bench_fullres --nocapture`.
    /// 출력 JPEG은 `/tmp/scanperf/before|after-basic.jpg`로 견주려고
    /// `SCANPERF_OUT`에 준 경로에 쓴다.
    /// 두 벤치 출력 JPEG(`SCANPERF_A`, `SCANPERF_B` 경로)의 PSNR과 글줄 곧음을 견준다.
    /// `cargo test --lib -- --ignored psnr_bench_outputs --nocapture`.
    #[test]
    #[ignore]
    fn psnr_bench_outputs() {
        let a_path = std::env::var("SCANPERF_A").expect("SCANPERF_A 경로");
        let b_path = std::env::var("SCANPERF_B").expect("SCANPERF_B 경로");
        let a_bytes = std::fs::read(&a_path).expect("A 읽기");
        let b_bytes = std::fs::read(&b_path).expect("B 읽기");
        let (aw, ah, a_rgb) = decode_jpeg(&a_bytes).expect("A 디코딩");
        let (bw, bh, b_rgb) = decode_jpeg(&b_bytes).expect("B 디코딩");
        eprintln!("psnr sizes: A={aw}x{ah} {}B B={bw}x{bh} {}B", a_bytes.len(), b_bytes.len());
        assert_eq!((aw, ah), (bw, bh), "크기가 같아야 견준다");
        let v = psnr(&a_rgb, &b_rgb).expect("PSNR");
        eprintln!("psnr RGB={v:.2}dB");
        for (name, rgb) in [("A", &a_rgb), ("B", &b_rgb)] {
            let g = rgb_to_gray(rgb);
            // 곧음은 축소에서 재고 되돌린다(벤치 측정용이라 체인 판정과 같다).
            let (sw, sh, k) = fit_size(aw, ah);
            let small = if k == 1.0 { g } else { downscale_gray(aw, ah, &g, sw, sh) };
            let (rows, _) = text_rows(sw, sh, &small);
            let (rms, med) =
                straightness_rows(&rows).map(|(r, m)| (r * k, m * k)).unwrap_or((f64::NAN, f64::NAN));
            eprintln!("psnr {name}: rows={} rms={rms:.3} med={med:.3}", rows.len());
        }
    }

    #[test]
    #[ignore]
    fn bench_fullres_dewarp() {
        for (w, h, rows, amp) in [(4032usize, 3024usize, 48usize, 80.0f64)] {
            let t0 = Instant::now();
            let gray = synth_page(w, h, rows, amp);
            let t_gen = t0.elapsed();
            let rgb: Vec<u8> = gray.iter().flat_map(|g| [*g, *g, *g]).collect();
            let t_rgb = t0.elapsed();
            let jpeg = encode_jpeg(w, h, &rgb).expect("벤치 입력 인코딩");
            let t_enc_in = t0.elapsed();
            eprintln!("bench {w}x{h} rows={rows} amp={amp}: synth={:.0}ms rgb={:.0}ms jpeg_in={:.0}ms jpeg_len={}",
                t_gen.as_secs_f64() * 1000.0,
                (t_rgb - t_gen).as_secs_f64() * 1000.0,
                (t_enc_in - t_rgb).as_secs_f64() * 1000.0,
                jpeg.len());

            // 전체 사슬(기본) 한 번.
            let t = Instant::now();
            let chain = dewarp_chain(&jpeg, false, None);
            let t_chain = t.elapsed();
            eprintln!("bench chain_total={:.0}ms path={:?} rows={} used={} rms_in={:.2} rms_out={:.2}",
                t_chain.as_secs_f64() * 1000.0,
                chain.path,
                chain.stats.rows,
                chain.stats.rows_used,
                chain.stats.rms_in,
                chain.stats.rms_out);
            if let Some(ref out_jpeg) = chain.jpeg {
                if let Ok(dir) = std::env::var("SCANPERF_OUT") {
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(format!("{dir}/out-{w}x{h}.jpg"), out_jpeg);
                    eprintln!("bench wrote {dir}/out-{w}x{h}.jpg");
                }
            }

            // 단계별(사슬과 같은 호출 순서).
            let t = Instant::now();
            let (dw, dh, back) = decode_jpeg(&jpeg).expect("벤치 입력 디코딩");
            let t_decode = t.elapsed();
            let t = Instant::now();
            let g = rgb_to_gray(&back);
            let t_gray = t.elapsed();
            let t = Instant::now();
            let m = measure(dw, dh, &g);
            let t_measure = t.elapsed();
            let m = m.expect("벤치 쪽에서 글줄이 보여야 한다");
            let t = Instant::now();
            let mut st = DewarpStats::default();
            let fit = fit_measured(&m, dw, dh, &mut st).expect("벤치 맞춤");
            let t_fit = t.elapsed();
            let d = fit.d;
            let jmin = st.j_min;
            let jmax = st.j_max;
            let t = Instant::now();
            let flat = remap_rgb(dw, dh, &back, &d);
            let t_remap = t.elapsed();
            let t = Instant::now();
            let fg = rgb_to_gray(&flat);
            let rms = straightness_scaled(dw, dh, &fg).map(|(r, _)| r).unwrap_or(-1.0);
            let t_verify = t.elapsed();
            let t = Instant::now();
            let mut enh = flat.clone();
            crate::enhance::enhance(dw, dh, &mut enh);
            let t_enhance = t.elapsed();
            let t = Instant::now();
            let out = encode_jpeg(dw, dh, &enh).expect("벤치 출력 인코딩");
            let t_encode = t.elapsed();
            eprintln!("bench stages ms: decode={:.0} gray={:.0} measure={:.0} fit(+field+jac)={:.0} remap={:.0} verify={:.0} enhance={:.0} encode={:.0} out_len={} rms_verify={:.2} j=[{:.3},{:.3}]",
                t_decode.as_secs_f64() * 1000.0,
                t_gray.as_secs_f64() * 1000.0,
                t_measure.as_secs_f64() * 1000.0,
                t_fit.as_secs_f64() * 1000.0,
                t_remap.as_secs_f64() * 1000.0,
                t_verify.as_secs_f64() * 1000.0,
                t_enhance.as_secs_f64() * 1000.0,
                t_encode.as_secs_f64() * 1000.0,
                out.len(),
                rms,
                jmin,
                jmax);
        }
    }

    #[test]
    fn remap_rgb_fills_rows_shifted_past_edges_with_band_median() {
        // 위 가장자리 띠는 고른 회색(200)인데 맨 윗행 몇 칸만 검다. 모든 열을 아래로 많이 옮기면
        // (원본 행 = 출력 행 − d, d > 0이면 출력 윗행이 그림 위를 읽는다) 복제 대신 띠 중앙값 200.
        let (w, h) = (40, 100);
        let mut rgb = vec![200u8; w * h * 3];
        for x in 0..5 {
            rgb[x * 3..x * 3 + 3].copy_from_slice(&[0, 0, 0]);
        }
        let d = vec![10.0f32; w * h];
        let ys = source_rows(&d, w, h);
        let (yy, x) = (0, 2);
        assert!(ys[yy * w + x] < -0.5, "시험 전제: 맨 윗행은 그림 위를 읽는다 ({})", ys[yy * w + x]);
        let out = remap_rgb(w, h, &rgb, &d);
        let i = (yy * w + x) * 3;
        assert_eq!(&out[i..i + 3], &[200, 200, 200], "검은 칸 복제 대신 띠 중앙값");
    }

}
