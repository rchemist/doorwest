//! 종이 촬영의 쪽 윤곽 찾기와 원근 자르기.
//!
//! 카메라 프레임·사진에서 흰 종이의 네 모서리를 찾아 0~1로 정규화해 돌려주고,
//! 찾은 사각형(또는 사용자가 고친 사각형)을 편평한 직사각형으로 원근 보정해
//! JPEG로 자른다. 순수 Rust라 Tauri 없이 부를 수 있고(W3의 JNI 진입이 이 함수를
//! 쓴다), JPEG 입출력은 펴기(`dewarp.rs`)와 같은 크레이트·화질(90)을 쓴다.
//! 프레임 분석은 미리보기 10fps 목표라 긴 변 480px 휘도에서만 돈다.
//!
//! 탐지 절차: 축소 → 온스 임계값 후보(밝은 쪽·그늘 포함 쪽)마다 밝은 종이
//! 마스크 → 가장 큰 덩이 → 볼록 껍질 → 감싸는 사각형(없으면 가장 넓은 내접
//! 사각형, 내각 60–120°) → 정규화. 후보 가운데 변 단차를 가장 많이 통과한
//! 윤곽(동점이면 임계값이 높은 쪽)을 택한다. 덩이 넓이가 화면의 15%
//! 미만이거나 종이·배경 밝기 차가 작으면(흰 벽·흰 책상) 종이가 없다고 본다.
//! 덩이가 화면 테두리의 절반 넘게 붙어 도는 것(밖으로 잘린 종이)과 네 변
//! 가운데 하나도 종이·배경 밝기 단계가 없는 사각형(매끈한 밝기 그라데이션
//! 위의 가짜 덩이 — 흰 천장·벽)도 없다고 본다.

/// 쪽 윤곽 네 점. 좌표는 그림 크기로 나눈 0..1이고 순서는 왼위→오위→오아→왼아다.
pub type Quad = [(f32, f32); 4];

// ── 문턱 ─────────────────────────────────────────────────────────────────
/// 탐지에 쓰는 그림의 긴 변 한도(px). 미리보기 프레임 분석(10fps) 예산이다.
const DETECT_MAX_SIDE: usize = 480;
/// 종이 덩이의 최소 넓이(화면 대비). 이보다 작으면 종이가 아니다.
const MIN_AREA_FRAC: f64 = 0.15;
/// 내각 하한(도). 이보다 꺾인 사각형은 종이 모서리가 아니다.
const ANGLE_MIN: f64 = 60.0;
/// 내각 상한(도).
const ANGLE_MAX: f64 = 120.0;
/// 종이·배경의 최소 밝기 차(온스 양쪽 덩이의 평균 차). 흰 벽·흰 책상을 종이로
/// 쓰지 않게 한다(위험 표).
const CONTRAST_MIN: f64 = 15.0;
/// 사각형 뽑기 전 볼록 껍질의 최대 점 수. 넘으면 문지름을 두 배로 높여 다시 줄인다.
const HULL_MAX_POINTS: usize = 24;
/// 볼록 껍질 단순화 문지름(축소 그림 대각선 대비). 모서리 둥글림·계단을 접는다.
const HULL_SIMPLIFY_FRAC: f32 = 0.012;
/// 감싸는 사각형의 넓이 한도(껍질 넓이에 곱하는 배수). 이보다 넓으면 덩이가
/// 종이보다 훨씬 넓다는 뜻이라 감싸기를 기각하고 내접 방식으로 내려간다.
const WRAP_AREA_MAX: f64 = 1.25;
/// 감싸는 사각형의 넓이 하한(껍질 넓이에 곱하는 배수). 최소 오차 기준이 넓이를
/// 지키지만 병적인 후보를 한 번 더 걸러 낸다.
const WRAP_AREA_MIN: f64 = 0.6;
/// 자른 출력의 최소 긴 변. 이보다 작은 쪽은 자르지 않는다.
const CROP_MIN_SIDE: usize = 16;
/// 덩이가 화면 테두리에 붙어 도는 비율 한도(프레임 둘레 대비). 이보다 많이
/// 붙으면 종이가 화면 밖으로 잘려 나간 것이다 — 안내 문구("종이가 화면 안에
/// 다 들어오게 해 주세요")대로 온전히 들어온 쪽만 받는다. DocUNet 126장 중
/// 붙음 비율은 p90 0.25이고 화면 절반 이상이 잘린 쪽은 3장(0.55~1.00)뿐
/// 이었으므로 0.50을 택했다(흰 천장·벽 그라데이션 가짜는 0.41~0.50으로
/// 겹치므로 가짜 걸러 내기는 변 단차 검사가 맡는다).
const BORDER_HUG_MAX: f64 = 0.50;
/// 변 경계 단차의 최소 중앙값(휘도 단계). 진짜 종이 변은 종이·배경 사이에
/// 뚜렷한 밝기 단계가 있지만, 매끈한 밝기 그라데이션(같은 벽의 밝은 반쪽을
/// 덩이로 삼은 가짜)은 한쪽 끝에서 다른 쪽 끝까지 완만해서 변을 가로지르는
/// 단계가 없다. 실측: 그라데이션·비네트 가짜 아홉 가론 변 단차가 4.0 이하,
/// DocUNet 126장의 종이 변 가운데 세게 이은 변(p90)은 73이었으므로 가짜
/// 최고 4.0의 두 배인 8을 택했다.
const EDGE_STEP_MIN: f64 = 8.0;
/// 변 바깥쪽 밝기의 상한(배경 중앙값 + 이 값). 종이 안의 조명 경계(그늘·반사)는
/// 변을 가로지르는 단계가 있어도 바깥쪽이 여전히 종이 밝기라 진짜 종이 변이
/// 아니다 — 밝은 쪽 후보(그늘 포함)가 반사된 쪽만 잘라 내는 일을 막는다.
/// 바깥쪽이 배경 중앙값 근처면 종이 변으로 받는다. 흐림 뒤 바탕 질감 표준편차가
/// 10 남짓이라(표본 수십 개의 중앙값은 ±몇) 25면 질감·JPEG 되울림과 한 변을
/// 가로지르는 명암 혼합(밝은 바탕·그늘진 바탕)에 눈감고, 조명 경계(밖이 종이라
/// 배경보다 수십 밝음)는 가른다.
const EDGE_BG_MARGIN: f64 = 25.0;
/// 변 경계 단차 검사에서 통과해야 하는 최소 변 수(4변 중). DocUNet 실측에서
/// 흰 종이가 흰 책상 위에 놓인 사진이 흔해 변 둘·셋이 배경과 같은 밝기라
/// 단차가 0인 일이 잦았다(변 셋 이상 요구 시 찾음률 126→54로 무너짐). 반면
/// 가짜 덩이는 네 변 모두 단차가 없다(실측 아홉 가로 모두 0변 통과). 그래서
/// 실제 경계가 하나라도 보이는 쪽을 종이로 받는다.
const EDGE_SIDES_MIN: usize = 1;
/// 변 경계 단차 표집의 변 방향 간격(px, 축소 그림 기준).
const EDGE_SAMPLE_PX: f32 = 4.0;
/// 변 경계 단차 표집의 수직 옆짐(px, 축소 그림 기준). 변 양쪽 이만큼 떨어진
/// 곳의 휘도를 비교한다.
const EDGE_OFFSET: f32 = 3.0;
/// 변 경계 단차 표집에서 변 끝(귀퉁이)을 뺀 비율. 귀퉁이 되울림은 단차가
/// 흐려지므로 변 길이의 양끝 10%씩은 건너뛴다.
const EDGE_T_MARGIN: f32 = 0.1;

/// 축소 그림(긴 변 ≤ 480)에서 쪽 윤곽을 찾는다. `detect_quad`의 본문 절차다.
fn detect_small(dw: usize, dh: usize, small: &[u8]) -> Option<Quad> {
    let n = dw.checked_mul(dh)?;
    if n == 0 || small.len() != n {
        return None;
    }
    // ① 온스 임계값: 흰 종이와 어두운 배경을 가른다. 잡음에 눈을 감게 먼저 3×3 평균을 문지른다.
    // 흰 바탕 위 흰 종이는 온스를 두 번 긋는다(paper_threshold). 밝은 쪽(t0)
    // 하나만으로는 그늘진 종이(어두운 쪽에 갈라져 나옴)와 밝은 바탕에 붙은
    // 종이(밝은 쪽에 합쳐짐)를 동시에 가를 수 없어, 세 무리 가운데를 다시 가른
    // 경계(tm: 그늘·어두운 바탕 분리)도 후보로 둔다. 후보마다 아래 ②–⑦을 돌아
    // 통과한 윤곽을 견주고, 변 단차가 센 쪽(동점이면 임계값이 높은 쪽)을 택한다.
    let blurred = box_blur3(dw, dh, small);
    let mut hist = [0u32; 256];
    for &v in &blurred {
        hist[v as usize] += 1;
    }
    let t0 = paper_threshold(&hist);
    // 후보는 밝은 쪽(t0) 아래로만 둔다: 어두운 쪽 경계(ta)는 그늘진 종이를
    // 포함하고, 가운데 재분할(tm)은 그늘·어두운 바탕을 가른다. 어느 후보가
    // 맞는지는 아래 ②–⑦ 규칙과 점수가 가린다.
    let mut thresholds = vec![t0];
    if let Some((ta, tb)) = otsu3(&hist) {
        if ta < t0 {
            thresholds.push(ta);
        }
        if ta < tb {
            if let Some(tm) = otsu_bounded(&hist, ta.saturating_add(1), tb) {
                if tm < t0 {
                    thresholds.push(tm);
                }
            }
        }
    }
    let mut best: Option<(Quad, (usize, std::cmp::Reverse<usize>, u8))> = None;
    for &t in &thresholds {
        let bright: Vec<bool> = blurred.iter().map(|&v| f32::from(v) > f32::from(t)).collect();
        let got: Option<(Quad, (usize, usize))> = (|| {
            // ② 가장 큰 밝은 덩이(4연결). 종이 본문이고, 글줄 구멍은 껍질이 덮는다.
            let (comp, area) = largest_component(dw, dh, &bright);

    // ③ 밝기 차 검사: 종이(덩이)와 배경의 평균 휘도 차가 작으면 흰 벽·흰 책상이다.
    let (mut bsum, mut bn, mut dsum, mut dn) = (0u64, 0u64, 0u64, 0u64);
    let mut bg_vals: Vec<u8> = Vec::new();
    for (i, &c) in comp.iter().enumerate() {
        if c {
            bsum += u64::from(small[i]);
            bn += 1;
        } else if !bright[i] {
            dsum += u64::from(small[i]);
            dn += 1;
            bg_vals.push(small[i]);
        }
    }
    if dn == 0 || bn == 0 {
        return None;
    }
    // 배경 밝기는 중앙값으로 잰다: 밝은 덩이에 못 든 종이 글줄(어두움)이 평균을
    // 끌어내려 저대비 종이의 진짜 변을 떨어뜨리는 일을 막는다(배경이 다수라
    // 중앙값은 배경에 붙는다).
    let mid = bg_vals.len() / 2;
    bg_vals.select_nth_unstable(mid);
    let bg_med = f64::from(bg_vals[mid]);
    let contrast = bsum as f64 / bn as f64 - dsum as f64 / dn as f64;
    if contrast < CONTRAST_MIN {
        return None;
    }
    if (area as f64) < MIN_AREA_FRAC * n as f64 {
        return None;
    }

    // ④ 덩이의 볼록 껍질(경계 화소만) → 가장 넓은 사각형(내각 60–120°).
    let mut pts: Vec<(f32, f32)> = Vec::new();
    for y in 0..dh {
        for x in 0..dw {
            let i = y * dw + x;
            if !comp[i] {
                continue;
            }
            let edge = (x == 0 || !comp[i - 1])
                || (x + 1 == dw || !comp[i + 1])
                || (y == 0 || !comp[i - dw])
                || (y + 1 == dh || !comp[i + dw]);
            if edge {
                pts.push((x as f32, y as f32));
            }
        }
    }
    let hull_pts = convex_hull(&pts, (dw * dh) as f32);
    // 감싸는 사각형(껍질을 네 호로 나눠 직선으로 묶어 교점)을 먼저 본다 — 귀퉁이가
    // 껍질 위에 있을 필요가 없어 껍질 가장자리 잡음이 진짜 귀퉁이를 밀어내지
    // 않는다. 감싸는 후보가 각 필터·넓이 한도(껍질의 1.25배)에 걸려 하나도
    // 남지 않으면 종전대로 껍질 안 최대 넓이 내접 사각형으로 내려간다.
    let hull = wrap_quad(&hull_pts).or_else(|| best_quad(&hull_pts))?;

    // ⑤ 규칙 검사(덩이가 아니라 사각형 기준) 후 0..1로 정규화한다.
    let quad_frac = quad_area(&hull) / n as f64;
    if quad_frac < MIN_AREA_FRAC {
        return None;
    }
    if quad_angles(&hull).iter().any(|a| *a < ANGLE_MIN || *a > ANGLE_MAX) {
        return None;
    }
    // ⑥ 테두리 붙음 기각: 덩이가 화면 테두리를 따라 많이 붙어 도는 것은 온전히
    // 들어온 종이가 아니다(화면 밖으로 잘린 종이, 밝은 반쪽 그라데이션).
    if border_hug_frac(&comp, dw, dh) > BORDER_HUG_MAX {
        return None;
    }
    // ⑦ 변 경계 단차: 진짜 종이의 네 변은 종이·배경 사이 밝기 단계가 있다.
    // 매끈한 그라데이션 위의 가짜 덩이는 단차가 없다. 바깥쪽이 배경보다 한참
    // 밝은 변은 종이 안의 조명 경계(그늘·반사)라 종이 변이 아니다 — 그런 변이
    // 강한 단차를 가지면(밝은 쪽만 잘라 낸 후보) 따로 센다. 테두리에 닿아
    // 표집을 못 한 변은 못 통과한 변으로 센다.
    let steps = side_edge_steps(&hull, dw, dh, &blurred);
    let passing = steps.iter().filter(|s| s.0 > EDGE_STEP_MIN && s.1 < bg_med + EDGE_BG_MARGIN).count();
    let hungry = steps.iter().filter(|s| s.0 > EDGE_STEP_MIN && s.1 >= bg_med + EDGE_BG_MARGIN).count();
    if passing < EDGE_SIDES_MIN {
        return None;
    }
    let (wf, hf) = (dw as f32, dh as f32);
            Some((hull.map(|(x, y)| (x / wf, y / hf)), (passing, hungry)))
        })();
        if let Some((q, (sides, hungry))) = got {
            // 통과한 변이 많을수록, 조명 경계로 잘라 낸 변이 적을수록,
            // 동점이면 임계값이 높을수록(바탕을 덜 먹는 쪽) 좋다.
            let score = (sides, std::cmp::Reverse(hungry), t);
            if best.is_none_or(|(_, bs)| score > bs) {
                best = Some((q, score));
            }
            // 밝은 쪽(t0)만으로 네 변이 모두 종이·배경 경계면 확정한다 —
            // 낮은 후보는 같은 윤곽을 넓혀 되짚을 뿐이라 점수 경쟁을 건너뛴다.
            if sides == 4 && hungry == 0 {
                break;
            }
        }
    }
    best.map(|(q, _)| q)
}

/// 그림(휘도)에서 쪽 윤곽 네 점을 찾는다. 좌표는 0..1(왼위→오위→오아→왼아).
/// 종이가 없거나 판단 근거가 부족하면 `None`을 돌려준다.
pub fn detect_quad(w: usize, h: usize, gray: &[u8]) -> Option<Quad> {
    if w == 0 || h == 0 || gray.len() != w.checked_mul(h)? {
        return None;
    }
    let (dw, dh, small) = downscale_gray(w, h, gray);
    detect_small(dw, dh, &small)
}

/// 사진 JPEG에서 쪽 윤곽을 찾는다(shoot() 뒤 사진 기준 윤곽).
pub fn detect_quad_jpeg(bytes: &[u8]) -> Option<Quad> {
    let (w, h, rgb) = crate::dewarp::decode_jpeg(bytes)?;
    let gray = rgb_to_gray(&rgb);
    detect_quad(w, h, &gray)
}

/// 사진 JPEG를 원근 보정해 잘라 새 JPEG 바이트로 돌려준다(긴 변 ≤ `max_side`).
/// `quad`가 `None`이면 사진 전체를 축소해 돌려준다(윤곽 없음 → 사진 그대로).
/// 잘라 낼 수 없는 입력이면 `None`이다.
pub fn crop_jpeg(bytes: &[u8], quad: Option<Quad>, max_side: u32) -> Option<Vec<u8>> {
    let (w, h, rgb) = crate::dewarp::decode_jpeg(bytes)?;
    let (ow, oh, out) = match quad {
        None => downscale_area(w, h, &rgb, max_side as usize)?,
        Some(q) => warp_crop(w, h, &rgb, q, max_side as usize)?,
    };
    crate::dewarp::encode_jpeg(ow, oh, &out)
}

// ── 그림 준비 ────────────────────────────────────────────────────────────

/// 긴 변이 `DETECT_MAX_SIDE` 이하가 되게 정수 칸 평균으로 줄인 휘도 그림.
fn downscale_gray(w: usize, h: usize, gray: &[u8]) -> (usize, usize, Vec<u8>) {
    shrink_gray(w, h, gray, DETECT_MAX_SIDE)
}

/// 긴 변이 `max_side` 이하가 되게 정수 칸 평균으로 줄인 휘도 그림.
/// 미리보기 탐지(`downscale_gray`)와 Vision(기기)용 스틸 축소가 같이 쓴다.
pub(crate) fn shrink_gray(
    w: usize,
    h: usize,
    gray: &[u8],
    max_side: usize,
) -> (usize, usize, Vec<u8>) {
    let long = w.max(h);
    let f = long.div_ceil(max_side.max(1)).max(1);
    let dw = w.div_ceil(f);
    let dh = h.div_ceil(f);
    let mut small = vec![0u8; dw * dh];
    for sy in 0..dh {
        let y0 = sy * f;
        let y1 = (y0 + f).min(h);
        for sx in 0..dw {
            let x0 = sx * f;
            let x1 = (x0 + f).min(w);
            let mut sum = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += gray[y * w + x] as u64;
                }
            }
            small[sy * dw + sx] = (sum / ((y1 - y0) * (x1 - x0)) as u64) as u8;
        }
    }
    (dw, dh, small)
}

/// RGB → 휘도(`dewarp.rs`·`enhance.rs`와 같은 BT.601 무게).
pub(crate) fn rgb_to_gray(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3)
        .map(|p| ((77u32 * p[0] as u32 + 150 * p[1] as u32 + 29 * p[2] as u32 + 128) >> 8) as u8)
        .collect()
}

// ── 윤곽 탐지 내부 ───────────────────────────────────────────────────────

/// 3×3 박스 평균(경계 복제). 온스 임계값을 긋기 전 잡음을 누른다.
fn box_blur3(w: usize, h: usize, g: &[u8]) -> Vec<u8> {
    let at = |x: isize, y: isize| -> u8 {
        g[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize]
    };
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let xi = x as isize;
            let yi = y as isize;
            let mut s = 0u32;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    s += u32::from(at(xi + dx, yi + dy));
                }
            }
            out[y * w + x] = (s / 9) as u8;
        }
    }
    out
}

/// 온스(오츠) 임계값: 두 덩이 사이 분산을 가장 크게 하는 값.
fn otsu(hist: &[u32; 256]) -> u8 {
    let total: u64 = hist.iter().map(|&n| u64::from(n)).sum();
    if total == 0 {
        return 0;
    }
    let sum_all: u64 = hist.iter().enumerate().map(|(i, &n)| i as u64 * u64::from(n)).sum();
    let (mut sum_b, mut wb, mut best, mut thr) = (0u64, 0u64, -1.0f64, 0usize);
    for (t, &cnt) in hist.iter().enumerate() {
        wb += u64::from(cnt);
        if wb == 0 {
            continue;
        }
        let wf = total - wb;
        if wf == 0 {
            break;
        }
        sum_b += t as u64 * u64::from(cnt);
        let mb = sum_b as f64 / wb as f64;
        let mf = (sum_all - sum_b) as f64 / wf as f64;
        let between = wb as f64 * wf as f64 * (mb - mf).powi(2);
        if between > best {
            best = between;
            thr = t;
        }
    }
    thr as u8
}

/// 흰 종이를 가리는 임계값. 온스를 두 번 긋는다: 첫 온스가 어두운 바(종이의
/// 검은 글줄)와 밝은 무리를 가르면, 흰 바탕 위 흰 종이처럼 바탕도 밝을 때
/// 바탕이 종이에 섞인다. 그래서 첫 임계값 위의 밝은 무리 안에서 온스를 한 번
/// 더 긋고, 가른 양쪽이 모두 화면의 15% 이상일 때만 두 번째 값을 쓴다.
/// 한쪽이 작으면 첫 임계값이 맞다 — 종이 가장자리 되울림 화소를 다시 치지
/// 않게 하려는 것이다.
fn paper_threshold(hist: &[u32; 256]) -> u8 {
    let t1 = otsu(hist);
    let mut hist2 = [0u32; 256];
    let mut above = 0u64;
    for (v, &cnt) in hist.iter().enumerate().skip(usize::from(t1) + 1) {
        hist2[v] = cnt;
        above += u64::from(cnt);
    }
    let total: u64 = hist.iter().map(|&n| u64::from(n)).sum();
    // 밝은 무리가 화면의 30% 미만이면 첫 온스가 이미 종이만 가른 것이다.
    if total == 0 || above * 100 < total * 30 {
        return t1;
    }
    let t2 = otsu(&hist2);
    let below: u64 = hist2[..usize::from(t2)].iter().map(|&n| u64::from(n)).sum();
    // 아래쪽(바탕)과 위쪽(종이)이 모두 충분히 커야 다시 친 것이 의미가 있다.
    if below * 100 >= total * 15 && (above - below) * 100 >= total * 15 {
        t2.max(t1 + 8).min(254)
    } else {
        t1
    }
}

/// 온스를 세 무리로: 두 임계값 (ta, tb)으로 가를 때 무리 간 분산이 가장 큰 짝을
/// 완전 탐색으로 찾는다. 무리는 v ≤ ta · ta < v ≤ tb · tb < v 다(두 번 온스와
/// 같은 관례). 세 무리가 하나라도 빈 짝은 후보에서 뺀다.
fn otsu3(hist: &[u32; 256]) -> Option<(u8, u8)> {
    let total: u64 = hist.iter().map(|&n| u64::from(n)).sum();
    if total == 0 {
        return None;
    }
    let mut cn = [0u64; 257];
    let mut cs = [0u64; 257];
    for (v, &cnt) in hist.iter().enumerate() {
        cn[v + 1] = cn[v] + u64::from(cnt);
        cs[v + 1] = cs[v] + v as u64 * u64::from(cnt);
    }
    let mean = |s: u64, n: u64| if n == 0 { 0.0 } else { s as f64 / n as f64 };
    let grand = cs[256] as f64 / total as f64;
    let (mut best, mut out) = (-1.0f64, None);
    for ta in 0..255usize {
        for tb in ta + 1..256usize {
            let (n1, s1) = (cn[ta + 1], cs[ta + 1]);
            let (n2, s2) = (cn[tb + 1] - cn[ta + 1], cs[tb + 1] - cs[ta + 1]);
            let (n3, s3) = (cn[256] - cn[tb + 1], cs[256] - cs[tb + 1]);
            if n1 == 0 || n2 == 0 || n3 == 0 {
                continue;
            }
            let between = n1 as f64 * (mean(s1, n1) - grand).powi(2)
                + n2 as f64 * (mean(s2, n2) - grand).powi(2)
                + n3 as f64 * (mean(s3, n3) - grand).powi(2);
            if between > best {
                best = between;
                out = Some((ta as u8, tb as u8));
            }
        }
    }
    out
}

/// 값 구간 `[lo, hi]` 안에서 두 덩이 사이 분산을 가장 크게 하는 경계. 구간에
/// 골(어두운 바탕·그늘진 종이 사이)이 있으면 그 자리를 돌려준다. 구간이 비었거나
/// 경계가 구간 끝에 붙으면(한쪽 덩이가 비게 됨) `None`이다.
fn otsu_bounded(hist: &[u32; 256], lo: u8, hi: u8) -> Option<u8> {
    let (lo, hi) = (usize::from(lo), usize::from(hi));
    if lo >= hi {
        return None;
    }
    let total: u64 = hist[lo..=hi].iter().map(|&n| u64::from(n)).sum();
    if total == 0 {
        return None;
    }
    let sum_all: u64 = hist[lo..=hi].iter().enumerate().map(|(i, &n)| (lo + i) as u64 * u64::from(n)).sum();
    let (mut sum_b, mut wb, mut best, mut thr) = (0u64, 0u64, -1.0f64, lo);
    for t in lo..=hi {
        wb += u64::from(hist[t]);
        if wb == 0 {
            continue;
        }
        let wf = total - wb;
        if wf == 0 {
            break;
        }
        sum_b += t as u64 * u64::from(hist[t]);
        let mb = sum_b as f64 / wb as f64;
        let mf = (sum_all - sum_b) as f64 / wf as f64;
        let between = wb as f64 * wf as f64 * (mb - mf).powi(2);
        if between > best {
            best = between;
            thr = t;
        }
    }
    (thr > lo && thr < hi).then_some(thr as u8)
}

fn largest_component(w: usize, h: usize, bright: &[bool]) -> (Vec<bool>, usize) {
    let n = w * h;
    let mut label = vec![0u32; n];
    let mut sizes: Vec<usize> = vec![0];
    let mut stack: Vec<usize> = Vec::with_capacity(1024);
    for start in 0..n {
        if !bright[start] || label[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        label[start] = id;
        stack.clear();
        stack.push(start);
        let mut size = 0usize;
        while let Some(i) = stack.pop() {
            size += 1;
            let x = i % w;
            let y = i / w;
            let mut push = |j: usize| {
                if bright[j] && label[j] == 0 {
                    label[j] = id;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        sizes.push(size);
    }
    let best = (1..sizes.len()).max_by_key(|&i| sizes[i]).unwrap_or(0);
    let comp: Vec<bool> = label.iter().map(|&l| l == best as u32).collect();
    (comp, sizes.get(best).copied().unwrap_or(0))
}

/// 볼록 껍질(앤드류 단조 사슬). `frame_area`는 단순화 문지름의 기준(그림 넓이)이다.
fn convex_hull(pts: &[(f32, f32)], frame_area: f32) -> Vec<(f32, f32)> {
    let mut p = pts.to_vec();
    if p.len() < 3 {
        return p;
    }
    p.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| -> f32 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f32, f32)> = Vec::new();
    let mut upper: Vec<(f32, f32)> = Vec::new();
    for q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *q) <= 0.0 {
            lower.pop();
        }
        lower.push(*q);
    }
    for q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *q) <= 0.0 {
            upper.pop();
        }
        upper.push(*q);
    }
    lower.pop();
    upper.pop();
    let mut hull = lower;
    hull.extend(upper);
    // 껍질이 너무 많으면(둥근 모서리·계단) 문지름을 두 배씩 높여 줄인다.
    let diag = frame_area.sqrt();
    let mut step = HULL_SIMPLIFY_FRAC * diag;
    let mut simp = simplify_hull(&hull, step);
    while simp.len() > HULL_MAX_POINTS {
        step *= 2.0;
        simp = simplify_hull(&hull, step);
    }
    simp
}

/// 껍질에서 옆 점 잇는 선에 `min_dist`보다 가까운 점(거의 일직선)을 하나씩 걷어낸다.
fn simplify_hull(hull: &[(f32, f32)], min_dist: f32) -> Vec<(f32, f32)> {
    let mut v: Vec<(f32, f32)> = hull.to_vec();
    loop {
        if v.len() <= 4 {
            return v;
        }
        let n = v.len();
        let mut worst = f32::INFINITY;
        let mut wi = usize::MAX;
        for i in 0..n {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            let (dx, dy) = (c.0 - a.0, c.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            let d = if len < 1e-6 {
                ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
            } else {
                ((dx * (a.1 - b.1) - dy * (a.0 - b.0)).abs()) / len
            };
            if d < worst {
                worst = d;
                wi = i;
            }
        }
        if wi != usize::MAX && worst < min_dist {
            v.remove(wi);
        } else {
            return v;
        }
    }
}

/// 껍질의 가장 넓은 내접 사각형(볼록 순서 유지). 내각이 60–120°를 벗어나는
/// 후보는 건너뛴다. 껍질 점이 4개보다 적으면 `None`이다.
fn best_quad(hull: &[(f32, f32)]) -> Option<[(f32, f32); 4]> {
    let n = hull.len();
    if n < 4 {
        return None;
    }
    let mut best: Option<([(f32, f32); 4], f64)> = None;
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                for l in k + 1..n {
                    let q = [hull[i], hull[j], hull[k], hull[l]];
                    let area = quad_area(&q);
                    if area < 1.0 {
                        continue;
                    }
                    if quad_angles(&q).iter().any(|a| *a < ANGLE_MIN || *a > ANGLE_MAX) {
                        continue;
                    }
                    if best.is_none_or(|(_, ba)| area > ba) {
                        best = Some((q, area));
                    }
                }
            }
        }
    }
    best.map(|(q, _)| order_quad(q))
}

/// 껍질을 감싸는 사각형: 껍질 점들을 네 호로 나눠 각 호를 한 직선(주성분 맞춤)으로
/// 묶고, 이웃 직선끼리의 교점을 귀퉁이로 쓴다. 내접 방식(best_quad)과 달리 귀퉁이가
/// 껍질 위에 있을 필요가 없어 껍질 가장자리의 잡음 돌기가 진짜 귀퉁이를 밀어내지
/// 않는다 — 평평한 쪽에서 사선 절단이 나던 결함의 수리다. 후보는 볼록하고 네 내각이
/// 60–120°이며 넓이가 껍질의 0.6–1.25배인 것만 받고, 그 가운데 껍질 점이 자기 호의
/// 직선에서 떨어진 제곱 거리 합이 가장 작은 것(몸에 가장 붙는 감싸기)을 택한다.
/// 받을 후보가 없으면 `None` — 호출 곳이 내접 방식으로 내려간다.
fn wrap_quad(hull: &[(f32, f32)]) -> Option<[(f32, f32); 4]> {
    let m = hull.len();
    if m < 4 {
        return None;
    }
    // 순환 구간 [a..=b]의 점 수와 1·2차 모멘트를 O(1)에 내려 주는 접두 합.
    let mut ps = vec![(0u32, 0f64, 0f64, 0f64, 0f64, 0f64); m + 1];
    for (i, &(x, y)) in hull.iter().enumerate() {
        let (x, y) = (f64::from(x), f64::from(y));
        ps[i + 1] = (
            ps[i].0 + 1,
            ps[i].1 + x,
            ps[i].2 + y,
            ps[i].3 + x * x,
            ps[i].4 + y * y,
            ps[i].5 + x * y,
        );
    }
    let seg = |a: usize, b: usize| -> (u32, f64, f64, f64, f64, f64) {
        let (l, r) = (ps[a], ps[b + 1]);
        (r.0 - l.0, r.1 - l.1, r.2 - l.2, r.3 - l.3, r.4 - l.4, r.5 - l.5)
    };
    // 감기는 구간도 받는다(a > b이면 [a..=끝]과 [처음..=b]를 이어 붙인다).
    let arc = |a: usize, b: usize| -> (u32, f64, f64, f64, f64, f64) {
        if a <= b {
            return seg(a, b);
        }
        let (p, s) = (seg(a, m - 1), seg(0, b));
        (p.0 + s.0, p.1 + s.1, p.2 + s.2, p.3 + s.3, p.4 + s.4, p.5 + s.5)
    };
    // 모멘트 → 직선 n̂·p = c (주성분 방향의 수직선, 호 무게중심을 지난다).
    let line = |a: usize, b: usize| -> Option<(f64, f64, f64)> {
        let (n, sx, sy, sxx, syy, sxy) = arc(a, b);
        if n == 0 {
            return None;
        }
        let (mx, my) = (sx / f64::from(n), sy / f64::from(n));
        let cxx = sxx - f64::from(n) * mx * mx;
        let cyy = syy - f64::from(n) * my * my;
        let cxy = sxy - f64::from(n) * mx * my;
        let theta = 0.5 * f64::atan2(2.0 * cxy, cxx - cyy);
        let (nx, ny) = (-theta.sin(), theta.cos());
        Some((nx, ny, nx * mx + ny * my))
    };
    // 두 직선의 교점(거의 평행하면 실패).
    let isect =
        |(a1, b1, c1): (f64, f64, f64), (a2, b2, c2): (f64, f64, f64)| -> Option<(f32, f32)> {
            let det = a1 * b2 - b1 * a2;
            if det.abs() < 1e-9 {
                return None;
            }
            Some((((c1 * b2 - b1 * c2) / det) as f32, ((a1 * c2 - c1 * a2) / det) as f32))
        };
    let hull_area: f64 = (0..m)
        .map(|i| {
            let a = hull[i];
            let b = hull[(i + 1) % m];
            f64::from(a.0) * f64::from(b.1) - f64::from(b.0) * f64::from(a.1)
        })
        .sum::<f64>()
        .abs()
        / 2.0;
    if hull_area < 1.0 {
        return None;
    }
    let mut best: Option<([(f32, f32); 4], f64)> = None;
    for c0 in 0..m - 3 {
        for c1 in c0 + 1..m - 2 {
            for c2 in c1 + 1..m - 1 {
                for c3 in c2 + 1..m {
                    // 네 호 [c0..=c1] [c1..=c2] [c2..=c3] [c3..=c0] — 이웃 호가
                    // 귀퉁이 점을 나눠 갖는다(각 직선이 귀퉁이를 지나게 된다).
                    let [Some(l0), Some(l1), Some(l2), Some(l3)] =
                        [line(c0, c1), line(c1, c2), line(c2, c3), line(c3, c0)]
                    else {
                        continue;
                    };
                    let (Some(q0), Some(q1), Some(q2), Some(q3)) =
                        (isect(l3, l0), isect(l0, l1), isect(l1, l2), isect(l2, l3))
                    else {
                        continue;
                    };
                    let q = [q0, q1, q2, q3];
                    if !quad_convex(&q) {
                        continue;
                    }
                    if quad_angles(&q).iter().any(|a| *a < ANGLE_MIN || *a > ANGLE_MAX) {
                        continue;
                    }
                    let area = quad_area(&q);
                    if area < WRAP_AREA_MIN * hull_area || area > WRAP_AREA_MAX * hull_area {
                        continue;
                    }
                    // 껍질 점이 자기 호의 직선에서 떨어진 제곱 거리 합.
                    let ls = [l0, l1, l2, l3];
                    let cs = [c0, c1, c2, c3];
                    let mut err = 0.0f64;
                    for k in 0..4 {
                        let (nx, ny, c) = ls[k];
                        let mut i = cs[k];
                        loop {
                            let d = f64::from(nx) * f64::from(hull[i].0)
                                + f64::from(ny) * f64::from(hull[i].1)
                                - c;
                            err += d * d;
                            if i == cs[(k + 1) % 4] {
                                break;
                            }
                            i = (i + 1) % m;
                        }
                    }
                    if best.is_none_or(|(_, be)| err < be) {
                        best = Some((q, err));
                    }
                }
            }
        }
    }
    best.map(|(q, _)| order_quad(q))
}

/// 사각형 네 내각(도). 점 순서는 볼록 순서여야 한다. 찌그러진 사각형은 0을 돌려
/// 각 검사에서 걸리게 한다.
fn quad_angles(q: &[(f32, f32); 4]) -> [f64; 4] {
    let mut out = [0.0f64; 4];
    for i in 0..4 {
        let p = q[i];
        let (v1, v2) = (
            (q[(i + 3) % 4].0 - p.0, q[(i + 3) % 4].1 - p.1),
            (q[(i + 1) % 4].0 - p.0, q[(i + 1) % 4].1 - p.1),
        );
        let dot = v1.0 * v2.0 + v1.1 * v2.1;
        let m = (v1.0 * v1.0 + v1.1 * v1.1).sqrt() * (v2.0 * v2.0 + v2.1 * v2.1).sqrt();
        if m < 1e-9 {
            return [0.0; 4];
        }
        out[i] = f64::from(dot / m).clamp(-1.0, 1.0).acos().to_degrees();
    }
    out
}

/// 신발끈 공식의 넓이(절대값).
fn quad_area(q: &[(f32, f32); 4]) -> f64 {
    let mut s = 0.0f64;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        s += f64::from(a.0) * f64::from(b.1) - f64::from(b.0) * f64::from(a.1);
    }
    (s / 2.0).abs()
}

/// 사각형을 왼위(x+y 최소)에서 시작해 오위→오아→왼아 순서로 돌린다.
fn order_quad(mut q: [(f32, f32); 4]) -> [(f32, f32); 4] {
    let (mut start, mut best) = (0usize, f32::INFINITY);
    for (i, p) in q.iter().enumerate() {
        let s = p.0 + p.1;
        if s < best {
            best = s;
            start = i;
        }
    }
    q.rotate_left(start);
    // 둘째 점이 오른쪽(오위)이 되게 한다. 왼아가 둘째면 순서를 뒤집는다.
    if q[1].0 < q[3].0 {
        q.swap(1, 3);
    }
    q
}

/// 덩이 `comp`가 화면 테두리에 붙어 도는 비율: 테두리 네 모서리 줄에서 덩이가
/// 차지한 화소 수를 프레임 둘레(2·(dw+dh))로 나눈다. 테두리 줄 위의 덩이
/// 화소가 곧 테두리를 따라 도는 윤곽 길이라(1px 폭 줄) 별도의 윤곽 훑기가
/// 필요 없다. 종이가 온전히 화면 안에 있으면 0에 가깝다.
fn border_hug_frac(comp: &[bool], dw: usize, dh: usize) -> f64 {
    if dw < 2 || dh < 2 {
        return 1.0;
    }
    let mut on = 0u64;
    for x in 0..dw {
        if comp[x] {
            on += 1;
        }
        if comp[(dh - 1) * dw + x] {
            on += 1;
        }
    }
    for y in 0..dh {
        if comp[y * dw] {
            on += 1;
        }
        if comp[y * dw + dw - 1] {
            on += 1;
        }
    }
    on as f64 / (2 * (dw + dh)) as f64
}

/// 쿼드 네 변마다 경계 단차(변 안쪽·바깥쪽 `EDGE_OFFSET`px 떨어진 곳의 휘도
/// 차)와 바깥쪽 밝기를 변을 따라 `EDGE_SAMPLE_PX`px 간격으로 표집해 중앙값을
/// 돌려준다. 돌려값은 (단차 중앙값, 바깥쪽 밝기 중앙값, 맞은 표본 수) 셋이고,
/// 표본이 하나도 없는 변(테두리에 닿았거나 화면 밖으로 나간 변)은 단차 중앙값
/// −∞으로 못 통과한 변이 된다. 그림 밖으로 나가는 표본은 건너뛴다. 귀퉁이
/// 되울림이 단차를 흐리지 않게 변 양끝 `EDGE_T_MARGIN`씩은 표집에서 뺀다.
/// 덧뺀 값이 애매해도(0.5) 짝수 표본의 중앙값은 두 가운데 값의 평균을 쓴다.
fn side_edge_steps(q: &[(f32, f32); 4], dw: usize, dh: usize, img: &[u8]) -> [(f64, f64, u32); 4] {
    let mut out = [(0.0f64, 0.0f64, 0u32); 4];
    for (side, o) in out.iter_mut().enumerate() {
        let (a, b) = (q[side], q[(side + 1) % 4]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            o.0 = f64::NEG_INFINITY;
            continue;
        }
        // 변에 수직인 방향(안쪽·바깥쪽 짝을 만드는 데만 쓴다).
        let (nx, ny) = (-dy / len, dx / len);
        let samples = ((len * (1.0 - 2.0 * EDGE_T_MARGIN)) / EDGE_SAMPLE_PX).ceil().max(1.0) as usize;
        let mut vals: Vec<f64> = Vec::with_capacity(samples + 1);
        let mut outs: Vec<f64> = Vec::with_capacity(samples + 1);
        for k in 0..=samples {
            let t = EDGE_T_MARGIN + (1.0 - 2.0 * EDGE_T_MARGIN) * (k as f32 / samples as f32);
            let px = a.0 + dx * t;
            let py = a.1 + dy * t;
            // 옆짐만큼 떨어진 양쪽 점. 둘 중 하나라도 그림 밖이면 이 표본은 건너뛴다.
            let xi = (px + nx * EDGE_OFFSET).round() as isize;
            let xo = (px - nx * EDGE_OFFSET).round() as isize;
            let yi = (py + ny * EDGE_OFFSET).round() as isize;
            let yo = (py - ny * EDGE_OFFSET).round() as isize;
            if xi < 0 || xi >= dw as isize || yi < 0 || yi >= dh as isize {
                continue;
            }
            if xo < 0 || xo >= dw as isize || yo < 0 || yo >= dh as isize {
                continue;
            }
            let inside = img[yi as usize * dw + xi as usize];
            let outside = img[yo as usize * dw + xo as usize];
            vals.push(f64::from(inside) - f64::from(outside));
            outs.push(f64::from(outside));
        }
        if vals.is_empty() {
            o.0 = f64::NEG_INFINITY;
            continue;
        }
        let median = |v: &mut [f64]| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let m = v.len();
            if m % 2 == 1 { v[m / 2] } else { (v[m / 2 - 1] + v[m / 2]) / 2.0 }
        };
        o.0 = median(&mut vals);
        o.1 = median(&mut outs);
        o.2 = vals.len() as u32;
    }
    out
}


// ── 자르기 내부 ──────────────────────────────────────────────────────────

/// 사진 전체를 영역 평균으로 줄인다(quad 없는 자르기). 긴 변 ≤ `max_side`.
/// 이미 작으면 원본을 그대로 돌려준다(재부호화만 하지 않는다).
fn downscale_area(w: usize, h: usize, rgb: &[u8], max_side: usize) -> Option<(usize, usize, Vec<u8>)> {
    let long = w.max(h);
    if long == 0 || rgb.len() != w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    let max_side = max_side.max(1);
    if long <= max_side {
        return Some((w, h, rgb.to_vec()));
    }
    let ow = ((w as u64 * max_side as u64) / long as u64).max(1) as usize;
    let oh = ((h as u64 * max_side as u64) / long as u64).max(1) as usize;
    Some((ow, oh, area_resize(w, h, rgb, ow, oh)))
}

/// 임의 배율 영역 평균 리사이즈. 각 출력 화소가 덮는 입력 사각형과의 겹침 넓이로
/// 가중 평균한다(축소에서 계단·떨림이 없다).
pub(crate) fn area_resize(w: usize, h: usize, rgb: &[u8], ow: usize, oh: usize) -> Vec<u8> {
    let mut out = vec![0u8; ow * oh * 3];
    for oy in 0..oh {
        let fy0 = oy as f64 * h as f64 / oh as f64;
        let fy1 = (oy + 1) as f64 * h as f64 / oh as f64;
        let iy0 = fy0 as usize;
        let iy1 = ((fy1.ceil() as usize).min(h)).max(iy0 + 1);
        for ox in 0..ow {
            let fx0 = ox as f64 * w as f64 / ow as f64;
            let fx1 = (ox + 1) as f64 * w as f64 / ow as f64;
            let ix0 = fx0 as usize;
            let ix1 = ((fx1.ceil() as usize).min(w)).max(ix0 + 1);
            let (mut acc, mut wsum) = ([0.0f64; 3], 0.0f64);
            for y in iy0..iy1 {
                let wy = (fy1.min(y as f64 + 1.0) - fy0.max(y as f64)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                for x in ix0..ix1 {
                    let wx = (fx1.min(x as f64 + 1.0) - fx0.max(x as f64)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let wt = wx * wy;
                    let i = (y * w + x) * 3;
                    acc[0] += f64::from(rgb[i]) * wt;
                    acc[1] += f64::from(rgb[i + 1]) * wt;
                    acc[2] += f64::from(rgb[i + 2]) * wt;
                    wsum += wt;
                }
            }
            let o = (oy * ow + ox) * 3;
            if wsum > 0.0 {
                for c in 0..3 {
                    out[o + c] = (acc[c] / wsum).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    out
}

/// 쿼드(0..1)를 원근 보정해 잘라 편평한 RGB를 만든다. 출력 종횡비는 마주 보는
/// 변 길이의 평균으로 잰 실제 종이 비율이고, 긴 변은 `max_side`와
/// 원본 쿼드 긴 변 중 작은 쪽(원본보다 크게 늘리지 않는다).
fn warp_crop(w: usize, h: usize, rgb: &[u8], quad: Quad, max_side: usize) -> Option<(usize, usize, Vec<u8>)> {
    if w == 0 || h == 0 || rgb.len() != w.checked_mul(h)?.checked_mul(3)? {
        return None;
    }
    // 0..1 → 화소 좌표(잘라 내기).
    let mut q = [(0.0f32, 0.0f32); 4];
    for (dst, src) in q.iter_mut().zip(quad.iter()) {
        if !src.0.is_finite() || !src.1.is_finite() {
            return None;
        }
        *dst = (src.0.clamp(0.0, 1.0) * w as f32, src.1.clamp(0.0, 1.0) * h as f32);
    }
    // 볼록 사각형만 받는다(자기 교차 사각형은 의미 없는 그림이 된다).
    if !quad_convex(&q) {
        return None;
    }
    let width = (dist(q[0], q[1]) + dist(q[3], q[2])) / 2.0;
    let height = (dist(q[0], q[3]) + dist(q[1], q[2])) / 2.0;
    if width < 8.0 || height < 8.0 {
        return None;
    }
    let aspect = f64::from(width / height);
    let long = (width.max(height).ceil() as usize).min(max_side.max(1)).max(CROP_MIN_SIDE);
    let (ow, oh) = if aspect >= 1.0 {
        (long, ((long as f64 / aspect).round().max(1.0)) as usize)
    } else {
        (((long as f64 * aspect).round().max(1.0)) as usize, long)
    };
    // 출력 구석(0,0)… → 원본 화소 구석으로 가는 호모그래피.
    let dst = [
        (0.0, 0.0),
        (ow as f64 - 1.0, 0.0),
        (ow as f64 - 1.0, oh as f64 - 1.0),
        (0.0, oh as f64 - 1.0),
    ];
    let src: [(f64, f64); 4] = q.map(|(x, y)| (f64::from(x), f64::from(y)));
    let m = solve_homography(&dst, &src)?;
    let planes: [Vec<u8>; 3] = std::array::from_fn(|c| rgb.iter().skip(c).step_by(3).copied().collect());
    let mut out = vec![0u8; ow * oh * 3];
    for y in 0..oh {
        for x in 0..ow {
            let (u, v) = apply_homography(&m, x as f64, y as f64);
            for (c, plane) in planes.iter().enumerate() {
                out[(y * ow + x) * 3 + c] = sample_bicubic(plane, w, h, u as f32, v as f32);
            }
        }
    }
    Some((ow, oh, out))
}

/// 사각형이 볼록(한 방향으로만 도는)인지. 자기 교차·일직선 붕괴를 거절한다.
fn quad_convex(q: &[(f32, f32); 4]) -> bool {
    let mut sign = 0i32;
    for i in 0..4 {
        let (a, b, c) = (q[i], q[(i + 1) % 4], q[(i + 2) % 4]);
        let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if cross.abs() < 1e-6 {
            return false;
        }
        let s = i32::from(cross > 0.0) * 2 - 1;
        if sign == 0 {
            sign = s;
        } else if s != sign {
            return false;
        }
    }
    true
}

/// 두 점 사이 거리.
fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// 바이큐빅 채취(Catmull-Rom, a = −0.5 — OpenCV INTER_CUBIC과 같다). `dewarp.rs`
/// 쌍선형과 같은 자리에서 한 단 위의 보간이고 경계는 복제한다.
fn sample_bicubic(plane: &[u8], w: usize, h: usize, x: f32, y: f32) -> u8 {
    let xc = x.clamp(0.0, (w - 1) as f32);
    let yc = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (xc.floor() as usize, yc.floor() as usize);
    let (fx, fy) = (xc - x0 as f32, yc - y0 as f32);
    let mut wx = [0.0f32; 4];
    let mut wy = [0.0f32; 4];
    for k in 0..4 {
        wx[k] = cubic_weight(fx - (k as f32 - 1.0));
        wy[k] = cubic_weight(fy - (k as f32 - 1.0));
    }
    let mut acc = 0.0f32;
    for (ky, &vy) in wy.iter().enumerate() {
        if vy == 0.0 {
            continue;
        }
        let yy = (y0 as isize + ky as isize - 1).clamp(0, h as isize - 1) as usize;
        for (kx, &vx) in wx.iter().enumerate() {
            if vx == 0.0 {
                continue;
            }
            let xx = (x0 as isize + kx as isize - 1).clamp(0, w as isize - 1) as usize;
            acc += vy * vx * f32::from(plane[yy * w + xx]);
        }
    }
    acc.round().clamp(0.0, 255.0) as u8
}

/// 바이큐빅 커널 무게(a = −0.5).
fn cubic_weight(t: f32) -> f32 {
    let a = -0.5f32;
    let t = t.abs();
    if t <= 1.0 {
        (a + 2.0) * t * t * t - (a + 3.0) * t * t + 1.0
    } else {
        a * t * t * t - 5.0 * a * t * t + 8.0 * a * t - 4.0 * a
    }
}

/// 네 점 사이 호모그래피(3×3, 마지막 1). `from`의 구석 네 점이 `to`의 네 점으로
/// 가는 사상. 8원 연립을 가우스 소거(부분 피벗)로 풀고 특이하면 `None`이다.
fn solve_homography(from: &[(f64, f64); 4], to: &[(f64, f64); 4]) -> Option<[f64; 9]> {
    let mut a = [[0.0f64; 8]; 8];
    let mut b = [0.0f64; 8];
    for (i, (f, t)) in from.iter().zip(to.iter()).enumerate() {
        let r = 2 * i;
        a[r] = [f.0, f.1, 1.0, 0.0, 0.0, 0.0, -t.0 * f.0, -t.0 * f.1];
        b[r] = t.0;
        a[r + 1] = [0.0, 0.0, 0.0, f.0, f.1, 1.0, -t.1 * f.0, -t.1 * f.1];
        b[r + 1] = t.1;
    }
    let s = gauss8(&mut a, &mut b)?;
    Some([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], 1.0])
}

/// 호모그래피 적용. 분모가 0에 가까우면(출력 사각형 밖) 큰 값을 돌려 채취가
/// 가장자리 복제로 밀리게 한다.
fn apply_homography(m: &[f64; 9], x: f64, y: f64) -> (f64, f64) {
    let d = m[6] * x + m[7] * y + 1.0;
    if d.abs() < 1e-12 {
        return (f64::INFINITY, f64::INFINITY);
    }
    ((m[0] * x + m[1] * y + m[2]) / d, (m[3] * x + m[4] * y + m[5]) / d)
}

/// 8×8 연립(부분 피벗 가우스 소거). 특이하면 `None`.
fn gauss8(a: &mut [[f64; 8]; 8], b: &mut [f64; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let mut piv = col;
        for r in col + 1..8 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(piv, col);
        b.swap(piv, col);
        let d = a[col][col];
        for r in 0..8 {
            if r == col {
                continue;
            }
            let f = a[r][col] / d;
            if f == 0.0 {
                continue;
            }
            for c in col..8 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0f64; 8];
    for i in 0..8 {
        x[i] = b[i] / a[i][i];
        if !x[i].is_finite() {
            return None;
        }
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 늘 같은 의사 난수(박복선 LCG). 픽스처가 실행마다 같게 나온다.
    struct Lcg(u32);
    impl Lcg {
        fn new(seed: u32) -> Self {
            Lcg(seed)
        }
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) % n.max(1)
        }
    }

    /// 촬영 장면(휘도): 얼룩진 어두운 배경 위 흰 종이(원근로 뒤틀림). 종이 안에는
    /// 검은 글줄 막대를 깐다. `truth`는 0..1 구석(왼위→오위→오아→왼아)이다.
    fn scene(w: usize, h: usize, truth: &Quad, paper: u8, bg: u8, bg_noise: u32, seed: u32) -> Vec<u8> {
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        // 사상 방향은 사진 → 종이(역사상)다: 화소를 종이 좌표로 읽어 종이 안인지 본다.
        let m = solve_homography(&q, &unit).expect("쿼드 호모그래피");
        let mut rng = Lcg::new(seed);
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = apply_homography(&m, x as f64, y as f64);
                g[y * w + x] = if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                    // 종이: 흰 바탕에 검은 글줄 막대(가장자리 여백은 막대에서 뺀다).
                    let bar = ((v * 40.0) as i64 % 4 == 0) && u > 0.08 && u < 0.92;
                    paper.saturating_sub(if bar { 170 } else { 0 })
                } else {
                    bg.saturating_sub(rng.below(bg_noise) as u8)
                };
            }
        }
        g
    }

    /// 격자 쪽(휘도): 흰 바탕에 `rows`×`cols` 골(1px 선).
    fn grid_page(pw: usize, ph: usize, rows: usize, cols: usize) -> Vec<u8> {
        let mut g = vec![255u8; pw * ph];
        for r in 1..rows {
            let y = r * ph / rows;
            for x in 0..pw {
                g[y * pw + x] = 0;
            }
        }
        for c in 1..cols {
            let x = c * pw / cols;
            for y in 0..ph {
                g[y * pw + x] = 0;
            }
        }
        g
    }

    /// 매끈한 한 방향 밝기 그라데이션(위 `top`에서 아래 `bottom`(i32)까지).
    /// 종이 없는 흰 천장·벽을 비춘 프레임의 흉내다 — 위쪽 밝은 반쪽이 온스
    /// 임계값에서 덩이로 뭉치지만 실제 경계(단차)는 없다. 잡음은 ±`noise`.
    fn gradient_frame(w: usize, h: usize, top: i32, bottom: i32, noise: u32, seed: u32) -> Vec<u8> {
        let mut rng = Lcg::new(seed);
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            let t = y as f64 / (h as f64 - 1.0).max(1.0);
            let base = top as f64 + (bottom as f64 - top as f64) * t;
            for x in 0..w {
                let v = base - rng.below(noise * 2 + 1) as f64 + noise as f64;
                g[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 방사 비네트: 화면 가운데가 `center`로 가장 밝고 모서리로 `corner`까지
    /// 어두워진다(제곱 낙차). 조명이 얼굴을 비춘 벽·바닥의 흉내다.
    fn vignette_frame(w: usize, h: usize, center: i32, corner: i32, noise: u32, seed: u32) -> Vec<u8> {
        let mut rng = Lcg::new(seed);
        let (cx, cy) = ((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0);
        let rmax = (cx * cx + cy * cy).sqrt();
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let r = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt() / rmax;
                let base = center as f64 + (corner as f64 - center as f64) * r * r;
                let v = base - rng.below(noise * 2 + 1) as f64 + noise as f64;
                g[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 그라데이션 위 비네트: 한 방향 낙차에 방사 어둠이 곱해진 프레임
    /// (벽 그라데이션 + 카메라 비네트가 겹친 경우).
    fn gradient_vignette_frame(
        w: usize, h: usize, top: i32, bottom: i32, darken: f64, noise: u32, seed: u32,
    ) -> Vec<u8> {
        let mut rng = Lcg::new(seed);
        let (cx, cy) = ((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0);
        let rmax = (cx * cx + cy * cy).sqrt();
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            let t = y as f64 / (h as f64 - 1.0).max(1.0);
            let base = top as f64 + (bottom as f64 - top as f64) * t;
            for x in 0..w {
                let r = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt() / rmax;
                let v = base * (1.0 - darken * r * r) - rng.below(noise * 2 + 1) as f64 + noise as f64;
                g[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 평평한 쪽을 원근로 촬영한 사진(휘도)을 흉내 낸다. 사진 화소를 쪽 좌표로
    /// 사상해 가장 가까운 화소를 읽고, 쪽 밖은 얼룩진 배경으로 채운다.
    fn render_photo(page: &[u8], pw: usize, ph: usize, w: usize, h: usize, truth: &Quad, seed: u32) -> Vec<u8> {
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let corners = [(0.0, 0.0), (pw as f64 - 1.0, 0.0), (pw as f64 - 1.0, ph as f64 - 1.0), (0.0, ph as f64 - 1.0)];
        let m = solve_homography(&q, &corners).expect("사진→쪽 호모그래피");
        let mut rng = Lcg::new(seed);
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = apply_homography(&m, x as f64, y as f64);
                g[y * w + x] = if u >= 0.0 && v >= 0.0 && u <= (pw - 1) as f64 && v <= (ph - 1) as f64 {
                    let i = v.round() as usize * pw + u.round() as usize;
                    page[i]
                } else {
                    120u8.saturating_sub(rng.below(30) as u8)
                };
            }
        }
        g
    }

    /// 휘도 그림을 JPEG로 감싼다(실제 경로와 같게 압축을 거쳐 시험한다).
    fn jpeg_of_gray(w: usize, h: usize, g: &[u8]) -> Vec<u8> {
        let rgb: Vec<u8> = g.iter().flat_map(|v| [*v, *v, *v]).collect();
        crate::dewarp::encode_jpeg(w, h, &rgb).expect("인코딩")
    }

    /// JPEG을 다시 휘도로.
    fn gray_of_jpeg(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
        let (w, h, rgb) = crate::dewarp::decode_jpeg(bytes).expect("디코딩");
        (w, h, rgb_to_gray(&rgb))
    }

    /// 찾은 쿼드가 참 구석과 대각선 2% 이내인지(화소 좌표로 되돌려 잰다).
    fn assert_corners_close(w: usize, h: usize, got: &Quad, truth: &Quad) {
        let diag = ((w * w + h * h) as f64).sqrt();
        let tol = 0.02 * diag;
        for (g, t) in got.iter().zip(truth.iter()) {
            let dx = f64::from(g.0) * w as f64 - f64::from(t.0) * w as f64;
            let dy = f64::from(g.1) * h as f64 - f64::from(t.1) * h as f64;
            assert!(
                (dx * dx + dy * dy).sqrt() <= tol,
                "구석 {t:?}: 찾은 {g:?}, 오차 {:.1}px (허용 {tol:.1}px)",
                (dx * dx + dy * dy).sqrt()
            );
        }
    }

    /// 마주 보는 변 길이 평균으로 잰 종이 종횡비(자르기가 쓰는 것과 같은 식,
    /// 화소 좌표 기준).
    fn est_aspect(q: &Quad, w: usize, h: usize) -> f64 {
        let px: [(f64, f64); 4] = q.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let d = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
        let width = (d(px[0], px[1]) + d(px[3], px[2])) / 2.0;
        let height = (d(px[0], px[3]) + d(px[1], px[2])) / 2.0;
        width / height
    }

    // ── 탐지 ─────────────────────────────────────────────────────────────

    #[test]
    fn rotated_perspective_paper_is_found() {
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.12, 0.10), (0.86, 0.08), (0.90, 0.88), (0.10, 0.92)];
        let jpeg = jpeg_of_gray(w, h, &scene(w, h, &truth, 250, 120, 40, 7));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("돌린 종이를 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn low_contrast_paper_is_found() {
        // 흰 종이(250)를 밝은 회색 바탕(215±6)에 올린 저대비 경우.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.15, 0.12), (0.82, 0.09), (0.88, 0.85), (0.12, 0.90)];
        let jpeg = jpeg_of_gray(w, h, &scene(w, h, &truth, 250, 215, 12, 11));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("저대비 종이도 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn shadowed_part_of_page_is_found() {
        // 쪽의 오른쪽이 그늘(175)로 젹여 전역 온스에서 갈라져 나와도 쪽 전체를
        // 찾는다(실사진 10_1·41_1류 결함의 합성 재현 — 시도가 없으면 밝은 쪽만의
        // 쿼드가 되어 왼쪽 귀퉁이가 2% 안에 못 들어온다).
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.12, 0.10), (0.86, 0.08), (0.90, 0.88), (0.10, 0.92)];
        let mut g = scene(w, h, &truth, 250, 120, 40, 13);
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let m = solve_homography(&q, &unit).expect("호모그래피");
        for y in 0..h {
            for x in 0..w {
                let (u, v) = apply_homography(&m, x as f64, y as f64);
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) && u > 0.55 {
                    g[y * w + x] = 175;
                }
            }
        }
        let jpeg = jpeg_of_gray(w, h, &g);
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("그늘진 쪽도 전체를 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn noise_without_paper_is_none() {
        // 종이 없는 잡음만 있는 그림: 덩이가 15%를 넘지 못한다.
        let (w, h) = (480usize, 360usize);
        let mut rng = Lcg::new(3);
        let gray: Vec<u8> = (0..w * h).map(|_| (90 + rng.below(100)) as u8).collect();
        assert!(detect_quad(w, h, &gray).is_none(), "종이 없는 잡음에서는 None");
    }

    /// 바탕 `bg` 위에 글줄 종이를 원근으로 붙인다(합성 케이스용). 종이는 400×300에
    /// 여백 8%의 글줄 막대를 깔고, `truth`(0..1, 화면 밖도 됨)로 사상한다.
    fn paste_text_page(bg: &[u8], w: usize, h: usize, truth: &Quad, paper: u8, seed: u32) -> Vec<u8> {
        let (pw, ph) = (400usize, 300usize);
        let mut rng = Lcg::new(seed);
        let mut page = vec![paper; pw * ph];
        let mut y = 20usize;
        while y + 8 < ph - 10 {
            let mut x = 32usize;
            while x + 10 < pw - 32 {
                let seg = 30 + rng.below(90) as usize;
                for yy in y..y + 8 {
                    for xx in x..(x + seg).min(pw - 32) {
                        page[yy * pw + xx] = paper.saturating_sub(170);
                    }
                }
                x += seg + 10 + rng.below(30) as usize;
            }
            y += 22;
        }
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let corners = [(0.0, 0.0), (pw as f64 - 1.0, 0.0), (pw as f64 - 1.0, ph as f64 - 1.0), (0.0, ph as f64 - 1.0)];
        let m = solve_homography(&q, &corners).expect("사진→쪽 호모그래피");
        let mut g = bg.to_vec();
        for y in 0..h {
            for x in 0..w {
                let (u, v) = apply_homography(&m, x as f64, y as f64);
                if u >= 0.0 && v >= 0.0 && u <= (pw - 1) as f64 && v <= (ph - 1) as f64 {
                    g[y * w + x] = page[v.round() as usize * pw + u.round() as usize];
                }
            }
        }
        g
    }

    /// 왼쪽이 밝고(스툴) 오른쪽이 어두운 바탕. 밝은 쪽이 종이에 닿아 문턱을
    /// 넘으면 덩이에 합쳐진다 — iPhone 실측 BL 이탈(화면 밖 25%)의 합성 재현.
    fn split_frame(w: usize, h: usize, left: i32, right: i32, noise: u32, seed: u32) -> Vec<u8> {
        let mut rng = Lcg::new(seed);
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let t = x as f64 / w as f64;
                let edge = 1.0 / (1.0 + (-(t - 0.45) * 18.0).exp());
                let base = left as f64 * (1.0 - edge) + right as f64 * edge;
                let v = base - rng.below(noise * 2 + 1) as f64 + noise as f64;
                g[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 햇빛 받는 회색 원단(저대비 + 강한 질감): 종이(250)와 바탕(200±25).
    fn weave_frame(w: usize, h: usize, seed: u32) -> Vec<u8> {
        let mut rng = Lcg::new(seed);
        let mut g = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                let v = 200.0 + 18.0 * (x as f64 * 0.21).sin() * (y as f64 * 0.19).sin()
                    + rng.below(51) as f64
                    - 25.0;
                g[y * w + x] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
        g
    }

    /// 종이 안의 사진 블록: 쪽 좌표 (u0..u1, v0..v1)을 어둡게 덮는다.
    fn photo_block(g: &mut [u8], w: usize, h: usize, truth: &Quad, u0: f64, u1: f64, v0: f64, v1: f64, dark: u8) {
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let m = solve_homography(&q, &unit).expect("쿼드 호모그래피");
        for y in 0..h {
            for x in 0..w {
                let (u, v) = apply_homography(&m, x as f64, y as f64);
                if (u0..=u1).contains(&u) && (v0..=v1).contains(&v) {
                    g[y * w + x] = dark;
                }
            }
        }
    }

    /// 찾은 쿼드가 프레임에 고정한 참 구석과 대각선 2% 이내인지. 화면 밖으로
    /// 삐져나온 쪽(경계 접촉)은 잘라내기가 쓰는 고정 값을 잰다.
    fn assert_corners_close_clamped(w: usize, h: usize, got: &Quad, truth: &Quad) {
        let clamped: Quad = truth.map(|(x, y)| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)));
        assert_corners_close(w, h, got, &clamped);
    }

    #[test]
    fn bright_bg_beside_page_is_found() {
        // 왼쪽 밝은 스툴(170)이 종이에 닿아도 종이(t0 후보)가 이긴다. 후보 경쟁
        // 도입 전에는 스툴까지 합친 덩이의 왼쪽 변이 화면 테두리에 붙어 BL이
        // 화면 밖으로 25% 빗나갔다(iPhone 실측 재현).
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.26, 0.14), (0.82, 0.17), (0.80, 0.86), (0.24, 0.84)];
        let bg = split_frame(w, h, 170, 60, 12, 41);
        let jpeg = jpeg_of_gray(w, h, &paste_text_page(&bg, w, h, &truth, 245, 42));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("밝은 바탕 옆 종이를 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn deep_shadow_over_page_is_found() {
        // 쪽의 3분의 2가 짙은 그늘(0.45배): 밝은 쪽만으로는 15%에 못 미쳐
        // 그늘 포함 후보(tm)가 살린다. 후보 경쟁 도입 전에는 MISS였다.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.14, 0.14), (0.84, 0.11), (0.89, 0.87), (0.11, 0.90)];
        let bg = split_frame(w, h, 70, 70, 28, 43);
        let mut g = paste_text_page(&bg, w, h, &truth, 245, 44);
        for y in 0..h {
            for x in 0..w {
                if x + y > (w + h) * 3 / 10 {
                    g[y * w + x] = (f64::from(g[y * w + x]) * 0.45).round() as u8;
                }
            }
        }
        let jpeg = jpeg_of_gray(w, h, &g);
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("깊은 그늘의 쪽을 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn half_shadow_prefers_full_page() {
        // 오른쪽 절반이 그늘(0.68배): 밝은 쪽만 잘라 낸 후보(그늘 경계를 변으로
        // 씀)보다 쪽 전체 후보가 이겨야 한다. 바깥쪽 밝기 검사와 조명 경계
        // 감점이 없으면 밝은 쪽이 이겼다(35% 빗나감).
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.14, 0.14), (0.84, 0.11), (0.89, 0.87), (0.11, 0.90)];
        let bg = split_frame(w, h, 70, 70, 28, 45);
        let mut g = paste_text_page(&bg, w, h, &truth, 245, 46);
        for y in 0..h {
            for x in (w * 45 / 100)..w {
                g[y * w + x] = (f64::from(g[y * w + x]) * 0.68).round() as u8;
            }
        }
        let jpeg = jpeg_of_gray(w, h, &g);
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("반그늘 쪽 전체를 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn border_touching_page_is_found() {
        // 쪽이 화면 오른쪽 밖으로 삐져나옴: 보이는 경계 교차점에 귀퉁이를 둔다.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.22, 0.10), (1.04, 0.17), (1.02, 0.90), (0.20, 0.87)];
        let bg = split_frame(w, h, 70, 70, 28, 47);
        let jpeg = jpeg_of_gray(w, h, &paste_text_page(&bg, w, h, &truth, 245, 48));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("경계에 닿은 쪽을 찾아야 한다");
        assert_corners_close_clamped(w2, h2, &got, &truth);
    }

    #[test]
    fn page_with_photo_block_is_found() {
        // 쪽 안의 큰 어두운 사진 블록(쪽의 4분의 1)이 마스크를 갈라도
        // 여백으로 이어진 덩이가 쪽 전체를 덮는다.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.14, 0.14), (0.84, 0.11), (0.89, 0.87), (0.11, 0.90)];
        let bg = split_frame(w, h, 70, 70, 28, 49);
        let mut g = paste_text_page(&bg, w, h, &truth, 245, 50);
        photo_block(&mut g, w, h, &truth, 0.25, 0.75, 0.35, 0.65, 25);
        let jpeg = jpeg_of_gray(w, h, &g);
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("사진 블록이 든 쪽을 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn rotated_page_is_found() {
        // 30° 남짓 돌아간 쪽.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.28, 0.23), (0.72, 0.14), (0.80, 0.70), (0.38, 0.80)];
        let bg = split_frame(w, h, 70, 70, 28, 51);
        let jpeg = jpeg_of_gray(w, h, &paste_text_page(&bg, w, h, &truth, 245, 52));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("돌아간 쪽을 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn sunlit_fabric_low_contrast_is_found() {
        // 햇빛 받는 회색 원단(200±25) 위 흰 종이: 저대비 + 강한 질감.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.15, 0.13), (0.83, 0.10), (0.87, 0.86), (0.13, 0.89)];
        let bg = weave_frame(w, h, 53);
        let jpeg = jpeg_of_gray(w, h, &paste_text_page(&bg, w, h, &truth, 245, 54));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        let got = detect_quad(w2, h2, &gray).expect("햇빛 원단 위 종이를 찾아야 한다");
        assert_corners_close(w2, h2, &got, &truth);
    }

    #[test]
    fn sunlit_fabric_without_paper_is_none() {
        // 종이 없는 햇빛 원단: 밝은 덩이가 생겨도 실제 경계가 없어 걸러진다.
        let (w, h) = (480usize, 360usize);
        let jpeg = jpeg_of_gray(w, h, &weave_frame(w, h, 55));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        assert!(detect_quad(w2, h2, &gray).is_none(), "종이 없는 원단은 None");
    }

    #[test]
    fn featureless_gradient_wall_is_none() {
        // 종이 없는 흰 천장·벽(위가 밝고 아래로 어두워지는 그라데이션): 위쪽
        // 밝은 반쪽이 온스 덩이로 뭉치지만 실제 경계(밝기 단차)가 없어 걸러진다.
        // Mi 8 실측 grad.jpg(흰 벽 그라데이션)의 합성 재현 — 수리 전에는 위쪽
        // 반쪽을 덮는 쿼드가 나왔다(테두리 절반 넘게 붙고 단차 없음).
        let (w, h) = (480usize, 360usize);
        let jpeg = jpeg_of_gray(w, h, &gradient_frame(w, h, 200, 90, 6, 21));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        assert!(detect_quad(w2, h2, &gray).is_none(), "그라데이션 벽은 None");
    }

    #[test]
    fn featureless_radial_vignette_is_none() {
        // 가운데가 밝고 모서리로 어두워지는 비네트: 가운데 밝은 덩이가 생기지만
        // 사각형 네 변을 가로지르는 밝기 단계가 없어 걸러진다(합성 실측
        // synth-grad.jpg 재현).
        let (w, h) = (480usize, 360usize);
        let jpeg = jpeg_of_gray(w, h, &vignette_frame(w, h, 235, 100, 6, 25));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        assert!(detect_quad(w2, h2, &gray).is_none(), "비네트는 None");
    }

    #[test]
    fn gradient_with_vignette_is_none() {
        // 한 방향 그라데이션에 방사 비네트가 겹친 경우도 마찬가지다.
        let (w, h) = (480usize, 360usize);
        let jpeg = jpeg_of_gray(w, h, &gradient_vignette_frame(w, h, 200, 90, 0.35, 6, 27));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        assert!(detect_quad(w2, h2, &gray).is_none(), "그라데이션+비네트는 None");
    }

    #[test]
    fn too_small_paper_is_none() {
        // 화면의 15%보다 작은 종이는 거절한다.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.40, 0.42), (0.62, 0.40), (0.64, 0.58), (0.42, 0.60)];
        let jpeg = jpeg_of_gray(w, h, &scene(w, h, &truth, 250, 120, 40, 5));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        assert!(detect_quad(w2, h2, &gray).is_none(), "작은 종이는 None");
    }

    #[test]
    fn sharp_keystone_is_rejected() {
        // 넓이는 충분하지만 모서리 각이 60° 아래인 사다꼴(비스듬히 본 종이)은 거절한다.
        let (w, h) = (480usize, 360usize);
        let truth: Quad = [(0.02, 0.05), (0.98, 0.02), (0.60, 0.50), (0.02, 0.98)];
        let jpeg = jpeg_of_gray(w, h, &scene(w, h, &truth, 250, 120, 40, 9));
        let (w2, h2, gray) = gray_of_jpeg(&jpeg);
        // 참 구석의 내각을 먼저 확인한다(시험이 각 규칙을 노리는지).
        let px: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x) * w as f64, f64::from(y) * h as f64));
        let angles = quad_angles(&px.map(|(x, y)| (x as f32, y as f32)));
        assert!(angles.iter().any(|a| *a < ANGLE_MIN as f64), "픽스처 각이 60° 아래여야 한다: {angles:?}");
        assert!(detect_quad(w2, h2, &gray).is_none(), "꺾인 사다꼴은 None");
    }

    #[test]
    fn stool_scene_page_is_found_through_jpeg() {
        // 사용자 제보 장면(어두운 회색 스툴 위 흰 A4, 고대비): 세로 사진에 쪽이
        // 화면 절반을 차지하고 원근으로 삐뚤어졌다. 촬영·자르기 경로와 같은
        // JPEG → detect_quad_jpeg(사진 기준 윤곽) → crop_jpeg(찾은 쿼드) 전 과정을 돈다.
        let (w, h) = (480usize, 640usize);
        let truth: Quad = [(0.20, 0.12), (0.82, 0.16), (0.78, 0.90), (0.15, 0.94)];
        let jpeg = jpeg_of_gray(w, h, &scene(w, h, &truth, 250, 70, 60, 7));
        let got = detect_quad_jpeg(&jpeg).expect("스툴 위 A4를 찾아야 한다");
        assert_corners_close(w, h, &got, &truth);
        // 찾은 쿼드로 자르면 참 종횡비와 3% 이내여야 한다(쪽만 잘려야 한다).
        let out = crop_jpeg(&jpeg, Some(got), 2000).expect("자르기");
        let (ow, oh, _) = gray_of_jpeg(&out);
        let aspect = est_aspect(&truth, w, h);
        let got_aspect = ow as f64 / oh as f64;
        assert!(
            (got_aspect / aspect - 1.0).abs() <= 0.03,
            "종횡비: {ow}×{oh} = {got_aspect:.3}, 기대 {aspect:.3}"
        );
    }

    #[test]
    fn shrink_gray_matches_detect_scale_and_box_average() {
        // 긴 변이 한도 이하면 그대로(미리보기 탐지와 같은 길).
        let g: Vec<u8> = (0..12u8).collect();
        let (dw, dh, out) = shrink_gray(4, 3, &g, 480);
        assert_eq!((dw, dh), (4, 3));
        assert_eq!(out, g);
        // 4×4를 긴 변 2로: 2×2 칸 평균(0,1,4,5→2 · 2,3,6,7→4 · …).
        let g4: Vec<u8> = (0..16u8).collect();
        let (dw, dh, out) = shrink_gray(4, 4, &g4, 2);
        assert_eq!((dw, dh), (2, 2));
        assert_eq!(out, vec![2u8, 4, 10, 12]);
        // 홀수 5×3을 긴 변 2로: 칸 3이라 2×1, 셀은 3×3·2×3 평균.
        let g5: Vec<u8> = (0..15u8).collect();
        let (dw, dh, out) = shrink_gray(5, 3, &g5, 2);
        assert_eq!((dw, dh), (2, 1));
        assert_eq!(out, vec![6u8, 8]);
    }

    #[test]
    fn wrap_quad_hugs_a_bumpy_hull() {
        // 직사각형 껍질의 윗변 가운데로 점 하나가 튀어나온 껍질: 감싸는 사각형은
        // 돌기를 접어 직사각형에 몸을 붙린다 — 사선으로 잘라 먹지 않는다(내접
        // 방식이 평평한 쪽에서 귀퉁이를 잘라 내던 결함의 껍질 단위 재현).
        let hull = [(0.0f32, 0.0), (100.0, 0.0), (100.0, 100.0), (50.0, 110.0), (0.0, 100.0)];
        let q = wrap_quad(&hull).expect("감싸는 사각형");
        let want = [(0.0f32, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        for (g, t) in q.iter().zip(want.iter()) {
            let d = ((g.0 - t.0).powi(2) + (g.1 - t.1).powi(2)).sqrt();
            assert!(d <= 5.0, "귀퉁이 {t:?}에서 {d:.1}px 떨어진 {g:?}");
        }
    }

    #[test]
    fn degenerate_inputs_are_none() {
        assert!(detect_quad(0, 0, &[]).is_none());
        assert!(detect_quad(4, 4, &[0u8; 9]).is_none(), "길이가 어긋나면 None");
        assert!(detect_quad_jpeg(b"not a jpeg").is_none());
        let (w, h) = (64usize, 64usize);
        let gray = vec![255u8; w * h];
        // 온통 밝은 그림: 배경이 없어 밝기 차 검사에서 걸린다.
        assert!(detect_quad(w, h, &gray).is_none(), "배경 없는 단색은 None");
    }

    #[test]
    fn homography_roundtrip_hits_corners() {
        let truth: Quad = [(0.12, 0.10), (0.86, 0.08), (0.90, 0.88), (0.10, 0.92)];
        let unit = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
        let q: [(f64, f64); 4] = truth.map(|(x, y)| (f64::from(x), f64::from(y)));
        let m = solve_homography(&unit, &q).expect("풀이");
        for (u, t) in unit.iter().zip(q.iter()) {
            let p = apply_homography(&m, u.0, u.1);
            assert!((p.0 - t.0).abs() < 1e-9 && (p.1 - t.1).abs() < 1e-9, "{u:?} → {p:?} ≠ {t:?}");
        }
    }

    // ── 자르기 ───────────────────────────────────────────────────────────

    /// 기대 자리 ±`tol` 안의 가장 어두운 곳. 어두운 골(선)이 없으면 `None`.
    fn dark_pos(vals: &[u8], center: f64, tol: f64) -> Option<usize> {
        let lo = ((center - tol).round() as isize).max(0) as usize;
        let hi = ((center + tol).round() as isize).min(vals.len() as isize - 1) as usize;
        let (mut best, mut bi) = (u8::MAX, usize::MAX);
        for (i, &v) in vals.iter().enumerate().take(hi + 1).skip(lo) {
            if v < best {
                best = v;
                bi = i;
            }
        }
        (best < 200).then_some(bi)
    }

    #[test]
    fn crop_grid_page_straightens_lines_and_keeps_aspect() {
        let (pw, ph) = (400usize, 300usize);
        let page = grid_page(pw, ph, 8, 6);
        let truth: Quad = [(0.12, 0.14), (0.87, 0.10), (0.91, 0.86), (0.11, 0.90)];
        let photo = render_photo(&page, pw, ph, 640, 480, &truth, 13);
        let jpeg = jpeg_of_gray(640, 480, &photo);
        let out = crop_jpeg(&jpeg, Some(truth), 2000).expect("자르기");
        let (ow, oh, gray_out) = gray_of_jpeg(&out);
        // 종횡비: 마주 보는 변 평균 비율과 3% 이내.
        let aspect = est_aspect(&truth, 640, 480);
        let got_aspect = ow as f64 / oh as f64;
        assert!(
            (got_aspect / aspect - 1.0).abs() <= 0.03,
            "종횡비: {ow}×{oh} = {got_aspect:.3}, 기대 {aspect:.3}"
        );
        assert!(ow.max(oh) <= 2000, "긴 변 한도");
        // 골 위치: 기대 자리 ±3px 창에서 가장 어두운 곳이 ±3px 안에 있다.
        // JPEG 되울림과 바이큐빅이 골을 2px 남짓 밀 수 있다(고정 픽스처라 흔들리지 않는다).
        let col: Vec<u8> = (0..oh).map(|y| gray_out[y * ow + ow / 2]).collect();
        for r in [2usize, 4, 6] {
            let expect = (r * ph) as f64 / 8.0 * (oh as f64 - 1.0) / (ph as f64 - 1.0);
            let got = dark_pos(&col, expect, 3.0).unwrap_or_else(|| panic!("행 {r} 골이 {expect:.1} 근처에 없다"));
            assert!((got as f64 - expect).abs() <= 3.0, "행 {r}: {got} ≠ {expect:.1}");
        }
        let row: Vec<u8> = (0..ow).map(|x| gray_out[(oh / 2) * ow + x]).collect();
        for c in [2usize, 4] {
            let expect = (c * pw) as f64 / 6.0 * (ow as f64 - 1.0) / (pw as f64 - 1.0);
            let got = dark_pos(&row, expect, 3.0).unwrap_or_else(|| panic!("열 {c} 골이 {expect:.1} 근처에 없다"));
            assert!((got as f64 - expect).abs() <= 3.0, "열 {c}: {got} ≠ {expect:.1}");
        }
        // 곧음: 같은 행 골을 왼쪽·오른쪽에서 재면 2px 안에서 같다.
        let expect4 = 4.0 * ph as f64 / 8.0 * (oh as f64 - 1.0) / (ph as f64 - 1.0);
        let at = |x: usize| -> f64 {
            let vals: Vec<u8> = (0..oh).map(|y| gray_out[y * ow + x]).collect();
            dark_pos(&vals, expect4, 3.0).map(|p| p as f64).unwrap_or(-1.0)
        };
        let (a, b) = (at(ow / 5), at(ow * 4 / 5));
        assert!(a >= 0.0 && b >= 0.0 && (a - b).abs() <= 2.0, "행 골이 휘었다: {a:.1} vs {b:.1}");
    }

    #[test]
    fn crop_without_quad_downscales() {
        let (w, h) = (640usize, 480usize);
        let mut g = vec![200u8; w * h];
        g[100 * w + 100] = 0;
        let jpeg = jpeg_of_gray(w, h, &g);
        let out = crop_jpeg(&jpeg, None, 480).expect("축소");
        let (ow, oh, _) = gray_of_jpeg(&out);
        assert_eq!((ow, oh), (480, 360), "긴 변은 한도에 붙고 종횡비는 유지");
        // 이미 작은 그림은 그대로다.
        let small = jpeg_of_gray(64, 48, &vec![128u8; 64 * 48]);
        let out2 = crop_jpeg(&small, None, 2000).expect("작은 자르기");
        let (w2, h2, _) = gray_of_jpeg(&out2);
        assert_eq!((w2, h2), (64, 48), "작은 입력은 크기 그대로");
    }

    #[test]
    fn crop_rejects_broken_quads() {
        let (w, h) = (64usize, 64usize);
        let jpeg = jpeg_of_gray(w, h, &vec![128u8; w * h]);
        // 자기 교차(나비넥) 사각형.
        let bowtie: Quad = [(0.1, 0.1), (0.9, 0.9), (0.1, 0.9), (0.9, 0.1)];
        assert!(crop_jpeg(&jpeg, Some(bowtie), 2000).is_none(), "자기 교차는 None");
        let mut nan = bowtie;
        nan[2] = (f32::NAN, 0.5);
        assert!(crop_jpeg(&jpeg, Some(nan), 2000).is_none(), "NaN 구석은 None");
        assert!(crop_jpeg(b"not a jpeg", None, 2000).is_none(), "깨진 JPEG은 None");
    }

    // ── 실사진 판정: DocUNet 133장, 저장소 밖 폴더. ─────────────────────

    /// 육안 판정용: 그림에 쿼드 윤곽을 초록 굵은 선으로 그린다.
    fn draw_quad(rgb: &mut [u8], w: usize, h: usize, q: &Quad, half: i32) {
        let pts: [(f32, f32); 4] = q.map(|(x, y)| (x * w as f32, y * h as f32));
        for i in 0..4 {
            let (a, b) = (pts[i], pts[(i + 1) % 4]);
            let steps = (dist(a, b) * 2.0).ceil() as usize;
            for s in 0..=steps {
                let t = s as f32 / steps.max(1) as f32;
                let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                for dy in -half..=half {
                    for dx in -half..=half {
                        let (xi, yi) = (x as i32 + dx, y as i32 + dy);
                        if xi < 0 || yi < 0 || xi >= w as i32 || yi >= h as i32 {
                            continue;
                        }
                        let o = (yi as usize * w + xi as usize) * 3;
                        rgb[o] = 0;
                        rgb[o + 1] = 230;
                        rgb[o + 2] = 60;
                    }
                }
            }
        }
    }

    /// DocUNet 실사진에서 윤곽 찾기를 돌려 판정 그림을 남긴다.
    /// `DW_QUAD_DIR`(사진 폴더)·`DW_QUAD_OUT`(출력 폴더)가 필요하다. 사진마다
    /// `<이름>-quad.jpg`(윤곽)·`<이름>-crop.jpg`(자른 쪽)를 쓰고, 못 찾은 사진은
    /// `<이름>-none.jpg`로 복사한다. 프레임당 시간도 같이 찍는다.
    /// `cargo test --release --lib probe_quad -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn probe_quad() {
        let dir = std::path::PathBuf::from(std::env::var("DW_QUAD_DIR").expect("DW_QUAD_DIR"));
        let out_dir = std::path::PathBuf::from(std::env::var("DW_QUAD_OUT").expect("DW_QUAD_OUT"));
        std::fs::create_dir_all(&out_dir).expect("출력 폴더");
        let mut files: Vec<_> = std::fs::read_dir(&dir).expect("DW_QUAD_DIR 폴더").flatten().map(|e| e.path()).collect();
        files.sort();
        let (mut found, mut total, mut ms_sum) = (0usize, 0usize, 0.0f64);
        for f in files {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.to_lowercase().ends_with(".jpg") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&f) else { continue };
            let Some((w, h, rgb)) = crate::dewarp::decode_jpeg(&bytes) else {
                println!("{name} skip: decode");
                continue;
            };
            let gray = rgb_to_gray(&rgb);
            let t = std::time::Instant::now();
            let quad = detect_quad(w, h, &gray);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            total += 1;
            ms_sum += ms;
            let stem = name.split_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| name.clone());
            match quad {
                Some(q) => {
                    found += 1;
                    let mut marked = rgb.clone();
                    draw_quad(&mut marked, w, h, &q, 2);
                    if let Some(j) = crate::dewarp::encode_jpeg(w, h, &marked) {
                        let _ = std::fs::write(out_dir.join(format!("{stem}-quad.jpg")), j);
                    }
                    if let Some(crop) = crop_jpeg(&bytes, Some(q), 2000) {
                        let _ = std::fs::write(out_dir.join(format!("{stem}-crop.jpg")), crop);
                    }
                }
                None => {
                    let _ = std::fs::write(out_dir.join(format!("{stem}-none.jpg")), &bytes);
                }
            }
            let quad_s = quad
                .map(|q| q.iter().map(|p| format!("({:.3},{:.3})", p.0, p.1)).collect::<Vec<_>>().join(" "))
                .unwrap_or_else(|| "-".to_string());
            println!("{name} {w}x{h} detect_ms={ms:.1} quad={quad_s}");
        }
        let pct = if total > 0 { found as f64 / total as f64 * 100.0 } else { 0.0 };
        let avg = if total > 0 { ms_sum / total as f64 } else { 0.0 };
        println!("FOUND {found}/{total} ({pct:.1}%)  avg_detect_ms={avg:.2}");
    }

}
