//! 종이 스캔 다듬기: 편 뒤 남는 그늘·조명 얼룩·색조를 지우고 글자를 또렷하게 한다.
//!
//! 순서 다섯: ① 타일 90분위로 종이 바탕색 추정(사진·어두운 가장자리는 종이에서 빼고
//! 이웃 값으로 채운다) ② 바탕색을 목표 흰색으로 나눠 조명·색조를 보정한다(빨간 도장은
//! 빨강으로 남는다) ③ 어두운 끝(잉크)을 늘리는 톤 곡선 ④ 밝기만 언샵 ⑤ 쪽 왼쪽·
//! 오른쪽·아래 가장자리에 닿은 살색 덩이(책을 펼쳐 잡은 엄지)를 종이색으로 채운다
//! (잉크·삽화·쪽 한가운데 살색은 그대로 둔다). 기계 학습도 새 의존성도 없다.
//! 입력·출력은 RGB8 인터리브(크기는 그대로)이고, 어느 입력에서도 패닉하지 않는다.
//! iOS·Android 양쪽에서 같은 코드로 돈다.

// ── 상수: DocUNet 실문서 133장 시트로 정했다. ──────────────────────────────
/// 타일 한 변 = 긴 변 ÷ 이 값(최소 MIN_TILE). 종이 여백 하나를 덮을 만큼 커야
/// 잉크를 바탕으로 셈에 섞지 않는다.
const TILE_DIV: usize = 24;
/// 타일 한 변 최소(px).
const MIN_TILE: usize = 16;
/// 이보다 작은 쪽은 다듬지 않고 그대로 돌려보낸다.
const MIN_SIDE: usize = 16;
/// 바탕 추정 분위(타일별·채널별). 잉크가 타일의 10%를 넘지 않는 한 종이를 가리킨다.
const PAPER_PCT: u32 = 90;
/// 보정 목표 흰색. 255까지 다다닥하면 JPEG에서 하늘이 튀므로 조금 남긴다.
const TARGET: f32 = 245.0;
/// 채널별 이득 한계. 어두운 사진을 하얗게 밀어 올리지 않게 한다.
const GAIN_MIN: f32 = 0.8;
const GAIN_MAX: f32 = 3.0;
/// 종이 판정(밝기): 타일 밝기가 페이지 종이 밝기보다 이만큼 어두우면 종이가 아니다.
const NONPAPER_LUMA: f32 = 55.0;
/// 종이 판정(색 순도): 타일 순도가 페이지 흔한 순도보다 이만큼 크면 종이가 아니다.
/// 캐스트가 강한 쪽은 종이 자체에도 순도가 있으니 절대값 대신 페이지 기준으로 잰다.
const NONPAPER_SAT: f32 = 35.0;
/// 페이지 종이 밝기(타일 밝기 분위). 종이 타일이 다수인 쪽 기준으로 잡는다.
const PAGE_PCT: f64 = 0.7;
/// 페이지 종이 밝기가 이보다 어두우면 밝은 종이가 아니다(검은 바탕 쪽). 다듬지 않는다.
const DARK_PAGE_LUMA: f32 = 90.0;
/// 잉크 대비: 어두운 끝 분위(보정 뒤 밝기 히스토그램).
const BLACK_PCT: f64 = 0.015;
/// 잉크 대비: 어두운 끝 상한. 새하거나 한결같은 그림에서 잉크가 없어도
/// 종이를 새까만 곡선으로 밀지 않게 한다. 크면 사진 중간톤을 깎아 먹는다.
const BLACK_MAX: f64 = 40.0;
/// 잉크 대비: 미드톤을 누르는 감마(1이면 끔). 흰 종이는 거의 그대로 둔다.
const INK_GAMMA: f64 = 1.10;
/// 선명화 세기.
const SHARP_AMOUNT: f32 = 0.6;
/// 선명화 임계(밝기 단계). 이하의 미세 차이는 종이 잡음이라 그대로 둔다.
const SHARP_THRESH: i16 = 3;

// ── 상수: 손가락 지우기. 펼친 쪽을 엄지로 잡은 모습에서 정했다. ──────
/// 살색 빠른 문: 빨강−파랑 최소. 종이·회색·잉크·푸른 기운은 대부분 여기서 떨어진다.
const SKIN_RB_MIN: i32 = 12;
/// 살색 밝기·빨강 하한. 짙은 잉크와 그림자를 가른다.
const SKIN_MIN_Y: i32 = 40;
const SKIN_MIN_R: i32 = 50;
/// 살색 색도 창(합으로 나눈 정규화 r·g·b, Q16 눈금). 조명이 곱셈으로 어두워도 창에
/// 그대로 든다. 살색은 파랑 기운이 이만큼은 있다. 주황·갈색 삽화는 파랑이 거의
/// 없어 창 밖이고, 보라·도장은 초록이 없어 창 밖이다.
const SKIN_R_LO: i32 = 23593; // 0.36
const SKIN_R_HI: i32 = 39322; // 0.60
const SKIN_G_LO: i32 = 13107; // 0.20
const SKIN_G_HI: i32 = 26214; // 0.40
const SKIN_B_LO: i32 = 11141; // 0.17
const SKIN_B_HI: i32 = 23593; // 0.36
/// 덩이 붉은기((빨강−파랑)를 합으로 나눈 256배 눈금) 결음 표준편차 상한.
/// 살갗은 매끈하고 결이 고른 편이다. 나무결·체크 무늬 삽화는 여기서 걸린다.
const SKIN_RED_STD_MAX: f64 = 14.0;
/// 이 비율보다 작은 덩이는 손가락으로 보지 않는다(쪽 면적 대비).
const FINGER_AREA_MIN: f64 = 0.003;
/// 닿은 가장자리에서 안쪽으로 이 비율보다 깊이 들어온 덩이는 손가락이 아니다.
const FINGER_INWARD_MAX: f64 = 0.22;
/// 살색이 쪽 면적의 이 비율을 넘으면 사진·살색 종이로 보고 통째로 건너뛴다.
const FINGER_SKIN_MAX: f64 = 0.08;
/// 채움 표본: 덩이 바깥 이만큼(화소)까지 종이를 살핀다. 엄지 그늘(이보다 안쪽)을
/// 피해 깨끗한 종이를 짚을 만큼 충분히 멀리 본다.
const FINGER_RING: usize = 24;
/// 한쪽 표본 최소·최대 개수. 최소에 못 미치면 그쪽 표본은 쓰지 않는다.
const FINGER_RING_MIN: usize = 4;
const FINGER_RING_MAX: usize = 12;
/// 종이 표본 판정: 순도(최대−최소) 상한·밝기 하한. 다듬은 뒤 종이는 목표 흰색(245)
/// 부근으로 밀려 있으므로 그보다 어두운 표본은 종이가 아니라 엄지 그늘이다.
const PAPER_SPREAD_MAX: i32 = 10;
const PAPER_MIN_Y: i32 = 235;
/// 채움 판정: 이보다 순도가 크거나 어두운 화소(잉크·진한 색)는 채우지 않는다.
const FILL_SPREAD_MAX: i32 = 40;
const FILL_MIN_Y: i32 = 140;

/// 찍은 종이 쪽을 스캔처럼 다듬는다(그늘·조명 얼룩·색조 지우기, 글자 대비, 선명화).
/// 크기는 그대로.
pub(crate) fn enhance(w: usize, h: usize, rgb: &mut [u8]) {
    // 잘라서 다듬을 이유가 없는 입력(극단적으로 작거나 길이가 어긋난 것)은 그대로 둔다.
    if w < MIN_SIDE || h < MIN_SIDE {
        return;
    }
    let Some(n3) = w.checked_mul(h).and_then(|n| n.checked_mul(3)) else {
        return;
    };
    if rgb.len() != n3 {
        return;
    }
    // 종이가 밝지 않은 쪽(검은 바탕에 흰 글자 등)은 바탕을 흰색으로 밀면 잡음·얼룩만 커진다.
    let Some((gtw, gth, bg)) = paper_field(w, h, rgb) else {
        return;
    };

    // ② 조명·색조 보정. 바탕색을 목표 흰색으로 나눈다. 보정 뒤 밝기와 히스토그램은
    // 곧 이어 쓰므로 여기서 같이 만든다.
    let xs: Vec<(usize, usize, f32)> = (0..w).map(|x| grid_pos(x, w, gtw)).collect();
    let ys: Vec<(usize, usize, f32)> = (0..h).map(|y| grid_pos(y, h, gth)).collect();
    let mut gray = vec![0u8; w * h];
    let mut hist = [0u32; 256];
    for (y, &(y0, y1, fy)) in ys.iter().enumerate() {
        let row = y * w;
        let top = y0 * gtw;
        let bot = y1 * gtw;
        for (x, &(x0, x1, fx)) in xs.iter().enumerate() {
            let i = (row + x) * 3;
            let p = &mut rgb[i..i + 3];
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            for c in 0..3 {
                let v00 = bg[top + x0][c];
                let v10 = bg[top + x1][c];
                let v01 = bg[bot + x0][c];
                let v11 = bg[bot + x1][c];
                let b = v00 * w00 + v10 * w10 + v01 * w01 + v11 * w11;
                let gain = (TARGET / b.max(1.0)).clamp(GAIN_MIN, GAIN_MAX);
                p[c] = (p[c] as f32 * gain).round().clamp(0.0, 255.0) as u8;
            }
            gray[row + x] = luma8(p[0], p[1], p[2]);
            hist[gray[row + x] as usize] += 1;
        }
    }

    // ③ 잉크 대비. 어두운 끝(밝기 하위 분위)을 0으로 당겨 잉크를 더 검게 하고,
    // 미드톤을 살짝 누른다. 곡선은 세 채널이 같은 것을 써서 색 기운을 보존한다.
    let lut = ink_curve(&hist);
    for p in rgb.chunks_exact_mut(3) {
        p[0] = lut[p[0] as usize];
        p[1] = lut[p[1] as usize];
        p[2] = lut[p[2] as usize];
    }
    // ④ 선명화. 밝기만 언샵하고 그 차이를 세 채널에 똑같이 얹는다.
    sharpen(w, h, rgb);
    // ⑤ 손가락 지우기. 가장자리에 닿은 살색 덩이(엄지)를 종이색으로 채운다.
    remove_fingers(w, h, rgb);
}

/// 타일별 종이 바탕색. (가로 타일 수, 세로 타일 수, 그물 값)
fn paper_field(w: usize, h: usize, rgb: &[u8]) -> Option<(usize, usize, Vec<[f32; 3]>)> {
    let ts = (w.max(h) / TILE_DIV).max(MIN_TILE);
    let gtw = w / ts + (w % ts != 0) as usize;
    let gth = h / ts + (h % ts != 0) as usize;

    // 타일별 채널 히스토그램. 90분위는 스윕 한 번으로 읽는다.
    let mut hist = vec![[0u32; 256]; gtw * gth * 3];
    for ty in 0..gth {
        let y0 = ty * ts;
        let y1 = (y0 + ts).min(h);
        for tx in 0..gtw {
            let x0 = tx * ts;
            let x1 = (x0 + ts).min(w);
            let base = (ty * gtw + tx) * 3;
            for y in y0..y1 {
                let mut i = (y * w + x0) * 3;
                for _ in x0..x1 {
                    hist[base][rgb[i] as usize] += 1;
                    hist[base + 1][rgb[i + 1] as usize] += 1;
                    hist[base + 2][rgb[i + 2] as usize] += 1;
                    i += 3;
                }
            }
        }
    }

    let mut vals = vec![[0f32; 3]; gtw * gth];
    let mut lumas = vec![0f32; gtw * gth];
    let mut sats = vec![0f32; gtw * gth];
    for t in 0..gtw * gth {
        for c in 0..3 {
            vals[t][c] = pct_hist(&hist[t * 3 + c], PAPER_PCT);
        }
        let v = vals[t];
        lumas[t] = v[0] * 0.299 + v[1] * 0.587 + v[2] * 0.114;
        sats[t] = v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2]);
    }

    // 종이 판정. 페이지 기준 밝기(70분위)와 흔한 순도(중앙값)보다 많이 어둡거나
    // 순도가 크게 튀는 타일은 사진·색 블록·어두운 가장자리다.
    let luma_ref = pct_of(lumas.clone(), PAGE_PCT);
    if luma_ref < DARK_PAGE_LUMA {
        return None;
    }
    let sat_ref = pct_of(sats.clone(), 0.5);
    let mut known = vec![true; gtw * gth];
    for t in 0..gtw * gth {
        if lumas[t] < luma_ref - NONPAPER_LUMA || sats[t] > sat_ref + NONPAPER_SAT {
            known[t] = false;
        }
    }

    // 종이가 하나도 없으면(온 통이 사진) 쪽 전체 90분위를 바탕으로 쓴다.
    if !known.iter().any(|&k| k) {
        let mut all = [0u32; 256 * 3];
        for h3 in &hist {
            for c in 0..3 {
                for (v, n) in h3.iter().enumerate() {
                    all[c * 256 + v] += n;
                }
            }
        }
        let mut fallback = [0f32; 3];
        for c in 0..3 {
            let mut bins = [0u32; 256];
            bins.copy_from_slice(&all[c * 256..c * 256 + 256]);
            fallback[c] = pct_hist(&bins, PAPER_PCT);
        }
        vals = vec![fallback; gtw * gth];
    } else {
        // 빠진 타일을 종이 이웃 값으로 채운다(읽을 스냅숏과 쓸 자리를 갈라 방향 쏠림을 막는다).
        loop {
            let mut changed = false;
            let src = vals.clone();
            let ksrc = known.clone();
            for ty in 0..gth {
                for tx in 0..gtw {
                    let t = ty * gtw + tx;
                    if ksrc[t] {
                        continue;
                    }
                    let mut sum = [0f32; 3];
                    let mut n = 0u32;
                    if ty > 0 && ksrc[t - gtw] {
                        for c in 0..3 {
                            sum[c] += src[t - gtw][c];
                        }
                        n += 1;
                    }
                    if ty + 1 < gth && ksrc[t + gtw] {
                        for c in 0..3 {
                            sum[c] += src[t + gtw][c];
                        }
                        n += 1;
                    }
                    if tx > 0 && ksrc[t - 1] {
                        for c in 0..3 {
                            sum[c] += src[t - 1][c];
                        }
                        n += 1;
                    }
                    if tx + 1 < gtw && ksrc[t + 1] {
                        for c in 0..3 {
                            sum[c] += src[t + 1][c];
                        }
                        n += 1;
                    }
                    if n > 0 {
                        for c in 0..3 {
                            vals[t][c] = sum[c] / n as f32;
                        }
                        known[t] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    // 그물을 3×3 평균으로 두 번 곱게 문지른다(타일 사이 계단을 없앤다).
    for _ in 0..2 {
        vals = smooth_field(gtw, gth, &vals);
    }
    Some((gtw, gth, vals))
}

/// 그물 한 겹을 3×3 평균으로 문지른다. 가장자리는 못 밖의 값을 복사해 쓴다.
fn smooth_field(gtw: usize, gth: usize, v: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; gtw * gth];
    for ty in 0..gth {
        let yl = if ty == 0 { 0 } else { ty - 1 } * gtw;
        let yr = (if ty + 1 == gth { gth - 1 } else { ty + 1 }) * gtw;
        let row = ty * gtw;
        for tx in 0..gtw {
            let xl = if tx == 0 { 0 } else { tx - 1 };
            let xr = if tx + 1 == gtw { gtw - 1 } else { tx + 1 };
            for c in 0..3 {
                let s = v[yl + xl][c] + v[yl + tx][c] + v[yl + xr][c]
                    + v[row + xl][c] + v[row + tx][c] + v[row + xr][c]
                    + v[yr + xl][c] + v[yr + tx][c] + v[yr + xr][c];
                out[row + tx][c] = s / 9.0;
            }
        }
    }
    out
}

/// 그림 좌표를 그물 좌표(왼쪽·오른쪽 칸과 사이 비율)로 옮긴다.
fn grid_pos(p: usize, len: usize, n: usize) -> (usize, usize, f32) {
    let t = ((p as f32 + 0.5) * n as f32 / len as f32 - 0.5).clamp(0.0, (n - 1) as f32);
    let i0 = t as usize;
    (i0, (i0 + 1).min(n - 1), t - i0 as f32)
}

/// 히스토그램의 분위 값(0..256). `pct`는 0..100.
fn pct_hist(h: &[u32; 256], pct: u32) -> f32 {
    let total: u32 = h.iter().sum();
    let want = (total * pct / 100).max(1);
    let mut acc = 0u32;
    for (v, &n) in h.iter().enumerate() {
        acc += n;
        if acc >= want {
            return v as f32;
        }
    }
    255.0
}

/// 값 목록의 분위(0..1). 정렬해 읽는다(개수가 작다 — 그물 칸수뿐이다).
fn pct_of(mut v: Vec<f32>, p: f64) -> f32 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((v.len() - 1) as f64 * p).round() as usize;
    v[i]
}

/// RGB → 밝기(dewarp의 BT.601 같은 무게).
fn luma8(r: u8, g: u8, b: u8) -> u8 {
    ((77 * r as u32 + 150 * g as u32 + 29 * b as u32 + 128) >> 8) as u8
}

/// 잉크 대비 곡표(256칸). 어두운 끝 `bp`를 0으로 당기고 미드톤을 살짝 누른다.
fn ink_curve(hist: &[u32; 256]) -> [u8; 256] {
    let total: u64 = hist.iter().map(|&n| n as u64).sum();
    let mut want = (total as f64 * BLACK_PCT) as u64;
    if total > 0 && want == 0 {
        want = 1;
    }
    let mut acc = 0u64;
    let mut bp = 0.0f64;
    for (v, &n) in hist.iter().enumerate() {
        acc += n as u64;
        if acc >= want {
            bp = v as f64;
            break;
        }
    }
    let bp = bp.min(BLACK_MAX);
    let span = (255.0 - bp).max(1.0);
    let mut lut = [0u8; 256];
    for (v, out) in lut.iter_mut().enumerate() {
        let t = ((v as f64 - bp) / span).clamp(0.0, 1.0);
        *out = ((t.powf(INK_GAMMA)) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

/// 밝기 언샵. 3×3 평균과의 차이를 임계 위에서만 곱해 세 채널에 얹는다.
fn sharpen(w: usize, h: usize, rgb: &mut [u8]) {
    let n = w * h;
    let mut gray = vec![0u8; n];
    for (p, g) in rgb.chunks_exact(3).zip(gray.iter_mut()) {
        *g = luma8(p[0], p[1], p[2]);
    }
    // 3×3 평균(가로·세로 갈라 셈. 합을 u16에 옮겨 담는다).
    let mut tmp = vec![0u16; n];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let xl = if x == 0 { 0 } else { x - 1 };
            let xr = if x + 1 == w { w - 1 } else { x + 1 };
            tmp[row + x] = gray[row + xl] as u16 + gray[row + x] as u16 + gray[row + xr] as u16;
        }
    }
    let mut blur = vec![0u8; n];
    for y in 0..h {
        let yl = if y == 0 { 0 } else { y - 1 } * w;
        let yr = (if y + 1 == h { h - 1 } else { y + 1 }) * w;
        let row = y * w;
        for x in 0..w {
            let s = tmp[yl + x] + tmp[row + x] + tmp[yr + x];
            blur[row + x] = (s / 9) as u8;
        }
    }
    for (p, (&g, &b)) in rgb.chunks_exact_mut(3).zip(gray.iter().zip(blur.iter())) {
        let d = g as i16 - b as i16;
        let ad = d.abs();
        if ad > SHARP_THRESH {
            let dd = (ad - SHARP_THRESH) as f32 * SHARP_AMOUNT * d.signum() as f32;
            for c in 0..3 {
                let v = (p[c] as f32 + dd).round().clamp(0.0, 255.0);
                p[c] = v as u8;
            }
        }
    }
}

/// 살색 한 화소 판정. 합으로 나눈 색도 창이라 조명이 곱셈으로 어두워도 판정이
/// 그대로다. 종이·회색·잉크는 앞의 빠른 문에서, 주황·갈색·보라·도장은 창에서 걸린다.
#[inline]
fn skin_px(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    if r - b < SKIN_RB_MIN || r < SKIN_MIN_R {
        return false;
    }
    let y = (77 * r + 150 * g + 29 * b + 128) >> 8;
    if y < SKIN_MIN_Y {
        return false;
    }
    let s = r + g + b;
    let (r6, g6, b6) = (r * 65536, g * 65536, b * 65536);
    r6 >= SKIN_R_LO * s
        && r6 <= SKIN_R_HI * s
        && g6 >= SKIN_G_LO * s
        && g6 <= SKIN_G_HI * s
        && b6 >= SKIN_B_LO * s
        && b6 <= SKIN_B_HI * s
}

/// 네 이웃 화소(경계 안 쪽만)를 모아 개수를 돌려준다.
fn neighbors(i: usize, w: usize, h: usize, nb: &mut [usize; 4]) -> usize {
    let (x, y) = (i % w, i / w);
    let mut n = 0;
    if x > 0 {
        nb[n] = i - 1;
        n += 1;
    }
    if x + 1 < w {
        nb[n] = i + 1;
        n += 1;
    }
    if y > 0 {
        nb[n] = i - w;
        n += 1;
    }
    if y + 1 < h {
        nb[n] = i + w;
        n += 1;
    }
    n
}

/// ⑤ 손가락 지우기: 왼쪽·오른쪽·아래 가장자리에 닿은 살색 덩이(책을 펼쳐 잡은
/// 엄지)를 종이색으로 채운다. 쪽 한가운데·위 가장자리 살색(사진 속 얼굴 따위)은
/// 씨를 뿌리지 않아 건드리지 않고, 잉크·진한 색도 채우지 않는다. 살색이 쪽의
/// 8%를 넘으면 사진·살색 종이로 보고 통째로 건너뛴다.
fn remove_fingers(w: usize, h: usize, rgb: &mut [u8]) {
    let area = w * h;
    let mut mask = vec![0u8; area];
    let mut skin = 0usize;
    for (i, p) in rgb.chunks_exact(3).enumerate() {
        if skin_px(p[0], p[1], p[2]) {
            mask[i] = 1;
            skin += 1;
        }
    }
    if skin == 0 || skin as f64 > FINGER_SKIN_MAX * area as f64 {
        return;
    }
    // 가장자리(왼쪽·오른쪽·아래)에만 씨를 뿌려 덩이를 찾는다.
    let mut acc: Vec<u32> = Vec::new();
    let mut stack: Vec<u32> = Vec::new();
    for y in 0..h {
        take_blob(y * w, &mut mask, w, h, &mut stack, &mut acc, rgb);
        take_blob(y * w + w - 1, &mut mask, w, h, &mut stack, &mut acc, rgb);
    }
    for x in 0..w {
        take_blob((h - 1) * w + x, &mut mask, w, h, &mut stack, &mut acc, rgb);
    }
    if acc.is_empty() {
        return;
    }
    // 살갗이 종이로 섞여 옅어지는 테두리와 엄지 그늘까지 함께 다룬다. dil에는 덩이
    // 중심(1)에서 몇 홉째인지 담아, 채움 비중이 경계로 갈수록 1→0으로 내려가게 한다.
    let mut dil = vec![0u8; area];
    for &i in &acc {
        dil[i as usize] = 1;
    }
    let feather = (w.min(h) / 40).clamp(3, 24);
    let mut ring = acc;
    let mut hop = 1u8;
    for _ in 0..feather {
        hop += 1;
        let mut next: Vec<u32> = Vec::new();
        for &i in &ring {
            let mut nb = [0usize; 4];
            let nn = neighbors(i as usize, w, h, &mut nb);
            for &j in &nb[..nn] {
                if dil[j] == 0 {
                    dil[j] = hop;
                    next.push(j as u32);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        ring = next;
    }
    fill_blobs(w, h, rgb, &dil, feather);
}

/// 씨앗 한 화소에서 살색 덩이를 넓혀 찾는다. 손가락 조건(크기·닿은 가장자리별
/// 안쪽 깊이·결 고름)을 통과하면 채울 목록에 화소를 붙인다. 조건에 못 미치거나
/// 씨앗이 살색이 아니면 아무 것도 하지 않는다.
fn take_blob(
    start: usize,
    mask: &mut [u8],
    w: usize,
    h: usize,
    stack: &mut Vec<u32>,
    acc: &mut Vec<u32>,
    rgb: &[u8],
) {
    if mask[start] != 1 {
        return;
    }
    mask[start] = 2;
    stack.clear();
    stack.push(start as u32);
    let mut blob = Vec::new();
    while let Some(i) = stack.pop() {
        blob.push(i);
        let mut nb = [0usize; 4];
        let nn = neighbors(i as usize, w, h, &mut nb);
        for &j in &nb[..nn] {
            if mask[j] == 1 {
                mask[j] = 2;
                stack.push(j as u32);
            }
        }
    }
    // 크기: 이보다 작은 덩이는 손가락이 아니다.
    if (blob.len() as f64) < FINGER_AREA_MIN * (w * h) as f64 {
        return;
    }
    let (mut minx, mut maxx, mut miny, mut maxy) = (w, 0, h, 0);
    for &i in &blob {
        let (x, y) = (i as usize % w, i as usize / w);
        minx = minx.min(x);
        maxx = maxx.max(x);
        miny = miny.min(y);
        maxy = maxy.max(y);
    }
    // 닿은 가장자리마다 안쪽 깊이를 잰다. 한 곳이라도 깊으면 손가락이 아니다.
    if minx == 0 && (maxx + 1) as f64 > FINGER_INWARD_MAX * w as f64 {
        return;
    }
    if maxx == w - 1 && (w - minx) as f64 > FINGER_INWARD_MAX * w as f64 {
        return;
    }
    if maxy == h - 1 && (h - miny) as f64 > FINGER_INWARD_MAX * h as f64 {
        return;
    }
    // 결: 살갗은 매끈하고 붉은기가 고르다. 결이 있는 삽화는 여기서 걸린다.
    if !smooth_skin(rgb, &blob) {
        return;
    }
    acc.extend_from_slice(&blob);
}

/// 덩이의 붉은기((빨강−파랑)를 합으로 나눈 256배 눈금) 결이 고른지 본다.
/// 살갗은 매끈해 표준편차가 작고, 나무결·체크 무늬 삽화는 크다.
fn smooth_skin(rgb: &[u8], blob: &[u32]) -> bool {
    if blob.is_empty() {
        return false;
    }
    let (mut sum, mut sum2) = (0f64, 0f64);
    for &i in blob {
        let p = &rgb[i as usize * 3..i as usize * 3 + 3];
        let s = (p[0] as f64 + p[1] as f64 + p[2] as f64).max(1.0);
        let red = (p[0] as f64 - p[2] as f64) * 256.0 / s;
        sum += red;
        sum2 += red * red;
    }
    let mean = sum / blob.len() as f64;
    let var = (sum2 / blob.len() as f64 - mean * mean).max(0.0);
    var.sqrt() <= SKIN_RED_STD_MAX
}

/// 붙은 덩이를 종이색으로 채운다. 행 구간마다 구간 바깥 종이 표본의 채널별 중앙값을
/// 골라 양쪽 거리의 역수로 섞어 한결같이 칠하고, 행으로 못 구하면 열로, 그래도
/// 못 구하면 목표 흰색으로 채운다. `feather`는 채움 경계의 완만 경사 폭이다.
fn fill_blobs(w: usize, h: usize, rgb: &mut [u8], dil: &[u8], feather: usize) {
    // 행으로 못 채운 구간(구석 엄지가 행 양쪽을 막은 경우)을 열로 다시 채우려고 모은다.
    let mut failed: Vec<(usize, usize, usize)> = Vec::new();
    for y in 0..h {
        let row = y * w;
        let mut x = 0usize;
        while x < w {
            if dil[row + x] == 0 {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && dil[row + x] != 0 {
                x += 1;
            }
            let x1 = x;
            let left = sample_paper(rgb, dil, w, h, x0 as i64, y as i64, -1, 0);
            let right = sample_paper(rgb, dil, w, h, (x1 - 1) as i64, y as i64, 1, 0);
            match mix_fills(left, right) {
                Some(f) => {
                    for xx in x0..x1 {
                        put_fill(w, rgb, dil, xx, y, f, feather);
                    }
                }
                None => failed.push((y, x0, x1)),
            }
        }
    }
    for (y, x0, x1) in failed {
        for x in x0..x1 {
            let up = sample_paper(rgb, dil, w, h, x as i64, y as i64, 0, -1);
            let down = sample_paper(rgb, dil, w, h, x as i64, y as i64, 0, 1);
            let f = mix_fills(up, down).unwrap_or([TARGET as u8; 3]);
            put_fill(w, rgb, dil, x, y, f, feather);
        }
    }
}

/// 덩이 가장자리에서 (dx, dy) 방향 바깥으로 종이 표본을 모은다. 다른 덩이 위는
/// 넘어 바깥을 살핀다. (채널별 중앙값, 표본 평균 거리) 또는 없음.
fn sample_paper(
    rgb: &[u8],
    dil: &[u8],
    w: usize,
    h: usize,
    x: i64,
    y: i64,
    dx: i64,
    dy: i64,
) -> Option<([u8; 3], f32)> {
    let (mut n, mut dsum) = (0usize, 0f32);
    let mut rs = [0u8; FINGER_RING_MAX];
    let mut gs = [0u8; FINGER_RING_MAX];
    let mut bs = [0u8; FINGER_RING_MAX];
    for k in 1..=FINGER_RING {
        let xi = x + dx * k as i64;
        let yi = y + dy * k as i64;
        if xi < 0 || yi < 0 || xi >= w as i64 || yi >= h as i64 {
            break;
        }
        let pi = yi as usize * w + xi as usize;
        if dil[pi] != 0 {
            continue;
        }
        let p = &rgb[pi * 3..pi * 3 + 3];
        let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
        let spread = r.max(g).max(b) - r.min(g).min(b);
        let lum = (77 * r + 150 * g + 29 * b + 128) >> 8;
        if spread > PAPER_SPREAD_MAX || lum < PAPER_MIN_Y {
            continue;
        }
        rs[n] = p[0];
        gs[n] = p[1];
        bs[n] = p[2];
        dsum += k as f32;
        n += 1;
        if n == FINGER_RING_MAX {
            break;
        }
    }
    if n < FINGER_RING_MIN {
        return None;
    }
    // 표본이 십여 개뿐이라 복사해 정렬해 채널별 중앙값을 고른다.
    let med = |v: &[u8; FINGER_RING_MAX]| -> u8 {
        let mut s = [0u8; FINGER_RING_MAX];
        s[..n].copy_from_slice(&v[..n]);
        s[..n].sort_unstable();
        s[n / 2]
    };
    Some(([med(&rs), med(&gs), med(&bs)], dsum / n as f32))
}

/// 양쪽 표본을 거리의 역수로 섞는다. 한쪽만 있으면 그쪽, 둘 다 없으면 없음.
fn mix_fills(a: Option<([u8; 3], f32)>, b: Option<([u8; 3], f32)>) -> Option<[u8; 3]> {
    match (a, b) {
        (Some((ca, da)), Some((cb, db))) => {
            let (wa, wb) = (1.0 / (da + 1.0), 1.0 / (db + 1.0));
            let s = wa + wb;
            Some([
                ((ca[0] as f32 * wa + cb[0] as f32 * wb) / s).round() as u8,
                ((ca[1] as f32 * wa + cb[1] as f32 * wb) / s).round() as u8,
                ((ca[2] as f32 * wa + cb[2] as f32 * wb) / s).round() as u8,
            ])
        }
        (Some((ca, _)), None) => Some(ca),
        (None, got) => got.map(|(c, _)| c),
    }
}

/// 채움 한 화소. 잉크·진한 색은 그대로 둔다(잔글·삽화 지키기). 덩이 중심(hop 1)은
/// 통째로 칠하고, 경사 구간(hop 2..)은 hop이 한 칸 바깥일수록 채움 비중을 한 칸씩
/// 내려 그늘·살갗 자리가 종이로 부드럽게 이어지게 한다.
fn put_fill(
    w: usize,
    rgb: &mut [u8],
    dil: &[u8],
    x: usize,
    y: usize,
    f: [u8; 3],
    feather: usize,
) {
    let i = y * w + x;
    let hop = dil[i] as u32;
    let (r, g, b) = {
        let p = &rgb[i * 3..i * 3 + 3];
        (p[0] as i32, p[1] as i32, p[2] as i32)
    };
    if !skin_px(r as u8, g as u8, b as u8)
        && (r.max(g).max(b) - r.min(g).min(b) > FILL_SPREAD_MAX
            || (77 * r + 150 * g + 29 * b + 128) >> 8 < FILL_MIN_Y)
    {
        return;
    }
    // 채움 비중(256분율): hop 1이면 그대로, 경사 구간은 바깥으로 갈수록 줄인다.
    let w8 = if hop <= 1 {
        256u32
    } else {
        256 - 256 * (hop - 1) / (feather as u32 + 1)
    };
    let mix = |fv: u8, ov: u8| -> u8 {
        ((fv as u32 * w8 + ov as u32 * (256 - w8) + 128) >> 8).clamp(0, 255) as u8
    };
    let out = [mix(f[0], r as u8), mix(f[1], g as u8), mix(f[2], b as u8)];
    rgb[i * 3..i * 3 + 3].copy_from_slice(&out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// 합성 쪽을 만든다. 종이 255, 위에서 아래로 밝기 255→150, 푸른 기운(R·G 0.6),
    /// 잉크 막대(밝기 45)를 40px마다 3줄씩 깐다.
    fn lit_page(w: usize, h: usize, ink: f64) -> Vec<u8> {
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            let l = 255.0 - 105.0 * (y as f64) / ((h - 1) as f64);
            let in_bar = y % 40 >= 20 && y % 40 < 23;
            for x in 0..w {
                let base = if in_bar && x >= 40 && x < 360 { ink } else { 255.0 };
                let i = (y * w + x) * 3;
                rgb[i] = (base * 0.6 * l / 255.0).round() as u8;
                rgb[i + 1] = (base * 0.6 * l / 255.0).round() as u8;
                rgb[i + 2] = (base * l / 255.0).round() as u8;
            }
        }
        rgb
    }

    #[test]
    fn lighting_and_cast_flatten() {
        let (w, h) = (400, 560);
        let mut rgb = lit_page(w, h, 45.0);
        enhance(w, h, &mut rgb);

        // 종이 화소(잉크 막대 y는 40k+20..22이므로 피해 샘플한다)를 골라 잰다.
        let mut paper = vec![];
        for k in 0..14usize {
            for &y in &[40 * k + 5, 40 * k + 35] {
                for &x in &[3usize, 60, 200, 340, 397] {
                    let i = (y * w + x) * 3;
                    paper.push([rgb[i], rgb[i + 1], rgb[i + 2]]);
                }
            }
        }
        let lumas: Vec<u8> = paper.iter().map(|p| luma8(p[0], p[1], p[2])).collect();
        let lo = *lumas.iter().min().unwrap();
        let hi = *lumas.iter().max().unwrap();
        assert!(hi as i32 - lo as i32 <= 12, "종이 밝기가 페이지에서 흔들린다: {lo}..{hi}");
        for p in &paper {
            let spread = p[0].max(p[1]).max(p[2]) as i32 - p[0].min(p[1]).min(p[2]) as i32;
            assert!(spread <= 8, "종이가 중립이 아니다: {p:?}");
        }
        // 잉크는 어두운 쪽 아래에서도 검게 남는다.
        for k in 0..14usize {
            let y = 40 * k + 21;
            for &x in &[100usize, 200, 300] {
                let i = (y * w + x) * 3;
                let l = luma8(rgb[i], rgb[i + 1], rgb[i + 2]);
                assert!(l <= 80, "잉크가 옅어졌다: y={y} l={l}");
            }
        }
    }

    /// 사진 블록이 35%를 덮는 쪽. 블록이 바탕으로 쓰이면 하얗게 밀려 나기 때문에 붙인 시험이다.
    #[test]
    fn photo_block_not_washed() {
        let (w, h) = (400, 560);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = if (100..300).contains(&x) && (60..460).contains(&y) {
                    (96, 144, 176)
                } else {
                    (240, 240, 240)
                };
                let i = (y * w + x) * 3;
                rgb[i] = r;
                rgb[i + 1] = g;
                rgb[i + 2] = b;
            }
        }
        let before = {
            let (x0, x1, y0, y1) = (120, 280, 80, 440);
            let mut sum = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 3;
                    sum += luma8(rgb[i], rgb[i + 1], rgb[i + 2]) as u64;
                }
            }
            sum as f64 / ((x1 - x0) * (y1 - y0)) as f64
        };
        enhance(w, h, &mut rgb);
        let (after, hue0, hue1) = {
            let (x0, x1, y0, y1) = (120, 280, 80, 440);
            let (mut sum, mut rs, mut gs, mut bs) = (0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 3;
                    let (r, g, b) = (rgb[i] as u64, rgb[i + 1] as u64, rgb[i + 2] as u64);
                    sum += luma8(rgb[i], rgb[i + 1], rgb[i + 2]) as u64;
                    rs += r;
                    gs += g;
                    bs += b;
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f64;
            let hue = |r: f64, g: f64, b: f64| -> f64 {
                let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
                let d = mx - mn;
                let hue = if mx == r { 60.0 * ((g - b) / d % 6.0) } else if mx == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
                if hue < 0.0 { hue + 360.0 } else { hue }
            };
            (sum as f64 / n, hue(rs as f64 / n, gs as f64 / n, bs as f64 / n), hue(96.0, 144.0, 176.0))
        };
        let rel = (after - before).abs() / before;
        assert!(rel < 0.25, "사진이 씻겨 나갔다: 평균 {before:.1}→{after:.1} ({:.0}%)", rel * 100.0);
        let dh = (hue0 - hue1).abs();
        let dh = dh.min(360.0 - dh);
        assert!(dh <= 15.0, "색 기운이 바뀌었다: {hue1:.1}°→{hue0:.1}°");
    }

    #[test]
    fn red_stamp_stays_red() {
        let (w, h) = (400, 400);
        let mut rgb = vec![240u8; w * h * 3];
        // 도장: 중앙에 붉은 원.
        for y in 0..h {
            for x in 0..w {
                let dx = x as f64 - 200.0;
                let dy = y as f64 - 200.0;
                if dx * dx + dy * dy < 60.0 * 60.0 {
                    let i = (y * w + x) * 3;
                    rgb[i] = 180;
                    rgb[i + 1] = 40;
                    rgb[i + 2] = 50;
                }
            }
        }
        enhance(w, h, &mut rgb);
        // 도장 한복판(가장자리 선명화의 영향을 피한다)을 잰다.
        let (mut rs, mut gs, mut n) = (0u64, 0u64, 0u64);
        for y in 180..220 {
            for x in 180..220 {
                let i = (y * w + x) * 3;
                rs += rgb[i] as u64;
                gs += rgb[i + 1] as u64;
                n += 1;
            }
        }
        let (r, g) = (rs / n, gs / n);
        assert!(r as i64 - g as i64 >= 60, "도장이 붉지 않다: r={r} g={g}");
        assert!(r >= 120, "도장이 새까맣게 눌렸다: r={r}");
    }

    #[test]
    fn tiny_inputs_unchanged() {
        // 8×8과 한 줄짜리 쪽은 다듬지 않고 그대로 돌려보낸다.
        for (w, h) in [(8usize, 8usize), (32usize, 1usize)] {
            let mut rgb: Vec<u8> = (0..w * h * 3).map(|i| (i % 251) as u8).collect();
            let want = rgb.clone();
            enhance(w, h, &mut rgb);
            assert_eq!(rgb, want, "{w}×{h}은 그대로여야 한다");
        }
    }

    /// `DW_ENH_DIR`의 JPEG를 전부 다듬어 `.enh.jpg`로 쓴다(측정용, 저장소 밖 폴더).
    /// `cargo test --release --lib enhance_probe -- --ignored --nocapture --test-threads=1`
    #[test]
    fn dark_page_unchanged() {
        // 검은 바탕에 흰 글자인 쪽은 종이가 아니다. 바탕을 밀어 올리면 잡음·얼룩만 커진다.
        let (w, h) = (300, 400);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let v = if y % 80 == 0 && x > 30 && x < 270 { 220 } else { 30 + ((x * 7 + y * 13) % 11) as u8 };
                rgb[i..i + 3].copy_from_slice(&[v, v.saturating_sub(4), v.saturating_add(6)]);
            }
        }
        let before = rgb.clone();
        enhance(w, h, &mut rgb);
        assert_eq!(rgb, before);
    }

    #[test]
    #[ignore]
    fn enhance_probe() {
        let dir = std::path::PathBuf::from(std::env::var("DW_ENH_DIR").expect("DW_ENH_DIR"));
        let mut files: Vec<_> = fs::read_dir(&dir)
            .expect("DW_ENH_DIR 폴더")
            .flatten()
            .map(|e| e.path())
            .collect();
        files.sort();
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".jpg") || name.contains(".enh.") {
                continue;
            }
            let bytes = match fs::read(&f) {
                Ok(b) => b,
                Err(e) => {
                    println!("{name} skip read {e}");
                    continue;
                }
            };
            let Some((w, h, mut rgb)) = crate::dewarp::decode_jpeg(&bytes) else {
                println!("{name} skip decode");
                continue;
            };
            let t = std::time::Instant::now();
            enhance(w, h, &mut rgb);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            match crate::dewarp::encode_jpeg(w, h, &rgb) {
                Some(j) => fs::write(f.with_extension("enh.jpg"), j).unwrap(),
                None => println!("{name} skip encode"),
            }
            println!("{name} {w}x{h} ms={ms:.0}");
        }
    }

    /// A4 300dpi(2480×3508) 한 장짜리 시간 잴기(측정용).
    /// `cargo test --release --lib enhance_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn enhance_bench() {
        // 그늘·캐스트·잉크·잡음이 섞인 A4 쪽을 만든다.
        let (w, h) = (2480usize, 3508usize);
        let mut seed = 0x1234_5678u32;
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            let l = (255.0 - 70.0 * y as f64 / h as f64) / 255.0;
            let in_bar = (y / 8) % 5 == 0;
            for x in 0..w {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = ((seed >> 24) as f64 - 128.0) / 128.0 * 6.0;
                let base = if in_bar && (x / 4) % 3 == 0 { 40.0 } else { 250.0 + noise };
                let v = base * l * (1.0 + 0.1 * (x % 997) as f64 / 997.0);
                let i = (y * w + x) * 3;
                rgb[i] = (v * 0.92).clamp(0.0, 255.0) as u8;
                rgb[i + 1] = (v * 0.96).clamp(0.0, 255.0) as u8;
                rgb[i + 2] = v.clamp(0.0, 255.0) as u8;
            }
        }
        for k in 0..3 {
            let mut buf = rgb.clone();
            let t = std::time::Instant::now();
            enhance(w, h, &mut buf);
            println!("bench {w}x{h} run{} ms={:.0}", k + 1, t.elapsed().as_secs_f64() * 1000.0);
        }
    }

    // ── 손가락 지우기 시험 ────────────────────────────────────────

    /// 손가락 시험용 쪽. 종이(위 250→아래 230, 푸른 기운, 잡음, 테두리 비네트)에
    /// 잉크 획(40px 간격, 낱말 빈칸), 살색 사각·타원, 가장자리 삽화(주황·갈색 결)를
    /// 얹는다. thumbs·mid 타원은 (cx, cy, rx, ry)로, 쪽 밖으로 삐져나온 엄지도 된다.
    fn finger_fixture(
        w: usize,
        h: usize,
        thumbs: &[[f64; 4]],
        mid_ellipse: Option<[f64; 4]>,
        art_rect: Option<[f64; 4]>,
        skin_rect: Option<[f64; 4]>,
    ) -> Vec<u8> {
        let mut rgb = vec![0u8; w * h * 3];
        // 종이와 잉크 획에 비네트를 곱해 깐다.
        for y in 0..h {
            for x in 0..w {
                let v = 250.0 - 20.0 * y as f64 / h as f64 + (((x * 7 + y * 13) % 9) as f64 - 4.0);
                let vig = {
                    let dx = x.min(w - 1 - x) as f64 / (w as f64 * 0.10);
                    let dy = y.min(h - 1 - y) as f64 / (h as f64 * 0.10);
                    0.88 + 0.12 * dx.min(1.0).min(dy.min(1.0))
                };
                let mut r = v * 0.97 * vig;
                let mut g = v * 0.99 * vig;
                let mut b = v * vig;
                let in_bar = y % 40 >= 10
                    && y % 40 < 13
                    && (40..w.saturating_sub(60)).contains(&x)
                    && (x / 26) % 4 != 3;
                if in_bar {
                    r = 45.0 * vig;
                    g = 45.0 * vig;
                    b = 48.0 * vig;
                }
                let i = (y * w + x) * 3;
                rgb[i] = r as u8;
                rgb[i + 1] = g as u8;
                rgb[i + 2] = b as u8;
            }
        }
        // 살색 사각(살색 잦은 쪽 시험용).
        if let Some([x0, y0, x1, y1]) = skin_rect {
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    let i = (y * w + x) * 3;
                    rgb[i] = 205;
                    rgb[i + 1] = 140;
                    rgb[i + 2] = 110;
                }
            }
        }
        // 가장자리 삽화: 주황·갈색 결 무늬.
        if let Some([x0, y0, x1, y1]) = art_rect {
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    let (r, g, b) = if y % 14 < 5 {
                        (139.0, 69.0, 19.0)
                    } else if (x / 6) % 2 == 0 {
                        (230.0, 120.0, 30.0)
                    } else {
                        (190.0, 90.0, 20.0)
                    };
                    let i = (y * w + x) * 3;
                    rgb[i] = r as u8;
                    rgb[i + 1] = g as u8;
                    rgb[i + 2] = b as u8;
                }
            }
        }
        // 타원(엄지·가운데 살색). 가장자리는 살갗→종이 6% 띠로 부드럽게 섞고,
        // 바깥 1.30배 타원까지 종이를 12% 가리는 촘촘한 그늘을 깐다.
        for e in thumbs.iter().chain(mid_ellipse.iter()) {
            let [cx, cy, rx, ry] = *e;
            for y in 0..h {
                let dy = y as f64 - cy;
                if dy.abs() > ry * 1.30 {
                    continue;
                }
                for x in 0..w {
                    let dx = x as f64 - cx;
                    let d = (dx / rx) * (dx / rx) + (dy / ry) * (dy / ry);
                    let i = (y * w + x) * 3;
                    if d <= 1.0 {
                        // 살갗: 곱셈 음영(타원 안쪽이 밝다). 색도는 음영에 무관하다.
                        let m = (0.86 + 0.14 * (1.0 - d)) * (0.92 + 0.08 * (1.0 - dy.abs() / ry));
                        rgb[i] = (205.0 * m) as u8;
                        rgb[i + 1] = (140.0 * m) as u8;
                        rgb[i + 2] = (110.0 * m) as u8;
                    } else if d <= 1.06 {
                        let t = (1.06 - d) / 0.06;
                        let skin = [205.0f64, 140.0, 110.0];
                        for c in 0..3 {
                            let v = skin[c] * t + rgb[i + c] as f64 * (1.0 - t);
                            rgb[i + c] = v as u8;
                        }
                    } else if d <= 1.30 {
                        let t = 1.0 - 0.12 * (1.30 - d) / 0.24;
                        for c in 0..3 {
                            rgb[i + c] = (rgb[i + c] as f64 * t) as u8;
                        }
                    }
                }
            }
        }
        rgb
    }

    /// 구간 평균 RGB.
    fn region_mean(rgb: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> [f64; 3] {
        let mut acc = [0f64; 3];
        let mut n = 0f64;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 3;
                for c in 0..3 {
                    acc[c] += rgb[i + c] as f64;
                }
                n += 1.0;
            }
        }
        [acc[0] / n, acc[1] / n, acc[2] / n]
    }

    /// 어두운(잉크) 화소 수.
    fn dark_count(rgb: &[u8], w: usize, x0: usize, x1: usize, y0: usize, y1: usize) -> usize {
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * w + x) * 3;
                if luma8(rgb[i], rgb[i + 1], rgb[i + 2]) < 100 {
                    n += 1;
                }
            }
        }
        n
    }

    /// 두 평균이 채널별 tol 안에서 가까운지.
    fn assert_mean_close(a: [f64; 3], b: [f64; 3], tol: f64, what: &str) {
        for c in 0..3 {
            assert!(
                (a[c] - b[c]).abs() <= tol,
                "{what}: 채널 {c} 평균이 {:.1}에서 {:.1}으로 {:.1} 벌어졌다(한계 {tol})",
                b[c],
                a[c],
                (a[c] - b[c]).abs()
            );
        }
    }

    #[test]
    fn finger_at_left_edge_removed() {
        let (w, h) = (400, 560);
        let mut rgb = finger_fixture(w, h, &[[-22.0, 280.0, 40.0, 60.0]], None, None, None);
        enhance(w, h, &mut rgb);
        // 종이(엄지·그늘·획 밖 오른쪽 여백)와 엄지 한복판(채움 한복판)을 잰다.
        let paper = region_mean(&rgb, w, 350, 396, 40, 520);
        let thumb = region_mean(&rgb, w, 0, 6, 246, 314);
        assert_mean_close(thumb, paper, 6.0, "왼쪽 엄지 자리가 종이색이 되지 않았다");
    }

    #[test]
    fn finger_at_bottom_edge_removed() {
        let (w, h) = (400, 560);
        let mut rgb = finger_fixture(w, h, &[[200.0, 590.0, 45.0, 60.0]], None, None, None);
        enhance(w, h, &mut rgb);
        let paper = region_mean(&rgb, w, 350, 396, 40, 520);
        let thumb = region_mean(&rgb, w, 180, 220, 550, 560);
        assert_mean_close(thumb, paper, 6.0, "아래 엄지 자리가 종이색이 되지 않았다");
    }

    #[test]
    fn skin_in_middle_untouched() {
        let (w, h) = (400, 560);
        let mut rgb = finger_fixture(w, h, &[], Some([200.0, 300.0, 30.0, 45.0]), None, None);
        enhance(w, h, &mut rgb);
        let paper = region_mean(&rgb, w, 350, 396, 40, 520);
        let skin = region_mean(&rgb, w, 184, 216, 280, 320);
        // 가장자리에 닿지 않은 살색은 그대로다: 붉고 종이보다 어둡다.
        assert!(skin[0] - skin[2] >= 40.0, "가운데 살색이 채움을 당했다: {skin:?}");
        assert!(
            skin[0] <= paper[0] - 40.0,
            "가운데 살색이 종이로 밀렸다: {skin:?} vs 종이 {paper:?}"
        );
    }

    #[test]
    fn edge_illustration_untouched() {
        let (w, h) = (400, 560);
        let mut rgb = finger_fixture(w, h, &[], None, Some([0.0, 200.0, 70.0, 320.0]), None);
        enhance(w, h, &mut rgb);
        // 삽화 한복판: 주황·갈색 결은 그대로 붉다(채움을 당하지 않았다).
        let art = region_mean(&rgb, w, 8, 62, 220, 300);
        assert!(art[0] - art[2] >= 80.0, "가장자리 삽화가 채움을 당했다: {art:?}");
    }

    #[test]
    fn skin_heavy_page_skipped() {
        // 살색이 쪽의 8%를 넘으면 사진·살색 종이로 보고 아무 것도 채우지 않는다.
        let (w, h) = (400, 560);
        let mut rgb = finger_fixture(
            w,
            h,
            &[[-22.0, 280.0, 40.0, 60.0]],
            None,
            None,
            Some([100.0, 60.0, 220.0, 420.0]),
        );
        enhance(w, h, &mut rgb);
        let thumb = region_mean(&rgb, w, 0, 6, 246, 314);
        assert!(
            thumb[0] - thumb[2] >= 40.0,
            "살색 잦은 쪽에서 엄지가 채움을 당했다: {thumb:?}"
        );
    }

    #[test]
    fn text_near_finger_stays() {
        let (w, h) = (400, 560);
        let raw = finger_fixture(w, h, &[[-22.0, 280.0, 40.0, 60.0]], None, None, None);
        let want = dark_count(&raw, w, 40, 340, 40, 520);
        let mut rgb = raw;
        enhance(w, h, &mut rgb);
        let got = dark_count(&rgb, w, 40, 340, 40, 520);
        assert_eq!(got, want, "엄지 옆 글자가 다듬기에서 사라졌다: {want}→{got}");
    }

    /// 손가락 지우기 살펴보기(측정용, 저장소 밖 폴더). 합성 쪽 여섯 장을 만들어
    /// 전·후 JPEG를 남기고 다듬기·손가락 단계 시간을 프린트한다.
    /// `DW_FINGER_DIR=/tmp/finger cargo test --release --lib probe_finger -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn probe_finger() {
        let dir = std::path::PathBuf::from(std::env::var("DW_FINGER_DIR").expect("DW_FINGER_DIR"));
        fs::create_dir_all(&dir).unwrap();
        // (이름, 폭, 높이, 엄지들, 가운데 살색, 가장자리 삽화, 살색 사각)
        let cases: Vec<(&str, usize, usize, Vec<[f64; 4]>, Option<[f64; 4]>, Option<[f64; 4]>, Option<[f64; 4]>)> = vec![
            ("01_left_thumb_a4", 2480, 3508, vec![[-140.0, 1750.0, 250.0, 380.0]], None, None, None),
            ("02_left_thumb_half", 1240, 1754, vec![[-70.0, 880.0, 125.0, 190.0]], None, None, None),
            ("03_bottom_thumb_half", 1240, 1754, vec![[620.0, 1850.0, 140.0, 190.0]], None, None, None),
            ("04_corner_thumb_half", 1240, 1754, vec![[-60.0, 1850.0, 150.0, 170.0]], None, None, None),
            ("05_no_thumb_half", 1240, 1754, vec![], None, None, None),
            (
                "06_mid_skin_and_art_half",
                1240,
                1754,
                vec![],
                Some([620.0, 900.0, 190.0, 280.0]),
                Some([0.0, 1300.0, 220.0, 1600.0]),
                None,
            ),
        ];
        for (name, w, h, thumbs, mid, art, rect) in cases {
            let raw = finger_fixture(w, h, &thumbs, mid, art, rect);
            if let Some(j) = crate::dewarp::encode_jpeg(w, h, &raw) {
                fs::write(dir.join(format!("{name}.before.jpg")), j).unwrap();
            }
            let mut rgb = raw.clone();
            let t = std::time::Instant::now();
            enhance(w, h, &mut rgb);
            let total = t.elapsed().as_secs_f64() * 1000.0;
            // 손가락 단계만 따로 한 번 더 잰다.
            let mut again = raw.clone();
            let tf = std::time::Instant::now();
            remove_fingers(w, h, &mut again);
            let finger = tf.elapsed().as_secs_f64() * 1000.0;
            if let Some(j) = crate::dewarp::encode_jpeg(w, h, &rgb) {
                fs::write(dir.join(format!("{name}.after.jpg")), j).unwrap();
            }
            println!("{name} {w}x{h} enhance ms={total:.0} finger ms={finger:.0}");
        }
    }
}
