//! 책 두 쪽 나누기: 펼침 사진의 가운데 접힘을 찾아
//! 왼쪽·오른쪽 두 사진으로 가른다.
//!
//! 접힘 찾기(`find_fold`)는 축소 휘도에서 펼침 윤곽(`capture::detect_quad`)을
//! 찾고, 그 가운데(펼침 넓이의 30–70%)의 세로로 가까운 어두운 골(접힘 그늘)과
//! 위·아래 쪽 윤곽의 꺾임(골에서 쪽 가장자리가 낮아지는 처짐)을 점수로 매겨
//! 접힘 줄을 고른다. 기울기는 ±15°까지 후보로 본다. 근거가 문턱에 미치지 못하면
//! 펼침 윤곽의 세로 중앙으로 내려가고(윤곽이 없으면 그림의 세로 중앙),
//! 거기서 나눈다.
//!
//! 가르기(`split_photo`)는 원본 사진을 접힘 줄을 따라 행별로 가른다. 각 반쪽은
//! 바깥쪽으로 펼침 윤곽 밖의 실제 배경을 조금 남겨(뒤의 윤곽 찾기·펴기가 쪽
//! 테두리를 알아보게) 접힘 쪽은 정확히 접힘에서 끝낸다 — 반대쪽 쪽이 새어
//! 들어가면 반쪽에서 다시 찾는 윤곽이 펼침 전체를 덮어 버린다.

/// 접힘 줄 하나. 끝점 둘은 그림 크기로 나눈 0..1 좌표(위 끝 → 아래 끝)다.
/// 접힘 찾기의 작업 그림(긴 변 ≤ 800)과 원본 사진은 비율이 같아 좌표를 그대로
/// 옮겨 쓴다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldLine {
    /// 위 끝(x, y).
    pub top: (f32, f32),
    /// 아래 끝(x, y).
    pub bot: (f32, f32),
}

// ── 문턱 ─────────────────────────────────────────────────────────────────

/// 접힘 찾기에 쓰는 그림의 긴 변 한도(px). 원본을 줄여 계산량을 묶는다.
const FOLD_MAX_SIDE: usize = 800;
/// 접힘 기울기 후보의 한계(도). 이보다 누운 세로 골은 접힘으로 보지 않는다.
const TILT_MAX_DEG: f32 = 15.0;
/// 접힘 기울기 후보 간격(도). −15°부터 +15°까지 이 간격으로 훑는다. 2.5°로
/// 세야 ±10° 기울기(수용 기준)가 후보에 정확히 들어온다.
const TILT_STEP_DEG: f32 = 2.5;
/// 접힘 후보 가로창(펼침 넓이의 비율). 골은 펼침의 가운데 30–70% 안에서만 찾는다.
const GUTTER_LO_FRAC: f32 = 0.30;
const GUTTER_HI_FRAC: f32 = 0.70;
/// 접힘 인정 하한(휘도 단계): 점수(골 어둠 + 꺾임 보너스)가 펼침 평균보다 이만큼
/// 이득이어야 접힘을 찾은 것이다. 이하면 폴백 중앙선을 쓴다.
const FOLD_GAIN_MIN: f32 = 6.0;
/// 윤곽 꺾임(처짐) 1px당 점수 이득(휘도 단계). 접힘 그늘이 옅은 책도 꺾임으로
/// 찾게 하는 보너스다.
const DIP_GAIN: f32 = 0.35;
/// 꺾임을 매끈하게 보는 반창(작업 그림 px, ±이만큼 평균). 골 부근의 계단·잡음을 접는다.
const DIP_SMOOTH: usize = 4;
/// 접힘 줄 표본 가운데 펼침 안(윤곽 안)에 들어야 하는 최소 비율. 이보다 적으면
/// 그 기울기 후보는 펼침을 벗어난 것으로 버린다.
const SAMPLE_COVER_MIN: f32 = 0.5;
/// 가른 반쪽의 바깥 여백(펼침 넓이의 비율). 윤곽 밖의 실제 배경을 이만큼 남겨
/// 뒤의 윤곽 찾기가 쪽 테두리를 알아보게 한다.
const OUTER_MARGIN_FRAC: f32 = 0.02;
/// 반쪽 바깥 여백의 최소폭(px, 원본 기준).
const OUTER_MARGIN_MIN: f32 = 8.0;
/// 접힘 너머·바운딩 박스 남는 자리의 채움 휘도(어두운 회색 — 흰 쪽과 확실히 갈린다).
const FILL_GRAY: u8 = 40;
/// 반쪽 출력 JPEG 화질. 찍은 원본을 가른 뒤 다시 자르기(q90)를 거치므로 한 단
/// 높은 95를 쓴다(브리핑 지정).
const SPLIT_JPEG_QUALITY: u8 = 95;

// ── 접힘 찾기 ────────────────────────────────────────────────────────────

/// 접힘 찾기의 본문: 펼침 윤곽과 접힘 줄을 한 번에 찾는다. `find_fold`(접힘만
/// 필요)와 `split_photo`(가르기에 윤곽 가장자리도 필요)가 함께 쓴다. 그림이
/// 비었으면 `None`이다.
fn fold_and_quad(w: usize, h: usize, gray: &[u8]) -> Option<(Option<crate::capture::Quad>, FoldLine)> {
    if w == 0 || h == 0 || gray.len() != w.checked_mul(h)? {
        return None;
    }
    let (dw, dh, small) = down_max(w, h, gray, FOLD_MAX_SIDE);
    // 펼침 윤곽(없어도 폴백으로 찾는다). 후보 가로창·세로 범위·꺾임 기준이 된다.
    let quad = crate::capture::detect_quad(dw, dh, &small);
    let (qx0, qx1, qy0, qy1) = quad_extent(quad);
    // 펼침 안(윤곽 안)만 표본에 넣기 위한 마스크. 윤곽이 없으면 그림 전체가 펼침이다.
    let mask = quad.map(|q| quad_mask(dw, dh, q));
    // 접힘 세기의 기준: 펼침(또는 그림) 평균 휘도. 골이 이보다 확히 어두워야 찾은 것이다.
    let ref_mean = region_mean(dw, dh, &small, mask.as_deref());
    // 위·아래 쪽 윤곽의 처짐(꺾임) 가로 프로필.
    let dip = dip_profile(dw, dh, &small, otsu(&histogram(&small)));
    // 후보 훑기: 가로창 안의 기둥 × 기울기 후보마다 줄 따라 표본한 어둠 − 꺾임 보너스.
    let x_lo = (qx0 + (qx1 - qx0) * GUTTER_LO_FRAC) * dw as f32;
    let x_hi = (qx0 + (qx1 - qx0) * GUTTER_HI_FRAC) * dw as f32;
    let (y_top, y_bot) = (qy0 * dh as f32, qy1 * dh as f32);
    let mut best: Option<(f32, f32, f32)> = None; // (점수, 기둥 x, 기울기 rad)
    let n_tilt = (TILT_MAX_DEG / TILT_STEP_DEG).floor() as i32;
    for px in x_lo.round() as usize..=x_hi.round().min((dw - 1) as f32) as usize {
        let bonus = DIP_GAIN * dip_at(&dip, px as f32);
        for k in -n_tilt..=n_tilt {
            let rad = (k as f32 * TILT_STEP_DEG).to_radians();
            if let Some(mean) = line_mean(dw, dh, &small, mask.as_deref(), px as f32, rad, y_top, y_bot) {
                let score = mean - bonus;
                if best.is_none_or(|(bs, _, _)| score < bs) {
                    best = Some((score, px as f32, rad));
                }
            }
        }
    }
    // 접힘 인정: 펼침 평균보다 확히 어둡다(또는 확히 꺾였다). 아니면 폴백 중앙선.
    let (sx, sy) = ((dw as f32), (dh as f32));
    if let Some((score, px, rad)) = best {
        if ref_mean - score >= FOLD_GAIN_MIN {
            let (s, c) = rad.sin_cos();
            let cy = (y_top + y_bot) / 2.0;
            let half = (y_bot - y_top) / 2.0;
            return Some((quad, FoldLine {
                top: ((px - s * half) / sx, (cy - c * half) / sy),
                bot: ((px + s * half) / sx, (cy + c * half) / sy),
            }));
        }
    }
    // 폴백: 펼침(또는 그림)의 세로 중앙선.
    let cx = (qx0 + qx1) / 2.0;
    Some((quad, FoldLine { top: (cx, qy0), bot: (cx, qy1) }))
}

/// 펼침 휘도 그림에서 가운데 접힘 줄을 찾는다. 접힘 근거가 문턱에 미치지 못하면
/// 펼침 윤곽의 세로 중앙(윤곽이 없으면 그림의 세로 중앙)을 돌려준다. 그림이
/// 비었으면 `None`이다. 긴 변이 800을 넘는 그림은 안에서 더 줄여 본다.
pub fn find_fold(w: usize, h: usize, gray: &[u8]) -> Option<FoldLine> {
    fold_and_quad(w, h, gray).map(|(_, f)| f)
}

/// 윤곽의 가로·세로 범위(0..1). 윤곽이 없으면 그림 전체다.
fn quad_extent(quad: Option<crate::capture::Quad>) -> (f32, f32, f32, f32) {
    match quad {
        Some(q) => {
            let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY);
            for p in q.iter() {
                x0 = x0.min(p.0);
                x1 = x1.max(p.0);
                y0 = y0.min(p.1);
                y1 = y1.max(p.1);
            }
            (x0, x1, y0, y1)
        }
        None => (0.0, 1.0, 0.0, 1.0),
    }
}

/// 볼록 쿼드 안 점 판정(네 변에 대해 외적 부호가 같다). 변에 딱 걸친 점은 밖으로 본다.
fn quad_mask(dw: usize, dh: usize, q: crate::capture::Quad) -> Vec<bool> {
    let mut out = vec![false; dw * dh];
    for y in 0..dh {
        let fy = (y as f32 + 0.5) / dh as f32;
        for x in 0..dw {
            out[y * dw + x] = point_in_quad(&q, (x as f32 + 0.5) / dw as f32, fy);
        }
    }
    out
}

/// 볼록 사각형 안 점 판정. 쿼드는 `capture`가 볼록 순서(왼위→오위→오아→왼아)로
/// 돌려준다는 전제다.
fn point_in_quad(q: &crate::capture::Quad, x: f32, y: f32) -> bool {
    let mut sign = 0i32;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
        if cross.abs() < 1e-9 {
            return false;
        }
        let s = i32::from(cross > 0.0);
        if sign == 0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

/// 접힘 후보 줄((기둥 x, 세로)에서 `rad`만큼 기울인 것)을 1px 간격으로 표본해
/// 평균 휘도를 돌려준다. 펼침 안 표본이 `SAMPLE_COVER_MIN`보다 적으면 기울인
/// 줄이 펼침을 벗어난 것이므로 `None`이다.
fn line_mean(
    dw: usize,
    dh: usize,
    img: &[u8],
    mask: Option<&[bool]>,
    px: f32,
    rad: f32,
    y_top: f32,
    y_bot: f32,
) -> Option<f32> {
    let (s, c) = rad.sin_cos();
    let cy = (y_top + y_bot) / 2.0;
    let half = (y_bot - y_top) / 2.0;
    let n = ((y_bot - y_top).max(1.0)) as usize;
    let (mut sum, mut hit) = (0u64, 0u32);
    for i in 0..=n {
        let t = -half + 2.0 * half * (i as f32 / n as f32);
        let x = (px + s * t).round() as isize;
        let y = (cy + c * t).round() as isize;
        if x < 0 || x >= dw as isize || y < 0 || y >= dh as isize {
            continue;
        }
        let idx = y as usize * dw + x as usize;
        if let Some(m) = mask {
            if !m[idx] {
                continue;
            }
        }
        sum += u64::from(img[idx]);
        hit += 1;
    }
    if (hit as f32) < SAMPLE_COVER_MIN * (n + 1) as f32 {
        return None;
    }
    Some(sum as f32 / hit.max(1) as f32)
}

// ── 꺾임(처짐) 프로필 ─────────────────────────────────────────────────────

/// 열마다 위·아래 쪽 윤곽의 꺾임(처짐) 칸(px)을 잰 가로 프로필. 문턱 `thr`로
/// 밝은 화소(종이)를 가리고, 열마다 종이의 위 경계·아래 경계를 세서 기준선(유효
/// 열의 중앙값)에서 벗어난 칸의 절댓값 합을 둔다. 종이가 없는 열은 0이다 —
/// 접힘 후보 창(펼침 가운데 30–70%)은 종이 안에 있어 영향이 없다. 절댓값으로
/// 보는 건 골에서 쪽이 처지든(접힘 그늘) 솟든(책받침이 솟은 펼침) 꺾임은
/// 꺾임이므로 양쪽을 다 접힘 근거로 치겠다는 뜻이다.
fn dip_profile(dw: usize, dh: usize, img: &[u8], thr: u8) -> Vec<f32> {
    let mut out = vec![0.0f32; dw];
    // 열마다 위에서·아래에서 처음 만나는 종이 화소의 칸.
    let (mut top, mut bot) = (vec![None::<usize>; dw], vec![None::<usize>; dw]);
    for x in 0..dw {
        for y in 0..dh {
            if img[y * dw + x] > thr {
                top[x] = Some(y);
                break;
            }
        }
        for y in (0..dh).rev() {
            if img[y * dw + x] > thr {
                bot[x] = Some(y);
                break;
            }
        }
    }
    // 기준선: 종이가 있는 열의 경계 중앙값. 골 한점의 구부러짐에 흔들리지 않게
    // 중앙값으로 긋는다(px 단위라 짝수 열의 1칸 어긋남은 무시해도 된다).
    let med = |mut v: Vec<usize>| -> Option<f32> {
        if v.is_empty() {
            return None;
        }
        v.sort_unstable();
        Some(v[v.len() / 2] as f32)
    };
    let rt = med(top.iter().flatten().copied().collect());
    let rb = med(bot.iter().flatten().copied().collect());
    let (Some(rt), Some(rb)) = (rt, rb) else {
        return out; // 종이가 아예 없는 그림 — 꺾임 근거도 없다.
    };
    for x in 0..dw {
        let (Some(t), Some(b)) = (top[x], bot[x]) else { continue };
        out[x] = (t as f32 - rt).abs() + (rb - b as f32).abs();
    }
    out
}

/// 프로필을 `px` 근처 ±`DIP_SMOOTH`칸 평균으로 매끈하게 본 값. 골 부근의
/// 계단·잡음을 접어 한점 이상한 열이 접힘을 낚지 않게 한다.
fn dip_at(dip: &[f32], px: f32) -> f32 {
    let x = px.round() as isize;
    let (mut sum, mut n) = (0.0f32, 0u32);
    for d in -(DIP_SMOOTH as isize)..=(DIP_SMOOTH as isize) {
        let i = x + d;
        if i < 0 || i >= dip.len() as isize {
            continue;
        }
        sum += dip[i as usize];
        n += 1;
    }
    if n == 0 { 0.0 } else { sum / n as f32 }
}

// ── 그림 준비·통계 ────────────────────────────────────────────────────────

/// 긴 변이 `max` 이하가 되게 정수 칸 평균으로 줄인 휘도 그림(capture의 축소와
/// 같은 방식). 이미 작으면 그대로 돌려준다.
fn down_max(w: usize, h: usize, gray: &[u8], max: usize) -> (usize, usize, Vec<u8>) {
    let long = w.max(h);
    if long <= max {
        return (w, h, gray.to_vec());
    }
    let f = long.div_ceil(max).max(1);
    let (dw, dh) = (w.div_ceil(f), h.div_ceil(f));
    let mut out = vec![0u8; dw * dh];
    for sy in 0..dh {
        let y0 = sy * f;
        let y1 = (y0 + f).min(h);
        for sx in 0..dw {
            let x0 = sx * f;
            let x1 = (x0 + f).min(w);
            let mut sum = 0u64;
            for y in y0..y1 {
                let row = y * w;
                for x in x0..x1 {
                    sum += u64::from(gray[row + x]);
                }
            }
            out[sy * dw + sx] = (sum / ((y1 - y0) * (x1 - x0)) as u64) as u8;
        }
    }
    (dw, dh, out)
}

/// 256단계 휘도 히스토그램.
fn histogram(img: &[u8]) -> [u64; 256] {
    let mut h = [0u64; 256];
    for &v in img {
        h[v as usize] += 1;
    }
    h
}

/// 오츠 문턱: 어두운 배경·골과 밝은 종이를 가를 단계. 두 클래스로 갈랐을 때
/// 클래스 사이 분산이 가장 큰 칸이다. 한결같은 휘도(분산이 안 생기는 그림)는
/// 중간값 128을 돌려준다.
fn otsu(hist: &[u64; 256]) -> u8 {
    let total: u64 = hist.iter().sum();
    let tsum: u64 = hist.iter().enumerate().map(|(v, c)| (v as u64) * c).sum();
    if total == 0 {
        return 128;
    }
    let (mut wb, mut wsum) = (0u64, 0u64); // 아래 클래스의 무게·휘도 합
    let mut best = (0.0f64, 128u8); // (클래스 사이 분산, 문턱)
    for t in 0..256usize {
        wb += hist[t];
        wsum += (t as u64) * hist[t];
        if wb == 0 {
            continue;
        }
        let wf = total - wb;
        if wf == 0 {
            break;
        }
        let mb = wsum as f64 / wb as f64;
        let mf = (tsum - wsum) as f64 / wf as f64;
        let var = (wb as f64) * (wf as f64) * (mb - mf).powi(2);
        if var > best.0 {
            best = (var, t as u8);
        }
    }
    best.1
}

/// 영역(마스크가 참인 화소, 없으면 그림 전체)의 평균 휘도. 빈 영역은 0이다.
fn region_mean(dw: usize, dh: usize, img: &[u8], mask: Option<&[bool]>) -> f32 {
    let (mut sum, mut n) = (0u64, 0u64);
    for i in 0..dw * dh {
        if let Some(m) = mask {
            if !m[i] {
                continue;
            }
        }
        sum += u64::from(img[i]);
        n += 1;
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

/// RGB → 휘도(capture·dewarp와 같은 BT.601 무게). 무게가 같아야 접힘 찾기가
/// 본 윤곽 찾기와 같은 밝기로 판단한다.
fn rgb_to_gray(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3)
        .map(|p| ((77u32 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32 + 128) >> 8) as u8)
        .collect()
}

// ── 가르기 ───────────────────────────────────────────────────────────────

/// 펼침 사진 JPEG를 가운데 접힘에서 가라 왼쪽·오른쪽 JPEG 바이트로 돌려준다
/// (q95 — 가른 출력은 다시 원근 자르기를 거치므로 기본 자르기(q90)보다 한 단
/// 높게 저장한다). 각 반쪽은 바깥쪽으로 펼침 윤곽 밖의 실제 배경을 조금 남겨
/// 뒤의 윤곽 찾기·펴기가 쪽 테두리를 알아보게 하고, 접힘 쪽은 정확히 접힘에서
/// 끝낸다 — 반대쪽 쪽이 새어 들어가면 반쪽에서 다시 찾는 윤곽이 펼침 전체를
/// 덮어 버린다. 행별로 가르되 전단하지 않는다(기울어진 접힘이 남기는 자리는
/// 어두운 채움) — 기하가 그대로 유지된다. 접힘을 못 찾으면 펼침의 세로 중앙에서,
/// 윤곽도 없으면 그림의 세로 중앙에서 가른다(`find_fold` 폴백). 깨진 JPEG 같은
/// 가를 수 없는 입력은 `None`이다.
pub fn split_photo(jpeg: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (w, h, rgb) = crate::dewarp::decode_jpeg(jpeg)?;
    if w < 2 || h < 1 {
        return None;
    }
    let gray = rgb_to_gray(&rgb);
    let (quad, fold) = fold_and_quad(w, h, &gray)?;
    let (qx0, qx1, _, _) = quad_extent(quad);
    // 바깥 여백: 펼침 넓이의 2%(최소 8px) — 윤곽 밖의 실제 배경을 남긴다.
    let margin = ((qx1 - qx0) * w as f32 * OUTER_MARGIN_FRAC).max(OUTER_MARGIN_MIN);
    let xl = ((qx0 * w as f32 - margin).floor() as i32).clamp(0, w as i32 - 2) as usize;
    let xr = ((qx1 * w as f32 + margin).ceil() as i32).clamp(xl as i32 + 2, w as i32) as usize;
    // 접힘 줄을 세로 끝까지 늘여(기울기 유지) 모든 행의 가르는 칸을 정한다.
    // 윤곽 위·아래의 배경 행도 줄을 따라 가른다 — 쪽 테두리와 배경이 함께 남는다.
    let run = fold.bot.1 - fold.top.1;
    let slope = if run.abs() < 1e-6 { 0.0 } else { (fold.bot.0 - fold.top.0) / run };
    let mut bxs = vec![0usize; h]; // 행마다 접힘 칸: 왼쪽은 [xl, bx), 오른쪽은 [bx, xr)
    let (mut wl, mut bx_min) = (1usize, usize::MAX);
    for (y, bx) in bxs.iter_mut().enumerate() {
        let ny = (y as f32 + 0.5) / h as f32;
        let fx = (fold.top.0 + (ny - fold.top.1) * slope) * w as f32;
        *bx = (fx.round() as i32).clamp(xl as i32 + 1, xr as i32 - 1) as usize;
        wl = wl.max(*bx - xl);
        bx_min = bx_min.min(*bx);
    }
    let wr = xr - bx_min;
    // 행별로 [xl, bx)·[bx, xr)를 반쪽 캔버스(내용의 바운딩 박스)에 원래 가로
    // 자리 그대로 복사한다. 접힘 너머(왼쪽 반쪽)·접힘 앞(오른쪽 반쪽)과 기울인
    // 줄이 남기는 캔버스 자리는 반대쪽 쪽이 새지 않게 어두운 채움으로 둔다.
    let mut left = vec![FILL_GRAY; h * wl * 3];
    let mut right = vec![FILL_GRAY; h * wr * 3];
    for y in 0..h {
        let bx = bxs[y];
        for x in xl..bx {
            let (si, di) = ((y * w + x) * 3, (y * wl + x - xl) * 3);
            left[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
        }
        for x in bx..xr {
            let (si, di) = ((y * w + x) * 3, (y * wr + x - bx_min) * 3);
            right[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
        }
    }
    let l = encode_jpeg_q(wl, h, &left, SPLIT_JPEG_QUALITY)?;
    let r = encode_jpeg_q(wr, h, &right, SPLIT_JPEG_QUALITY)?;
    Some((l, r))
}

/// RGB를 JPEG 바이트로 감싼다(`dewarp::encode_jpeg`와 같은 인코더, 화질만
/// 따로 받는다 — 가른 출력(q95)과 프루브 그림(q90)이 화질을 나눠 쓴다).
fn encode_jpeg_q(w: usize, h: usize, rgb: &[u8], q: u8) -> Option<Vec<u8>> {
    if rgb.len() != w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    let w16: u16 = w.try_into().ok()?;
    let h16: u16 = h.try_into().ok()?;
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, q);
    enc.encode(rgb, w16, h16, jpeg_encoder::ColorType::Rgb).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 합성 펼침 휘도: 어두운 바탕(30) 위 흰 두 쪽(240)이 [0.06..0.94]×[0.08..0.92]
    /// (비율)에 있고 `tilt_deg`만큼 세로로 함께 기울어 있다. 골 접힘은 `gx`(비율)의
    /// 세로 줄을 따라 ±0.012w 폭으로 `gdepth`만큼 어둡다(0이면 그늘 없음). `notch`
    /// 가 있으면 위 윤곽이 골에서 그만큼(px) 삼각(±0.06w)으로 처진다 — 접힘 꺾임.
    /// 접힘 진실 줄은 골 줄(같이 기울어진)이다. 시험·프루브가 함께 쓴다.
    fn synth(w: usize, h: usize, gx: f32, tilt_deg: f32, gdepth: u8, notch: f32) -> Vec<u8> {
        let mut img = vec![30u8; w * h];
        let tan = (tilt_deg as f64).to_radians().tan() as f32;
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let gx_line = gx * w as f32 + tan * (fy - 0.5 * h as f32);
                let (nx, ny) = (fx / w as f32, fy / h as f32);
                if !(0.06..=0.94).contains(&nx) || !(0.08..=0.92).contains(&ny) {
                    continue; // 바탕
                }
                // 위 윤곽 꺾임: 골에서 `notch`px 삼각으로 처진 위 경계.
                let sag = notch * (1.0 - ((fx - gx_line).abs() / (0.06 * w as f32)).min(1.0));
                if fy < 0.08 * h as f32 + sag {
                    continue;
                }
                // 골 그늘: 골 줄 ±0.012w가 `gdepth`만큼 어두운 회색.
                img[y * w + x] = if gdepth > 0 && (fx - gx_line).abs() <= 0.012 * w as f32 {
                    240 - gdepth
                } else {
                    240
                };
            }
        }
        img
    }

    /// 찾은 접힘 줄이 진실 줄(같은 세로 범위의 골 줄)의 2% 안인지.
    fn near_truth(fold: FoldLine, w: usize, h: usize, gx: f32, tilt_deg: f32) -> bool {
        let tan = (tilt_deg as f64).to_radians().tan() as f32;
        let truth = |yn: f32| gx + tan * (yn - 0.5) * h as f32 / w as f32;
        (fold.top.0 - truth(fold.top.1)).abs() <= 0.02 && (fold.bot.0 - truth(fold.bot.1)).abs() <= 0.02
    }

    #[test]
    fn fold_rejects_bad_input() {
        assert!(find_fold(0, 0, &[]).is_none(), "빈 그림은 None");
        assert!(find_fold(4, 4, &[0u8; 9]).is_none(), "길이가 안 맞으면 None");
    }

    #[test]
    fn fold_on_centre_gutter() {
        let (w, h) = (640, 800);
        let img = synth(w, h, 0.5, 0.0, 40, 0.0);
        let f = find_fold(w, h, &img).expect("펼침은 줄을 돌려준다");
        assert!(near_truth(f, w, h, 0.5, 0.0), "{f:?}");
    }

    #[test]
    fn fold_on_tilted_gutter() {
        for t in [-10.0f32, 10.0] {
            let (w, h) = (640, 800);
            let img = synth(w, h, 0.5, t, 40, 0.0);
            let f = find_fold(w, h, &img).expect("펼침은 줄을 돌려준다");
            assert!(near_truth(f, w, h, 0.5, t), "기울기 {t}: {f:?}");
        }
    }

    #[test]
    fn fold_on_offcentre_gutter() {
        // 골이 펼침의 40%에 있어도(30–70% 창 안) 찾는다.
        let (w, h) = (640, 800);
        let img = synth(w, h, 0.40, 0.0, 40, 0.0);
        let f = find_fold(w, h, &img).expect("펼침은 줄을 돌려준다");
        assert!(near_truth(f, w, h, 0.40, 0.0), "{f:?}");
    }

    #[test]
    fn fold_on_kink_only() {
        // 접힘 그늘이 전혀 없고 위 윤곽만 골에서 처진 펼침 — 꺾임 보너스로 찾는다.
        let (w, h) = (640, 800);
        let img = synth(w, h, 0.5, 0.0, 0, 36.0);
        let f = find_fold(w, h, &img).expect("펼침은 줄을 돌려준다");
        assert!(near_truth(f, w, h, 0.5, 0.0), "{f:?}");
    }

    #[test]
    fn fold_on_full_frame_spread() {
        // 가장자리까지 가득 찬 흰 펼침: 어두운 화소가 아예 없어 윤곽 검사가
        // None이고(명암 검사의 어두운 무리가 빠지므로) 접힘 근거도 없으므로 폴백
        // 윤곽 None 경로로 그림의 세로 중앙(0.5)을 돌려준다.
        let (w, h) = (640, 800);
        let img = vec![240u8; w * h];
        let f = find_fold(w, h, &img).expect("펼침은 줄을 돌려준다");
        assert!(near_truth(f, w, h, 0.5, 0.0), "{f:?}");
    }

    #[test]
    fn single_page_falls_back_to_page_centre() {
        // 골·꺾임이 없는 단쪽(0.12..0.72): 접힘 근거가 문턱에 못 미쳐 펼침 윤곽의
        // 세로 중앙(0.42)으로 나눈다 — 그림 중앙(0.5)이 아니라 윤곽 중앙이다.
        let (w, h) = (640, 800);
        let mut img = vec![30u8; w * h];
        for y in (0.15 * h as f32).round() as usize..(0.85 * h as f32).round() as usize {
            for x in (0.12 * w as f32).round() as usize..(0.72 * w as f32).round() as usize {
                img[y * w + x] = 240;
            }
        }
        let f = find_fold(w, h, &img).expect("단쪽도 줄은 돌려준다");
        assert!(
            (f.top.0 - 0.42).abs() <= 0.02 && (f.bot.0 - 0.42).abs() <= 0.02,
            "단쪽은 윤곽 중앙으로 폴백한다: {f:?}"
        );
    }

    /// 반쪽에서 접힘 쪽 가장자리 안쪽의 첫 밝은 화소(≥120 — 채움 40·바탕 30은 건너
    /// 뛴다) 넷의 평균이 [lo, hi] 안인 "내용이 있는 행"의 비율. 접힘에서 반대쪽
    /// 쪽이 새었으면 평균이 반대쪽 쪽 휘도로 올라가 이 비율이 무너진다. 넷을
    /// 평균하는 건 가르기 출력 JPEG의 가장자리 한 열이 링잉으로 흔들리는 것을
    /// 편하게 위해서고, 밝은 화소가 아예 없는 행(접힘 줄이 닿지 않은 바탕 행)은
    /// 판정에서 뺀다. `from_left`가 참이면 왼쪽 가장자리(오른쪽 반쪽의 접힘 쪽),
    /// 거짓이면 오른쪽 가장자리(왼쪽 반쪽의 접힘 쪽).
    fn fold_side_shade(rgb: &[u8], w: usize, h: usize, from_left: bool, lo: u32, hi: u32) -> f32 {
        let (mut ok, mut rows) = (0usize, 0usize);
        for y in 0..h {
            let xs: Box<dyn Iterator<Item = usize>> =
                if from_left { Box::new(0..w) } else { Box::new((0..w).rev()) };
            let v: Vec<u8> = xs.map(|x| rgb[(y * w + x) * 3]).filter(|&g| g >= 120).take(4).collect();
            if v.is_empty() {
                continue; // 내용이 없는 행 — 접힘 판정과 무관하다.
            }
            rows += 1;
            let avg = v.iter().map(|&g| g as u32).sum::<u32>() / v.len() as u32;
            if (lo..=hi).contains(&avg) {
                ok += 1;
            }
        }
        ok as f32 / rows.max(1) as f32
    }

    #[test]
    fn split_halves_match_geometry() {
        let (w, h) = (640, 800);
        let img = synth(w, h, 0.40, 8.0, 40, 0.0);
        let rgb: Vec<u8> = img.iter().flat_map(|&g| [g, g, g]).collect();
        let jpeg = encode_jpeg_q(w, h, &rgb, 95).expect("JPEG 인코딩");
        let (left, right) = split_photo(&jpeg).expect("펼침을 가른다");
        let (lw, lh, lrgb) = crate::dewarp::decode_jpeg(&left).expect("왼쪽 반쪽 JPEG");
        let (rw, rh, rrgb) = crate::dewarp::decode_jpeg(&right).expect("오른쪽 반쪽 JPEG");
        assert_eq!((lh, rh), (h, h), "반쪽 높이는 원본과 같다");
        // 예상 너비: 골 40%(256px, 세로로 tan8° ≈ ±56px 기울음)에서 바깥 여백
        // (펼침 넓이의 2% ≈ 11px)까지. 윤곽·접힘 찾기의 1~2px 오차를 8px로
        // 감안한다.
        let tan = 8f64.to_radians().tan() as f32;
        let xl = (0.06 * w as f32 - 11.264).floor() as i32;
        let xr = (0.94 * w as f32 + 11.264).ceil() as i32;
        let bxs: Vec<i32> = (0..h)
            .map(|y| (0.40 * w as f32 + tan * (y as f32 + 0.5 - 0.5 * h as f32)).round() as i32)
            .collect();
        let wl_expect = bxs.iter().max().unwrap() - xl;
        let wr_expect = xr - bxs.iter().min().unwrap();
        assert!((lw as i32 - wl_expect).abs() <= 8, "왼쪽 반쪽 너비 {lw} ≈ {wl_expect}");
        assert!((rw as i32 - wr_expect).abs() <= 8, "오른쪽 반쪽 너비 {rw} ≈ {wr_expect}");
        assert!(lw < rw, "골이 40%면 왼쪽 반쪽이 더 좁다: {lw} vs {rw}");
        // 접힘 쪽은 접힘에서 끝난다: 접힘 바로 안쪽은 골 그늘(200)이고 그 너머에는
        // 채움(40)뿐이다 — 반대쪽 쪽(240)이 새는 반쪽이 있으면 안 된다.
        assert!(
            fold_side_shade(&lrgb, lw, lh, false, 170, 230) >= 0.95,
            "왼쪽 반쪽 접힘 가장자리가 골 그늘이 아니다"
        );
        assert!(
            fold_side_shade(&rrgb, rw, rh, true, 170, 230) >= 0.95,
            "오른쪽 반쪽 접힘 가장자리가 골 그늘이 아니다"
        );
        // 바깥쪽 가장자리에는 윤곽 밖의 실제 배경(바탕 30)이 남는다 — 뒤의 윤곽
        // 찾기가 쪽 테두리를 알아보게 하는 여백이다.
        for y in 0..h {
            let lv = lrgb[(y * lw + 2) * 3];
            assert!(lv < 120, "왼쪽 반쪽 바깥 여백에 바탕이 남는다: y={y} v={lv}");
        }
    }

    #[test]
    fn split_full_frame_at_centre() {
        // 윤곽이 없이 가득 찬 흰 펼침(윤곽 None 경로): 세로 중앙에서 가르면 반쪽이
        // 정확히 절반씩이고 접힘 가장자리는 쪽(240)에서 끝난다 — 채움(40)이 접힘
        // 안쪽으로 새어 들어가지 않았다는 뜻이다.
        let (w, h) = (640, 800);
        let rgb = vec![240u8; w * h * 3];
        let jpeg = encode_jpeg_q(w, h, &rgb, 95).expect("JPEG 인코딩");
        let (left, right) = split_photo(&jpeg).expect("펼침을 가른다");
        let (lw, _, lrgb) = crate::dewarp::decode_jpeg(&left).expect("왼쪽 반쪽 JPEG");
        let (rw, _, rrgb) = crate::dewarp::decode_jpeg(&right).expect("오른쪽 반쪽 JPEG");
        assert!(
            (lw as i32 - w as i32 / 2).abs() <= 2 && (rw as i32 - w as i32 / 2).abs() <= 2,
            "정중앙에서 가른다: {lw}·{rw}"
        );
        assert!(fold_side_shade(&lrgb, lw, h, false, 220, 250) >= 0.95, "왼쪽 반쪽 끝이 쪽이 아니다");
        assert!(fold_side_shade(&rrgb, rw, h, true, 220, 250) >= 0.95, "오른쪽 반쪽 시작이 쪽이 아니다");
    }

    #[test]
    fn split_rejects_broken_input() {
        assert!(split_photo(&[]).is_none(), "빈 입력은 None");
        assert!(split_photo(b"not a jpeg at all....................").is_none(), "깨진 JPEG은 None");
    }

    // ── 프루브(수동): cargo test --lib book -- --ignored ────────────────────

    /// 접힘 줄(0..1 좌표)을 3px 빨간 선으로 그린다.
    fn draw_fold(rgb: &mut [u8], w: usize, h: usize, f: FoldLine) {
        let (x0, y0) = (f.top.0 * w as f32, f.top.1 * h as f32);
        let (x1, y1) = (f.bot.0 * w as f32, f.bot.1 * h as f32);
        let n = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize).max(1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            for dy in 0..3usize {
                for dx in 0..3usize {
                    let (xi, yi) = (x as usize + dx, y as usize + dy);
                    if xi < w && yi < h {
                        let o = (yi * w + xi) * 3;
                        rgb[o] = 220;
                        rgb[o + 1] = 30;
                        rgb[o + 2] = 30;
                    }
                }
            }
        }
    }

    /// 펼침 윤곽(있다면)을 1px 파란 테두리로 그린다.
    fn draw_quad_edge(rgb: &mut [u8], w: usize, h: usize, q: crate::capture::Quad) {
        for i in 0..4 {
            let (x0, y0) = (q[i].0 * w as f32, q[i].1 * h as f32);
            let (x1, y1) = (q[(i + 1) % 4].0 * w as f32, q[(i + 1) % 4].1 * h as f32);
            let n = ((x1 - x0).abs().max((y1 - y0).abs()).ceil() as usize).max(1);
            for j in 0..=n {
                let t = j as f32 / n as f32;
                let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                let (xi, yi) = (x.round() as usize, y.round() as usize);
                if xi < w && yi < h {
                    let o = (yi * w + xi) * 3;
                    rgb[o] = 40;
                    rgb[o + 1] = 70;
                    rgb[o + 2] = 220;
                }
            }
        }
    }

    /// [무시·수동 프루브] 합성 펼침(위 시험과 같은 발생기) JPEG를 `DW_BOOK_OUT`에
    /// 만든다 — `probe_book`의 입력 마련용.
    #[test]
    #[ignore = "수동 프루브: DW_BOOK_OUT을 정해 돌린다"]
    fn probe_book_synth() {
        let Some(out) = std::env::var_os("DW_BOOK_OUT") else {
            eprintln!("DW_BOOK_OUT을 정해 주세요");
            return;
        };
        std::fs::create_dir_all(&out).expect("출력 폴더");
        let (w, h) = (640, 800);
        let cases: [(&str, Option<(f32, f32, u8, f32)>); 7] = [
            ("spread-centre.jpg", Some((0.5, 0.0, 40, 0.0))),
            ("spread-tilt+10.jpg", Some((0.5, 10.0, 40, 0.0))),
            ("spread-tilt-10.jpg", Some((0.5, -10.0, 40, 0.0))),
            ("spread-gutter40.jpg", Some((0.40, 0.0, 40, 0.0))),
            ("spread-kink-only.jpg", Some((0.5, 0.0, 0, 36.0))),
            ("spread-full-frame.jpg", Some((0.5, 0.0, 0, 0.0))), // 아래서 가장자리까지 채운 흰 펼침(윤곽 None·폴백 참고)
            ("single-page.jpg", None),                           // 단쪽: 폴백 참고용
        ];
        for (name, case) in cases {
            let img = match case {
                Some((gx, tilt, gdepth, notch)) => synth(w, h, gx, tilt, gdepth, notch),
                None => {
                    let mut one = vec![30u8; w * h];
                    for y in (0.15 * h as f32).round() as usize..(0.85 * h as f32).round() as usize {
                        for x in (0.12 * w as f32).round() as usize..(0.72 * w as f32).round() as usize {
                            one[y * w + x] = 240;
                        }
                    }
                    one
                }
            };
            // 가득 찬 펼침: 바탕 없이 쪽(그늘 없는 흰 쪽)을 가장자리까지 채운다(윤곽 None 경로).
            let img = if name == "spread-full-frame.jpg" {
                img.into_iter().map(|v| if v == 30 { 240 } else { v }).collect::<Vec<u8>>()
            } else {
                img
            };
            let rgb: Vec<u8> = img.iter().flat_map(|&g| [g, g, g]).collect();
            let jpeg = encode_jpeg_q(w, h, &rgb, 95).expect("인코딩");
            std::fs::write(std::path::Path::new(&out).join(name), jpeg).expect("쓰기");
            println!("쓴다: {name}");
        }
    }

    /// [무시·수동 프루브] `DW_BOOK_DIR`의 JPEG마다 접힘을 찾아 접힘 선(빨강)·
    /// 펼침 윤곽(파랑)을 그린 그림을 `DW_BOOK_OUT`에 저장하고 근거를 표준 출력에
    /// 적는다. 접힘 판정(맞음·폴백 중앙)은 사람이 출력 그림을 보고 매긴다.
    #[test]
    #[ignore = "수동 프루브: DW_BOOK_DIR·DW_BOOK_OUT을 정해 돌린다"]
    fn probe_book() {
        let Some(dir) = std::env::var_os("DW_BOOK_DIR") else {
            eprintln!("DW_BOOK_DIR을 정해 주세요");
            return;
        };
        let Some(out) = std::env::var_os("DW_BOOK_OUT") else {
            eprintln!("DW_BOOK_OUT을 정해 주세요");
            return;
        };
        std::fs::create_dir_all(&out).expect("출력 폴더");
        for entry in std::fs::read_dir(&dir).expect("입력 폴더") {
            let p = entry.expect("항목").path();
            let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
            if !matches!(ext.as_deref(), Some("jpg") | Some("jpeg")) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&p) else { continue };
            let Some((w, h, rgb)) = crate::dewarp::decode_jpeg(&bytes) else {
                println!("건너뜀(디코드 실패): {}", p.display());
                continue;
            };
            let gray = rgb_to_gray(&rgb);
            let Some((quad, fold)) = fold_and_quad(w, h, &gray) else { continue };
            let mut marked = rgb;
            if let Some(q) = quad {
                draw_quad_edge(&mut marked, w, h, q);
            }
            draw_fold(&mut marked, w, h, fold);
            let jpeg = encode_jpeg_q(w, h, &marked, 90).expect("인코딩");
            let name = p.file_name().expect("이름");
            std::fs::write(std::path::Path::new(&out).join(&name), jpeg).expect("쓰기");
            println!(
                "{}: 접힘 ({:.4},{:.4})–({:.4},{:.4}) 윤곽 {}",
                name.to_string_lossy(),
                fold.top.0,
                fold.top.1,
                fold.bot.0,
                fold.bot.1,
                if quad.is_some() { "있음" } else { "없음" },
            );
        }
    }
}
