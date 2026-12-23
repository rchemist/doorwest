//! 정밀 펴기: UVDoc 그물 모형(ONNX)을 tract로 돌려 종이 전체를 편다.
//!
//! 흐름: 쪽을 488×712 RGB로 줄여 모형에 넣기 → 뒤로 매핑 그물 45×31(정규화 좌표
//! −1..1, 모서리 정렬) → 그물 절점을 원본 px로 옮겨 종이의 자연 크기(행·열 폴리라인
//! 길이 평균)를 잰다 → 그물을 출력 크기로 3차(Catmull-Rom) 확대 → 원본 그림을 3차
//! 샘플로 그물대로 다시 읽는다. 그물이 접혔거나(뒤집힌 칸) 경계가 쪽 밖이면 그 방식을
//! 버린다(`None`). 정밀 → 기본(S) → 원본 순으로 내려가는 사슬은 `dewarp::dewarp_jpeg_chain`에 있다.
//!
//! 모델 파일(32MB)은 앱에 묶어 두지 않는다. 사용자가 정밀을 고를 때만
//! `<files_dir>/models/uvdoc_grid.onnx`로 받고 크기·SHA-256을 확인한다. 받는 곳·출처는
//! 정보 화면 오픈소스 고지(UVDoc)에 적는다. 앱이 내는 네트워크 요청은 이것 하나다.
//!
//! 모형 준비가 끝난 상태(실행 계획)는 세션 동안 돌려 쓴다. 쪽마다 32MB를 다시 읽지 않게.

use std::fs::{self, File, Metadata};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;

use crate::dewarp;

// ── 상수 ───────────────────────────────────────────────────────────────────

/// 모델을 받는 주소. 앱이 내는 네트워크 요청은 이것 하나다.
const MODEL_URL: &str =
    "https://github.com/rchemist/doorwest-models/releases/download/uvdoc-v1/uvdoc_grid.onnx";
/// 받을 파일의 크기와 SHA-256(16진수). 둘 다 맞아야 설치된 것으로 본다.
const MODEL_LEN: u64 = 31_600_799;
const MODEL_SHA256: &str = "2515affe6e3a13a6e3ff837379364576b0ce45de14dda137d4b88034ec4520cc";
/// 모델 폴더(`files_dir` 아래)와 파일 이름. 받는 동안은 `.part`에 쓴다.
const MODELS_DIR: &str = "models";
const MODEL_FILE: &str = "uvdoc_grid.onnx";
const PART_FILE: &str = "uvdoc_grid.onnx.part";
/// 연결·읽기 제한 시간과 진행 알림 최소 간격.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
/// 요청 머리말. 개인 정보 없이 앱 이름만.
const USER_AGENT: &str = "DoorWest";

/// 모형 입력 크기(가로 × 세로)와 출력 그물 크기(행 × 열).
const NET_W: usize = 488;
const NET_H: usize = 712;
const GRID_ROWS: usize = 45;
const GRID_COLS: usize = 31;
/// 그물 절점이 쪽 밖으로 나가도 되는 양(정규화 0..1 기준).
const BOUNDS_SLACK: f32 = 0.02;
/// 확대한 지도의 야코비(2×2 행렬식) 허용 범위. 쪽이 사진에서 작게 찍히거나 비스듬하면
/// 정상 결과도 0.15까지 내려간다(DocUNet 실측). 접힘(0 이하)은 단조 검사가 따로 잡는다.
const JAC_MIN: f32 = 0.1;
const JAC_MAX: f32 = 3.0;
/// 그물이 덮는 종이의 가로·세로 축척 비 허용 범위.
const ASPECT_MIN: f32 = 0.5;
const ASPECT_MAX: f32 = 2.0;

// ── 모델 파일: 상태·삭제 ─────────────────────────────────────────────────────

/// 받은 모델의 상태.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModelStatus {
    /// 파일 크기와 SHA-256이 둘 다 맞을 때만 참.
    pub installed: bool,
    /// 디스크에 있는 파일 크기(없으면 0).
    pub bytes: u64,
}

/// 모델 폴더 `<files_dir>/models`.
pub(crate) fn models_dir() -> PathBuf {
    crate::files_dir().join(MODELS_DIR)
}

/// 받은 모델이 쓸 수 있는 상태로 있는지 본다(모델 폴더 `dir`).
/// 첫 확인 때만 32MB의 해시를 계산하고, 그 뒤에는 파일이 바뀌지 않았는지만 본다.
pub(crate) fn status(dir: &Path) -> ModelStatus {
    let path = dir.join(MODEL_FILE);
    match fs::metadata(&path) {
        Ok(meta) => file_status(&path, &meta, ModelId { len: MODEL_LEN, sha: MODEL_SHA256 }),
        Err(_) => ModelStatus { installed: false, bytes: 0 },
    }
}

/// 모델 폴더 `dir`에서 모델과 받다 만 파일(.part)을 지운다. 모델이 없어졌으면 참.
/// 돌려 쓰던 실행 계획과 해시 캐시도 함께 비운다.
pub(crate) fn delete(dir: &Path) -> bool {
    let _ = fs::remove_file(dir.join(MODEL_FILE));
    let _ = fs::remove_file(dir.join(PART_FILE));
    *lock(&VERIFIED) = None;
    *lock(&PLAN) = None;
    !dir.join(MODEL_FILE).exists()
}

/// 모델 파일의 신원: 기대하는 크기와 SHA-256(16진수).
#[derive(Debug, Clone, Copy)]
struct ModelId<'a> {
    len: u64,
    sha: &'a str,
}

/// 파일을 읽어 크기·SHA-256을 확인한다. 파일이 없으면 `None`.
fn file_status(path: &Path, meta: &Metadata, id: ModelId<'_>) -> ModelStatus {
    ModelStatus { installed: verified(path, meta, id), bytes: meta.len() }
}

/// 파일 신원: 크기·수정 시각·inode. 해시를 계산한 결과의 캐시 열쇠다.
/// 파일이 바뀌면(다시 받으면) 열쇠가 달라져 다시 확인한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileKey {
    len: u64,
    mtime_ns: u128,
    inode: u64,
}

fn file_key(meta: &Metadata) -> FileKey {
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        meta.ino()
    };
    #[cfg(not(unix))]
    let inode = 0;
    FileKey { len: meta.len(), mtime_ns, inode }
}

/// 해시까지 확인한 결과(파일 신원 → 맞는지).
static VERIFIED: Mutex<Option<(FileKey, bool)>> = Mutex::new(None);

/// 잠금을 얻는다. 다른 스레드가 패닉으로 놓친 잠금도 들어 있던 값은 그대로 쓸 수 있어서 푼다.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 파일이 기대하는 모델인지(크기·SHA-256). 결과는 파일 신원으로 캐시한다.
/// 읽을 수 없을 때는 캐시하지 않는다(다음 호출에 다시 시도하게).
fn verified(path: &Path, meta: &Metadata, id: ModelId<'_>) -> bool {
    let key = file_key(meta);
    if let Some((k, v)) = *lock(&VERIFIED) {
        if k == key {
            return v;
        }
    }
    if meta.len() != id.len {
        *lock(&VERIFIED) = Some((key, false));
        return false;
    }
    let Some(sha) = sha256_file(path) else {
        return false;
    };
    let ok = sha == id.sha;
    *lock(&VERIFIED) = Some((key, ok));
    ok
}

/// 시험용: 해시를 계산한 횟수(캐시가 묶이는지 본다).
#[cfg(test)]
static HASHINGS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 파일 전체의 SHA-256(16진수). 읽지 못하면 `None`.
fn sha256_file(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match f.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    #[cfg(test)]
    HASHINGS.fetch_add(1, Ordering::Relaxed);
    Some(hex(&hasher.finalize()))
}

/// 바이트를 16진수로.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

// ── 모델 받기 ───────────────────────────────────────────────────────────────

/// 모델을 받는다(모델 폴더 `dir`). 이것이 앱의 유일한 네트워크 요청이다.
///
/// * 한 번에 하나만 받는다. 받는 동안의 둘째 호출은 `Err`(받기 거절)이다.
/// * GitHub은 받는 주소를 `objects.githubusercontent.com`으로 돌려 보내므로 넘김을 따른다.
/// * 연결 15초·읽기 60초 제한. 시간이 다 되면 실패다.
/// * 받는 동안 `PROGRESS_EVERY`마다 `on_progress(받은 바이트, 전체 바이트)`를 부른다(처음과 끝은 꼭).
/// * 받은 것이 크기·SHA-256과 맞아야 `uvdoc_grid.onnx`으로 이름을 옮긴다(한 번에 바뀐다).
///   어느 단계가 실패하든 받다 만 파일(.part)을 지우고 `Err`이다.
pub(crate) fn download(dir: &Path, on_progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let _one_at_a_time = DownloadGuard::acquire().ok_or("already downloading")?;
    fs::create_dir_all(dir).map_err(|e| format!("create models dir: {e}"))?;
    let agent = ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(READ_TIMEOUT)
        .build();
    let resp = agent.get(MODEL_URL).call().map_err(|e| format!("request: {e}"))?;
    // 서버가 알려 주는 길이가 기대와 다르면(주소가 바뀌었거나 오류 화면) 받기 전에 그만둔다.
    if let Some(len) = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()) {
        if len != MODEL_LEN {
            return Err(format!("unexpected content length {len}"));
        }
    }
    let mut body = resp.into_reader();
    let id = ModelId { len: MODEL_LEN, sha: MODEL_SHA256 };
    receive(&mut body, &dir.join(PART_FILE), &dir.join(MODEL_FILE), id, on_progress)
}

/// 한 번에 하나만 받게 하는 표시.
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

/// 받기 동안만 켜지는 표시. 범위를 벗어나면(패닉일 때도) 풀린다.
struct DownloadGuard(());

impl DownloadGuard {
    /// 다른 받기가 없으면 표시를 켜고 `Some`. 이미 받는 중이면 `None`.
    fn acquire() -> Option<Self> {
        DOWNLOADING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(()))
    }
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING.store(false, Ordering::Release);
    }
}

/// 진행 알림 간격 조절: 처음엔 바로, 그 뒤엔 `PROGRESS_EVERY`마다 한 번.
#[derive(Default)]
struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    /// `now`에 알려도 되는지. 알리기로 하면 다음 허용 시각을 `now`로부터 센다.
    /// 시계가 거꾸로 가면(같은 순간으로 접혀도) 알리지 않는다.
    fn ready(&mut self, now: Instant) -> bool {
        let due = self.last.is_none_or(|t| now.duration_since(t) >= PROGRESS_EVERY);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// `reader`의 내용을 `part`에 쓰면서 해시를 같이 계산한다. 다 받으면 크기와 SHA-256(`id`)을
/// 확인하고 맞으면 `final_`로 이름을 옮긴다(같은 폴더 안이라 한 번에 바뀐다). 실패하면
/// `part`를 지운다. 끝에 파일을 다시 읽지 않게 받는 동안 해시를 계산한다.
/// 기대보다 길면 그 자리에서 그만둔다.
fn receive(
    reader: &mut impl Read,
    part: &Path,
    final_: &Path,
    id: ModelId<'_>,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let mut throttle = Throttle::default();
    let mut hasher = Sha256::new();
    let mut file = File::create(part).map_err(|e| format!("create part: {e}"))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut got: u64 = 0;
    let mut failure: Option<String> = None;
    on_progress(0, id.len);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                failure = Some(format!("read: {e}"));
                break;
            }
        };
        got += n as u64;
        if got > id.len {
            failure = Some(format!("longer than {} bytes", id.len));
            break;
        }
        hasher.update(&buf[..n]);
        if let Err(e) = file.write_all(&buf[..n]) {
            failure = Some(format!("write: {e}"));
            break;
        }
        if throttle.ready(Instant::now()) {
            on_progress(got, id.len);
        }
    }
    drop(file);
    let outcome = match failure {
        Some(e) => Err(e),
        None if got != id.len => Err(format!("short: {got} of {} bytes", id.len)),
        None => {
            on_progress(got, id.len);
            if hex(&hasher.finalize()) != id.sha {
                Err("sha256 mismatch".into())
            } else {
                fs::rename(part, final_).map_err(|e| format!("rename: {e}"))
            }
        }
    };
    if outcome.is_err() {
        let _ = fs::remove_file(part);
    }
    outcome
}

// ── 모형 실행 ───────────────────────────────────────────────────────────────

/// 준비가 끝난 모형(실행 계획).
type Plan = Arc<TypedRunnableModel>;

/// 돌려 쓰는 실행 계획(파일 신원 → 계획). 모델을 지우면 비운다.
static PLAN: Mutex<Option<(FileKey, Plan)>> = Mutex::new(None);

/// 정밀 단계: 모델이 있으면(모델 폴더 `dir`) 그물을 구해 검사하고 원본(`rgb`, `w`×`h`)을
/// 다시 읽는다. 출력 크기는 그물에서 잰 종이의 자연 크기(입력 긴 변을 넘지 않는다)라서
/// 좁은 영수증이 사진 종횡비로 늘어나지 않는다. 모델이 없거나 그물을 버리면
/// `None`(사슬이 기본으로 내려간다).

///
/// `framed`: 입력이 문서 스캐너가 이미 쪽에 맞춰 자른 그림이면 참. 배경이 안 보이면 UVDoc은
/// 가장자리 띠를 배경으로 보고 쪽 안쪽까지만 펴서 가장자리 글자를 잘라 먹는다(DocUNet을
/// 스캐너처럼 자른 133장: 덮는 면적 중앙 0.84·최소 0.66). 그래서 편 그물은 그대로 두고 바깥에
/// 절점 줄을 직선으로 덧붙여 그림 테두리까지 넓힌다(`extend_to_frame`). 배경이 보이는 사진이면 거짓.
pub(crate) fn rectify(dir: &Path, w: usize, h: usize, rgb: &[u8], framed: bool) -> Option<(usize, usize, Vec<u8>)> {
    let plan = plan(dir)?;
    let grid = infer(&plan, w, h, rgb)?;
    let (ow, oh) = natural_size(&grid, w, h);
    check_grid(&grid, w, h, ow, oh).ok()?;
    // 카메라 원본(12MP)이면 쪽의 자연 크기가 3000px을 넘는다. 출력은 스캐너·자르기와 같은 긴 변
    // `OUT_MAX_SIDE`로 맞춘다: 원본을 영역 평균으로 먼저 줄이고(축소 계단 없음) 그 위에서 읽는다.
    // 그물은 −1..1 정규 좌표라 원본 크기가 바뀌어도 그대로 쓴다.
    let small;
    let (w, h, rgb) = match shrink_for_output(w, h, rgb, ow.max(oh)) {
        Some((sw, sh, px)) => {
            small = px;
            (sw, sh, small.as_slice())
        }
        None => (w, h, rgb),
    };
    let (ow, oh) = natural_size(&grid, w, h);
    if !framed {
        return Some((ow, oh, remap(w, h, ow, oh, rgb, &grid)));
    }
    let wide = extend_to_frame(&grid);
    let (ow, oh) = natural_size(&wide, w, h);
    Some((ow, oh, remap_with(w, h, ow, oh, rgb, &wide, Some(PAPER))))
}

/// 정밀 출력의 긴 변 상한. 스캐너 쪽·자르기(`scan_crop`)와 같다(12MP 원본에서 쪽당 3700px,
/// PDF가 쪽당 수 MB로 커지고 Mi 8에서 뒤 단계가 느려졌다).
pub(crate) const OUT_MAX_SIDE: usize = 2000;

/// 쪽의 자연 긴 변(`page_long`)이 `OUT_MAX_SIDE`를 넘으면 원본을 같은 비로 영역 평균 축소한
/// (w, h, rgb)를 돌려준다. 넘지 않으면 `None`(원본 그대로 쓴다).
fn shrink_for_output(w: usize, h: usize, rgb: &[u8], page_long: usize) -> Option<(usize, usize, Vec<u8>)> {
    if page_long <= OUT_MAX_SIDE || w < 2 || h < 2 {
        return None;
    }
    let k = OUT_MAX_SIDE as f64 / page_long as f64;
    let sw = ((w as f64 * k).round() as usize).max(2);
    let sh = ((h as f64 * k).round() as usize).max(2);
    Some((sw, sh, crate::capture::area_resize(w, h, rgb, sw, sh)))
}

/// 덧붙일 절점 줄 수의 상한(한쪽). 모형이 쪽의 절반쯤만 쪽으로 본 경우까지 되찾는다.
const EXTEND_MAX: usize = 12;

/// 그물 바깥에 절점 줄을 직선으로 덧붙여 그림 테두리(−1, 1)까지 넓힌다. 안쪽 절점은 그대로라
/// 편 모양은 바뀌지 않고, 잘려 나갈 가장자리 띠만 같은 기울기로 이어 붙는다. 쪽마다 덧붙일
/// 줄 수는 남은 틈 ÷ 끝 칸 폭(반올림).
fn extend_to_frame(grid: &Grid) -> Grid {
    let (rows, cols) = (grid.rows, grid.cols);
    let mean = |n: usize, f: &dyn Fn(usize) -> f32| (0..n).map(f).sum::<f32>() / n as f32;
    let steps = |gap: f32, step: f32| -> usize {
        if step <= 1e-4 || gap <= 0.0 { 0 } else { ((gap / step).round() as usize).min(EXTEND_MAX) }
    };
    // 틈은 가장 큰 줄·열 기준(휜 가장자리에서도 잘리지 않게), 칸 폭은 평균. 테두리를 넘는
    // 칸은 `remap`이 흰 종이로 채운다.
    let most = |n: usize, f: &dyn Fn(usize) -> f32| (0..n).map(f).fold(0f32, f32::max);
    let nl = steps(most(rows, &|r| grid.get(r, 0)[0] + 1.0), mean(rows, &|r| grid.get(r, 1)[0] - grid.get(r, 0)[0]));
    let nr = steps(
        most(rows, &|r| 1.0 - grid.get(r, cols - 1)[0]),
        mean(rows, &|r| grid.get(r, cols - 1)[0] - grid.get(r, cols - 2)[0]),
    );
    let nt = steps(most(cols, &|c| grid.get(0, c)[1] + 1.0), mean(cols, &|c| grid.get(1, c)[1] - grid.get(0, c)[1]));
    let nb = steps(
        most(cols, &|c| 1.0 - grid.get(rows - 1, c)[1]),
        mean(cols, &|c| grid.get(rows - 1, c)[1] - grid.get(rows - 2, c)[1]),
    );
    // 가로로 먼저(원래 줄마다), 그다음 세로로(넓힌 열마다) 끝 두 절점의 직선을 잇는다.
    let (er, ec) = (rows + nt + nb, cols + nl + nr);
    let mut out = Grid::new(er, ec);
    let lin = |a: [f32; 2], b: [f32; 2], k: f32| [a[0] + k * (a[0] - b[0]), a[1] + k * (a[1] - b[1])];
    for r in 0..rows {
        for c in 0..ec {
            let v = if c < nl {
                lin(grid.get(r, 0), grid.get(r, 1), (nl - c) as f32)
            } else if c >= nl + cols {
                lin(grid.get(r, cols - 1), grid.get(r, cols - 2), (c + 1 - nl - cols) as f32)
            } else {
                grid.get(r, c - nl)
            };
            out.set(r + nt, c, v[0], v[1]);
        }
    }
    for c in 0..ec {
        for r in 0..nt {
            let v = lin(out.get(nt, c), out.get(nt + 1, c), (nt - r) as f32);
            out.set(r, c, v[0], v[1]);
        }
        for r in nt + rows..er {
            let v = lin(out.get(nt + rows - 1, c), out.get(nt + rows - 2, c), (r + 1 - nt - rows) as f32);
            out.set(r, c, v[0], v[1]);
        }
    }
    out
}

/// 받은 모델의 실행 계획. 모델이 없거나 해시가 맞지 않으면 `None`.
/// 첫 호출만 파일을 읽어 준비하고(수백 ms), 그 뒤에는 같은 파일이면 돌려 쓴다.
fn plan(dir: &Path) -> Option<Plan> {
    let path = dir.join(MODEL_FILE);
    let meta = fs::metadata(&path).ok()?;
    if !verified(&path, &meta, ModelId { len: MODEL_LEN, sha: MODEL_SHA256 }) {
        return None;
    }
    let key = file_key(&meta);
    if let Some((k, p)) = lock(&PLAN).as_ref() {
        if *k == key {
            return Some(Arc::clone(p));
        }
    }
    // 파일을 읽고 그래프를 정리하는 동안은 잠금을 잡지 않는다.
    let plan = load_plan(&path)?;
    *lock(&PLAN) = Some((key, Arc::clone(&plan)));
    Some(plan)
}

/// ONNX 파일을 읽어 최적화하고 바로 돌릴 수 있는 계획으로 만든다.
fn load_plan(path: &Path) -> Option<Plan> {
    tract_onnx::onnx()
        .model_for_path(path)
        .ok()?
        .into_optimized()
        .ok()?
        .into_runnable()
        .ok()
}

/// 모형에 그림을 넣어 뒤로 매핑 그물을 얻는다.
fn infer(plan: &Plan, w: usize, h: usize, rgb: &[u8]) -> Option<Grid> {
    let input: TValue = Tensor::from(prep_input(w, h, rgb)).into();
    let out = plan.run(tvec![input]).ok()?;
    let view = out.first()?.to_plain_array_view::<f32>().ok()?;
    if view.shape() != [1, 2, GRID_ROWS, GRID_COLS].as_slice() {
        return None;
    }
    let mut grid = Grid::new(GRID_ROWS, GRID_COLS);
    for r in 0..GRID_ROWS {
        for c in 0..GRID_COLS {
            // (1, 2, 행, 열): 채널 0은 x, 1은 y.
            grid.set(r, c, view[[0, 0, r, c]], view[[0, 1, r, c]]);
        }
    }
    Some(grid)
}

/// 모형 입력: 그림을 488×712로 줄여(쌍선형, `cv2.resize`와 같은 자리) RGB 채널·행·열 차례로
/// 0..1. 원본 종횡비와 상관없이 모형 크기에 맞춘다.
fn prep_input(w: usize, h: usize, rgb: &[u8]) -> Tensor {
    let mut v = vec![0f32; 3 * NET_W * NET_H];
    if w > 0 && h > 0 {
        let (xs, ys) = (axis_map(NET_W, w), axis_map(NET_H, h));
        for (y, &(y0, y1, fy)) in ys.iter().enumerate() {
            for (x, &(x0, x1, fx)) in xs.iter().enumerate() {
                for c in 0..3 {
                    let p = |xx: usize, yy: usize| rgb[(yy * w + xx) * 3 + c] as f32;
                    let g = (p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx) * (1.0 - fy)
                        + (p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx) * fy;
                    v[(c * NET_H + y) * NET_W + x] = g / 255.0;
                }
            }
        }
    }
    Tensor::from_shape(&[1, 3, NET_H, NET_W], &v).expect("짝이 맞는 모양")
}

/// 출력 축의 각 칸이 입력 축의 어디에서 오는지: (앞 칸, 뒤 칸, 뒤 칸의 무게).
/// 출력 칸의 중심을 입력에 옮겨 놓는다: (i + 0.5) × 비율 − 0.5. 쪽 밖은 가장자리로.
fn axis_map(n_out: usize, n_in: usize) -> Vec<(usize, usize, f32)> {
    let last = (n_in - 1) as f32;
    (0..n_out)
        .map(|i| {
            let s = ((i as f32 + 0.5) * n_in as f32 / n_out as f32 - 0.5).clamp(0.0, last);
            let i0 = (s.floor() as usize).min(n_in - 1);
            let i1 = (i0 + 1).min(n_in - 1);
            (i0, i1, s - i0 as f32)
        })
        .collect()
}

// ── 그물 기하 ───────────────────────────────────────────────────────────────

/// 뒤로 매핑 그물: 출력의 (행, 열) 점이 입력의 어디인지.
/// 좌표는 정규화(−1..1, 모서리 정렬: −1은 0행·0열, 1은 마지막 행·열)다.
#[derive(Debug, Clone, PartialEq)]
struct Grid {
    rows: usize,
    cols: usize,
    /// (행, 열, xy) 차례.
    xy: Vec<f32>,
}

impl Grid {
    fn new(rows: usize, cols: usize) -> Self {
        Grid { rows, cols, xy: vec![0.0; rows * cols * 2] }
    }

    /// 입력을 그대로 옮기는 그물(시험용).
    #[cfg(test)]
    fn identity(rows: usize, cols: usize) -> Self {
        Grid::scaled(rows, cols, 1.0, 1.0)
    }

    /// 입력의 정중앙 `sx`×`sy` 덩이를 출력 전체로 펴는 그물(시험용).
    #[cfg(test)]
    fn scaled(rows: usize, cols: usize, sx: f32, sy: f32) -> Self {
        let mut g = Grid::new(rows, cols);
        for r in 0..rows {
            for c in 0..cols {
                g.set(r, c, sx * node_pos(c, cols), sy * node_pos(r, rows));
            }
        }
        g
    }

    fn get(&self, r: usize, c: usize) -> [f32; 2] {
        let i = (r * self.cols + c) * 2;
        [self.xy[i], self.xy[i + 1]]
    }

    fn set(&mut self, r: usize, c: usize, x: f32, y: f32) {
        let i = (r * self.cols + c) * 2;
        self.xy[i] = x;
        self.xy[i + 1] = y;
    }
}

/// 축의 `i`번째 절점 자리를 −1..1로(모서리 정렬). 절점이 하나면 가운데(시험용).
#[cfg(test)]
fn node_pos(i: usize, n: usize) -> f32 {
    if n <= 1 {
        0.0
    } else {
        2.0 * i as f32 / (n - 1) as f32 - 1.0
    }
}

/// 그물을 버리는 이유.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridFlaw {
    /// 그물이나 쪽이 너무 작다.
    Shape,
    /// 걸음이 0 이하인 칸이 있다(뒤집힌·접힌 그물).
    Fold,
    /// 절점이 쪽 밖으로 너무 나갔다.
    Bounds,
    /// 그물이 덮는 종이의 가로·세로 축척 비가 허용 범위 밖이다.
    Aspect,
    /// 확대한 지도의 야코비가 허용 범위 밖이다(국소 접힘, 지나친 확대나 축소).
    Jacobian,
}

/// 그물을 쓸 만한지 본다. `w`×`h`는 입력(원본 사진) 크기, `ow`×`oh`는 출력(자연 크기)이다.
/// 쓸 만하면 (야코비 최소, 최대)를 돌려준다.
///
/// 1. 접힘: 모든 걸음이 양수여야 한다(x는 열 방향, y는 행 방향). 뒤집힌 칸이 있으면 그물이 접힌 것이다.
/// 2. 경계: 모든 절점이 쪽 안(±2% 여유)에 있어야 한다.
/// 3. 종횡비: 출력 크기는 그물에서 정하지만(자연 크기), 극단적인 그물은 여전히 걸러야 한다.
///    그물이 덮는 가로·세로 폭의 비가 0.5–2 밖이면(종이가 가로로 긴 띠로 그려졌다면) 버린다.
/// 4. 야코비: 확대한 지도의 2×2 행렬식(입력 px²/출력 px²)이 모든 화소에서 0.1–3 안이어야 한다.
fn check_grid(grid: &Grid, w: usize, h: usize, ow: usize, oh: usize) -> Result<(f32, f32), GridFlaw> {
    if grid.rows < 2
        || grid.cols < 2
        || w < 2
        || h < 2
        || ow < 2
        || oh < 2
        || grid.xy.len() != grid.rows * grid.cols * 2
    {
        return Err(GridFlaw::Shape);
    }
    let (lo, hi) = (-BOUNDS_SLACK, 1.0 + BOUNDS_SLACK);
    for r in 0..grid.rows {
        for c in 0..grid.cols {
            let [x, y] = grid.get(r, c);
            let (u, v) = ((x + 1.0) * 0.5, (y + 1.0) * 0.5);
            if !u.is_finite() || !v.is_finite() || !(lo..=hi).contains(&u) || !(lo..=hi).contains(&v) {
                return Err(GridFlaw::Bounds);
            }
            if c + 1 < grid.cols && grid.get(r, c + 1)[0] <= x {
                return Err(GridFlaw::Fold);
            }
            if r + 1 < grid.rows && grid.get(r + 1, c)[1] <= y {
                return Err(GridFlaw::Fold);
            }
        }
    }
    let width = (0..grid.rows).map(|r| grid.get(r, grid.cols - 1)[0] - grid.get(r, 0)[0]).sum::<f32>()
        / grid.rows as f32;
    let height = (0..grid.cols).map(|c| grid.get(grid.rows - 1, c)[1] - grid.get(0, c)[1]).sum::<f32>()
        / grid.cols as f32;
    if !(ASPECT_MIN..=ASPECT_MAX).contains(&(width / height)) {
        return Err(GridFlaw::Aspect);
    }
    let (jmin, jmax) = jacobian_range(grid, w, h, ow, oh);
    if !(jmin >= JAC_MIN && jmax <= JAC_MAX && jmin <= jmax) {
        return Err(GridFlaw::Jacobian);
    }
    Ok((jmin, jmax))
}

/// 그물이 덮는 종이의 자연 크기(출력 `ow`×`oh`)를 잰다. 절점을 원본 px(`X=(gx+1)(w−1)/2`,
/// `Y=(gy+1)(h−1)/2`)로 옮긴 뒤, 행 폴리라인 길이의 평균이 가로, 열 폴리라인 길이의 평균이
/// 세로다. 좁은 영수증이 사진 배경과 함께 찍혀도 출력이 사진 종횡비로 늘어나지 않게 한다.
/// 긴 변이 입력의 긴 변을 넘으면 두 변을 같은 비율로 줄인다(입력보다 크게 확대하지 않는다).
/// 반올림하되 각 변 최소 2px.
fn natural_size(grid: &Grid, w: usize, h: usize) -> (usize, usize) {
    if grid.rows < 2 || grid.cols < 2 || w < 2 || h < 2 || grid.xy.len() != grid.rows * grid.cols * 2 {
        return (2, 2);
    }
    // 정규화(−1..1)를 원본 px로 바꾸는 계수.
    let (kx, ky) = (0.5 * (w - 1) as f32, 0.5 * (h - 1) as f32);
    // 가로: 행 폴리라인(열 따라) 길이의 행 평균. 세로: 열 폴리라인(행 따라) 길이의 열 평균.
    let mut sw = 0.0;
    for r in 0..grid.rows {
        let mut prev = grid.get(r, 0);
        for c in 1..grid.cols {
            let cur = grid.get(r, c);
            sw += ((cur[0] - prev[0]) * kx).hypot((cur[1] - prev[1]) * ky);
            prev = cur;
        }
    }
    let out_w = sw / grid.rows as f32;
    let mut sh = 0.0;
    for c in 0..grid.cols {
        let mut prev = grid.get(0, c);
        for r in 1..grid.rows {
            let cur = grid.get(r, c);
            sh += ((cur[0] - prev[0]) * kx).hypot((cur[1] - prev[1]) * ky);
            prev = cur;
        }
    }
    let out_h = sh / grid.cols as f32;
    let (long_in, long_out) = (w.max(h) as f32, out_w.max(out_h));
    let s = if long_out > long_in { long_in / long_out } else { 1.0 };
    ((out_w * s).round().max(2.0) as usize, (out_h * s).round().max(2.0) as usize)
}

/// Catmull-Rom(a = −0.5) 보간 무게 4개. `t`는 0..1.
fn cr_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// 축의 실수 자리 `g`(절점 좌표)에서 쓸 절점 4개와 Catmull-Rom 무게. 절점 색인은
/// 가장자리를 복제해 막는다(바깥 색인은 안쪽 끝 절점으로).
fn cr_axis(g: f32, n: usize) -> ([usize; 4], [f32; 4]) {
    let i1 = (g.floor() as usize).min(n - 1);
    let t = g - i1 as f32;
    ([i1.saturating_sub(1), i1, (i1 + 1).min(n - 1), (i1 + 2).min(n - 1)], cr_weights(t))
}

/// 그물 확대기. 바깥에 절점 한 겹을 직선으로 늘려 덧대고(가장자리 칸 기울기가 눌리지 않게),
/// 출력 열마다의 절점 색인·무게를 미리 구해 둔다. 줄 하나는 세로 보간(절점 열 수만큼)
/// 뒤 가로 보간(4탭) 한 번이라 화소마다 무게를 다시 셈하지 않는다.
struct MapEval {
    /// 덧댄 그물((rows+2)×(cols+2)). 바깥 절점 = 2 × 끝 절점 − 안쪽 이웃.
    ext: Vec<[f32; 2]>,
    rows: usize,
    cols: usize,
    oh: usize,
    /// 출력 열마다 (덧댄 그물의 첫 열 색인, 무게 4).
    xs: Vec<(usize, [f32; 4])>,
}

impl MapEval {
    fn new(grid: &Grid, ow: usize, oh: usize) -> Self {
        let (rows, cols) = (grid.rows, grid.cols);
        let (er, ec) = (rows + 2, cols + 2);
        let mut ext = vec![[0f32; 2]; er * ec];
        for r in 0..rows {
            for c in 0..cols {
                ext[(r + 1) * ec + c + 1] = grid.get(r, c);
            }
        }
        // 가로 바깥(안쪽 줄), 그다음 세로 바깥(모퉁이 포함)을 직선으로 늘린다.
        let lin = |a: [f32; 2], b: [f32; 2]| [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]];
        for r in 1..=rows {
            ext[r * ec] = lin(ext[r * ec + 1], ext[r * ec + 2]);
            ext[r * ec + ec - 1] = lin(ext[r * ec + ec - 2], ext[r * ec + ec - 3]);
        }
        for c in 0..ec {
            ext[c] = lin(ext[ec + c], ext[2 * ec + c]);
            ext[(er - 1) * ec + c] = lin(ext[(er - 2) * ec + c], ext[(er - 3) * ec + c]);
        }
        let xs = (0..ow)
            .map(|x| {
                let gx = if ow > 1 { x as f32 * (cols - 1) as f32 / (ow - 1) as f32 } else { 0.0 };
                node_span(gx, cols)
            })
            .collect();
        MapEval { ext, rows, cols, oh, xs }
    }

    /// 출력 줄 `y`의 지도를 `out`(길이 `2 * ow`)에 쓴다. 칸마다 정규화 (x, y).
    fn row(&self, y: usize, out: &mut [f32]) {
        let gy = if self.oh > 1 { y as f32 * (self.rows - 1) as f32 / (self.oh - 1) as f32 } else { 0.0 };
        let (r0, wy) = node_span(gy, self.rows);
        let ec = self.cols + 2;
        // 세로 보간: 덧댄 열마다 한 값.
        let mut col = vec![[0f32; 2]; ec];
        for (c, v) in col.iter_mut().enumerate() {
            for k in 0..4 {
                let n = self.ext[(r0 + k) * ec + c];
                v[0] += wy[k] * n[0];
                v[1] += wy[k] * n[1];
            }
        }
        for (x, &(c0, wx)) in self.xs.iter().enumerate() {
            let mut m = [0f32; 2];
            for k in 0..4 {
                m[0] += wx[k] * col[c0 + k][0];
                m[1] += wx[k] * col[c0 + k][1];
            }
            out[2 * x] = m[0];
            out[2 * x + 1] = m[1];
        }
    }
}

/// 절점 좌표 `g`(0..n−1)에서 덧댄 그물의 첫 절점 색인과 Catmull-Rom 무게 4.
/// 덧댄 그물에서 절점 i는 색인 i+1이라, 쓸 절점 i−1..i+2는 색인 i..i+3이다.
fn node_span(g: f32, n: usize) -> (usize, [f32; 4]) {
    let i = (g.max(0.0).floor() as usize).min(n.saturating_sub(2));
    (i, cr_weights((g - i as f32).clamp(0.0, 1.0)))
}

/// 그물을 절점 좌표(연속)에서 분리 3차(Catmull-Rom)로 읽는다(시험용 한 점).
#[cfg(test)]
fn map_at(grid: &Grid, gx: f32, gy: f32) -> [f32; 2] {
    // 출력 크기를 절점 수로 잡으면 열 x는 절점 좌표 x와 같다. 한 점만 쓰므로 줄을 만든다.
    let ev = MapEval::new(grid, 1, 1);
    let ec = grid.cols + 2;
    let (r0, wy) = node_span(gy, grid.rows);
    let (c0, wx) = node_span(gx, grid.cols);
    let mut m = [0f32; 2];
    for a in 0..4 {
        for b in 0..4 {
            let n = ev.ext[(r0 + a) * ec + c0 + b];
            m[0] += wy[a] * wx[b] * n[0];
            m[1] += wy[a] * wx[b] * n[1];
        }
    }
    m
}

/// 출력 줄 `y`의 지도를 `out`에 쓴다(시험용. 실제 경로는 `MapEval`을 한 번 만들어 돌려 쓴다).
#[cfg(test)]
fn row_map(grid: &Grid, y: usize, ow: usize, oh: usize, out: &mut [f32]) {
    MapEval::new(grid, ow, oh).row(y, out);
}

/// 확대한 지도의 야코비 행렬식(국소 면적 축척, 입력 px²/출력 px²)의 최소·최대.
/// `w`×`h`는 입력(정규화를 입력 px로 바꾸는 계수), `ow`×`oh`는 출력(지도를 잰 크기와 걸음).
/// 모든 화소에서 ±1px 중심 차분으로 본다(쪽 가장자리는 한쪽 차분). 줄 셋만 들고 돌아서
/// 지도 전체를 메모리에 두지 않는다.
fn jacobian_range(grid: &Grid, w: usize, h: usize, ow: usize, oh: usize) -> (f32, f32) {
    // 정규화(−1..1)를 입력 px로 바꾸는 계수(분자). 걸음은 출력 px.
    let (kx, ky) = (0.5 * (w - 1) as f32, 0.5 * (h - 1) as f32);
    let ev = MapEval::new(grid, ow, oh);
    let mut prev = vec![0f32; 2 * ow];
    let mut cur = vec![0f32; 2 * ow];
    let mut next = vec![0f32; 2 * ow];
    ev.row(0, &mut cur);
    ev.row(1, &mut next);
    let mut jmin = f32::INFINITY;
    let mut jmax = f32::NEG_INFINITY;
    for y in 0..oh {
        // 세로 차분에 쓸 두 줄과 그 거리(px).
        let (ya, yb, dy) = if y == 0 {
            (&cur, &next, 1.0)
        } else if y + 1 == oh {
            (&prev, &cur, 1.0)
        } else {
            (&prev, &next, 2.0)
        };
        for x in 0..ow {
            let (xa, xb, dx) = if x == 0 {
                (0, 1, 1.0)
            } else if x + 1 == ow {
                (ow - 2, ow - 1, 1.0)
            } else {
                (x - 1, x + 1, 2.0)
            };
            let (i, j) = (2 * xa, 2 * xb);
            let dmx_dx = (cur[j] - cur[i]) * kx / dx;
            let dmy_dx = (cur[j + 1] - cur[i + 1]) * ky / dx;
            let dmx_dy = (yb[j] - ya[j]) * kx / dy;
            let dmy_dy = (yb[j + 1] - ya[j + 1]) * ky / dy;
            let det = dmx_dx * dmy_dy - dmx_dy * dmy_dx;
            jmin = jmin.min(det);
            jmax = jmax.max(det);
        }
        if y + 2 < oh {
            std::mem::swap(&mut prev, &mut cur);
            std::mem::swap(&mut cur, &mut next);
            ev.row(y + 2, &mut next);
        }
    }
    (jmin, jmax)
}

/// 그물대로 원본(`w`×`h`)을 다시 읽어 출력(`ow`×`oh` RGB)을 만든다. 지도는 출력 크기로
/// 평가하고 원본 자리는 입력 크기로 잡는다. 원본 샘플은 3차(Catmull-Rom, a = −0.5)로 읽어
/// 쌍선형보다 선명하다. 색인은 가장자리 복제로 막고 값은 0..255로 잘라 쓴다. 출력 칸 (x, y)는
/// 입력의 ((지도.x + 1) × (w−1)/2, (지도.y + 1) × (h−1)/2)를 읽는다.
fn remap(w: usize, h: usize, ow: usize, oh: usize, rgb: &[u8], grid: &Grid) -> Vec<u8> {
    remap_with(w, h, ow, oh, rgb, grid, None)
}

/// 넓힌 그물이 그림 밖(1px 넘게)을 읽는 칸에 채울 색. 스캐너가 자른 쪽 바깥은 종이다.
const PAPER: [u8; 3] = [255, 255, 255];

/// `remap`과 같되, `outside`가 있으면 그림 밖을 읽는 칸을 그 색으로 채운다(가장자리 복제의
/// 줄무늬 대신).
fn remap_with(w: usize, h: usize, ow: usize, oh: usize, rgb: &[u8], grid: &Grid, outside: Option<[u8; 3]>) -> Vec<u8> {
    let (kx, ky) = (0.5 * (w - 1) as f32, 0.5 * (h - 1) as f32);
    let (xmax, ymax) = ((w - 1) as f32, (h - 1) as f32);
    let ev = MapEval::new(grid, ow, oh);
    let mut row = vec![0f32; 2 * ow];
    let mut out = vec![0u8; ow * oh * 3];
    for y in 0..oh {
        ev.row(y, &mut row);
        for x in 0..ow {
            let (fx, fy) = ((row[2 * x] + 1.0) * kx, (row[2 * x + 1] + 1.0) * ky);
            let i = (y * ow + x) * 3;
            if let Some(fill) = outside {
                if fx < -1.0 || fy < -1.0 || fx > xmax + 1.0 || fy > ymax + 1.0 {
                    out[i..i + 3].copy_from_slice(&fill);
                    continue;
                }
            }
            // 쪽 밖이면 가장자리 값(복제 경계).
            let sx = fx.clamp(0.0, xmax);
            let sy = fy.clamp(0.0, ymax);
            out[i..i + 3].copy_from_slice(&sample_bicubic(rgb, w, h, sx, sy));
        }
    }
    out
}

/// 원본의 3차(Catmull-Rom, a = −0.5) 샘플 한 칸(RGB). 무게는 한 번만 셈한다.
/// 바깥 색인은 가장자리로 복제해 막는다.
fn sample_bicubic(rgb: &[u8], w: usize, h: usize, sx: f32, sy: f32) -> [u8; 3] {
    let (ix, wx) = cr_axis(sx, w);
    let (iy, wy) = cr_axis(sy, h);
    let mut v = [0f32; 3];
    for r in 0..4 {
        let base = iy[r] * w;
        let mut s = [0f32; 3];
        for k in 0..4 {
            let p = (base + ix[k]) * 3;
            s[0] += wx[k] * rgb[p] as f32;
            s[1] += wx[k] * rgb[p + 1] as f32;
            s[2] += wx[k] * rgb[p + 2] as f32;
        }
        for c in 0..3 {
            v[c] += wy[r] * s[c];
        }
    }
    v.map(|c| c.round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// 시험용 임시 폴더(호출마다 다른 이름. 전역 해시 캐시를 함께 쓰므로 파일을 겹치지 않는다).
    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-uvdoc-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `sha256("abc")`. 받을 내용 대역(`receive` 시험)과 크기·해시 확인 시험이 함께 쓴다.
    const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn identity_grid_passes_checks() {
        // 뒤로 매핑이 그대로면 3차 확대는 어디서나(가장자리 칸 포함) 일차 걸음을 그대로
        // 재현한다. 바깥 절점을 직선으로 늘려 덧댔기 때문이다.
        let g = Grid::identity(GRID_ROWS, GRID_COLS);
        let (ow, oh) = natural_size(&g, 488, 712);
        assert_eq!((ow, oh), (487, 711), "기본 그물의 자연 크기는 입력에서 1px씩 작다");
        for (gx, gy) in [(0.3, 0.7), (1.5, 1.5), (15.0, 22.0), (28.5, 42.5), (29.6, 43.9)] {
            let m = map_at(&g, gx, gy);
            let want_x = -1.0 + 2.0 * gx / (GRID_COLS - 1) as f32;
            let want_y = -1.0 + 2.0 * gy / (GRID_ROWS - 1) as f32;
            assert!((m[0] - want_x).abs() < 1e-4, "gx={gx} {} != {want_x}", m[0]);
            assert!((m[1] - want_y).abs() < 1e-4, "gy={gy} {} != {want_y}", m[1]);
        }
        let m0 = map_at(&g, 0.0, 0.0);
        assert!((m0[0] + 1.0).abs() < 1e-6 && (m0[1] + 1.0).abs() < 1e-6, "절점값은 정확하다");
        let (jmin, jmax) = check_grid(&g, 488, 712, ow, oh).expect("바른 그물은 받아야 한다");
        assert!(jmin >= JAC_MIN && jmax <= JAC_MAX, "jmin={jmin} jmax={jmax}");
        // 걸음비(입력 px²/출력 px²)는 쪽 어디서나 같다(가장자리 눌림 없음).
        let want = (487.0f32 / 486.0) * (711.0 / 710.0);
        assert!((jmin / want - 1.0).abs() < 0.01 && (jmax / want - 1.0).abs() < 0.01, "jmin={jmin} jmax={jmax} want≈{want}");
    }

    #[test]
    fn extend_to_frame_keeps_inside_and_reaches_border() {
        // 모형이 안쪽 80%만 쪽으로 봤다면, 넓힌 그물은 안쪽 절점을 그대로 두고 바깥 줄을 같은
        // 간격으로 덧붙여 테두리(±1)에 닿는다.
        let g = Grid::scaled(GRID_ROWS, GRID_COLS, 0.8, 0.8);
        let e = extend_to_frame(&g);
        let (nl, nt) = ((e.cols - GRID_COLS) / 2, (e.rows - GRID_ROWS) / 2);
        assert!(nl > 0 && nt > 0, "덧붙인 줄이 있어야 한다: {}x{}", e.rows, e.cols);
        for r in 0..GRID_ROWS {
            for c in 0..GRID_COLS {
                assert_eq!(e.get(r + nt, c + nl), g.get(r, c), "안쪽 절점은 그대로");
            }
        }
        let [x0, y0] = e.get(0, 0);
        let [x1, y1] = e.get(e.rows - 1, e.cols - 1);
        let step = 2.0 * 0.8 / (GRID_COLS - 1) as f32;
        assert!((x0 + 1.0).abs() <= step && (x1 - 1.0).abs() <= step, "x0={x0} x1={x1}");
        assert!((y0 + 1.0).abs() <= step && (y1 - 1.0).abs() <= step, "y0={y0} y1={y1}");
        // 이미 테두리에 닿은 그물은 그대로다.
        let id = Grid::identity(GRID_ROWS, GRID_COLS);
        let same = extend_to_frame(&id);
        assert_eq!((same.rows, same.cols), (GRID_ROWS, GRID_COLS));
    }

    #[test]
    fn folded_grid_rejected() {
        // 한 줄에서 두 칸의 x 순서를 뒤집으면 그 칸은 뒤집힌(접힌) 것이다.
        let mut g = Grid::identity(4, 4);
        let (a, b) = (g.get(1, 1), g.get(1, 2));
        g.set(1, 1, b[0], b[1]);
        g.set(1, 2, a[0], a[1]);
        assert_eq!(check_grid(&g, 64, 64, 64, 64), Err(GridFlaw::Fold));
    }

    #[test]
    fn out_of_bounds_grid_rejected() {
        let mut g = Grid::identity(4, 4);
        g.set(0, 0, 3.0, -1.0);
        assert_eq!(check_grid(&g, 64, 64, 64, 64), Err(GridFlaw::Bounds));
    }

    #[test]
    fn squashed_grid_rejected_as_aspect() {
        // 종이가 가로로 긴 띠로만 그려졌다면(세로 걸음이 절반 이하) 버린다.
        let g = Grid::scaled(4, 4, 1.0, 0.25);
        assert_eq!(check_grid(&g, 64, 64, 64, 64), Err(GridFlaw::Aspect));
    }

    #[test]
    fn natural_size_follows_page_not_photo() {
        // 3:4 사진(600×800) 안에 가로 2/3을 덮은 1:2 페이지 그물이 있으면 출력도 1:2에 가깝다.
        let g = Grid::scaled(GRID_ROWS, GRID_COLS, 2.0 / 3.0, 1.0);
        let (ow, oh) = natural_size(&g, 600, 800);
        assert!((ow as f64 / oh as f64 - 0.5).abs() <= 0.015, "out={ow}x{oh}는 1:2에서 3% 안");
        // 기본 그물은 입력보다 1px씩 작고(폴리라인 = 가장자리 길이), 긴 변을 늘리지 않는다.
        let (w2, h2) = natural_size(&Grid::identity(GRID_ROWS, GRID_COLS), 600, 800);
        assert_eq!((w2, h2), (599, 799));
        // 긴 변이 입력 긴 변을 넘는 그물은 같은 비율로 줄어든다(늘리지 않는다).
        let g3 = Grid::scaled(GRID_ROWS, GRID_COLS, 1.5, 1.5);
        let (w3, h3) = natural_size(&g3, 200, 100);
        assert_eq!(w3.max(h3), 200, "긴 변은 입력 긴 변 이하");
        // 그물 폴리라인의 비(199·1.5 : 99·1.5)는 반올림 오차 안에서 그대로다.
        let raw = 199.0 * 1.5 / (99.0 * 1.5);
        assert!((w3 as f64 / h3 as f64 / raw - 1.0).abs() < 0.03, "비율은 그물과 같다");
    }

    #[test]
    fn shrink_for_output_caps_page_long_side() {
        // 쪽 자연 긴 변 3000 → 원본을 2/3로 줄인다. 2000 이하는 손대지 않는다.
        let (w, h) = (300, 240);
        let rgb = vec![128u8; w * h * 3];
        let (sw, sh, px) = shrink_for_output(w, h, &rgb, 3000).expect("줄인다");
        assert_eq!((sw, sh), (200, 160));
        assert_eq!(px.len(), sw * sh * 3);
        assert!(px.iter().all(|&v| v == 128), "고른 색은 평균해도 그대로");
        assert!(shrink_for_output(w, h, &rgb, OUT_MAX_SIDE).is_none());
        // 줄인 원본 위의 자연 크기는 상한 안이다(기본 그물 = 사진 전체가 쪽).
        let g = Grid::identity(GRID_ROWS, GRID_COLS);
        let (big_w, big_h) = (4032, 3024);
        let (ow, _) = natural_size(&g, big_w, big_h);
        let k = OUT_MAX_SIDE as f64 / ow as f64;
        let (ow2, oh2) = natural_size(&g, (big_w as f64 * k).round() as usize, (big_h as f64 * k).round() as usize);
        assert!(ow2.max(oh2) <= OUT_MAX_SIDE, "out={ow2}x{oh2}");
    }

    #[test]
    fn identity_grid_bicubic_remap_reproduces_input() {
        // 기본 그물 + 3차 샘플은 매끈한 그림을 ±1 안에서 그대로 옮긴다. 그물은 생산 크기(45×31)로
        // 쓴다. 가장자리 첫 칸의 절점 복제 눌림은 칸 폭의 7.4% 이하(≈0.6px)라 완만한 그림에서
        // ±1을 넘지 않는다.
        let (w, h) = (160, 240);
        let g = Grid::identity(GRID_ROWS, GRID_COLS);
        let f = |sx: f64, sy: f64, c: usize| {
            let ch = [7.0f64, 11.0, 5.0][c] / 11.0;
            40.0 + 4.0 * ((sx / 13.0).sin() + (sy / 17.0).sin()) * ch
        };
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                for c in 0..3 {
                    rgb[(y * w + x) * 3 + c] = f(x as f64, y as f64, c).round() as u8;
                }
            }
        }
        let (ow, oh) = natural_size(&g, w, h);
        assert_eq!((ow, oh), (159, 239));
        let out = remap(w, h, ow, oh, &rgb, &g);
        let mut worst = 0i32;
        for y in 0..oh {
            for x in 0..ow {
                // 출력 칸은 입력의 x·159/158 자리를 읽으니 그 자리의 참값과 비교한다.
                let sx = x as f64 * (w - 1) as f64 / (ow - 1) as f64;
                let sy = y as f64 * (h - 1) as f64 / (oh - 1) as f64;
                for c in 0..3 {
                    let got = out[(y * ow + x) * 3 + c] as i32;
                    let want = f(sx, sy, c).round() as i32;
                    worst = worst.max((got - want).abs());
                }
            }
        }
        assert!(worst <= 1, "3차 보간 오차가 ±1을 넘었다: worst={worst}");
    }

    #[test]
    fn bicubic_map_has_no_kink_at_cell_boundaries() {
        // 매끈하게 휜 그물을 3차로 확대하면 칸 경계에서 기울기가 이어진다(쌍선형은 꺾인다:
        // 한쪽 차분 차이가 f″·eps에 걸리지만, 3차는 f″·eps²로 훨씬 작다).
        let (rows, cols) = (GRID_ROWS, GRID_COLS);
        let mut g = Grid::new(rows, cols);
        for r in 0..rows {
            for c in 0..cols {
                let u = c as f32 / (cols - 1) as f32;
                let v = r as f32 / (rows - 1) as f32;
                // 쪽을 가로지르는 사인 곡률 3마디. 경계 안에 든다.
                let bend = 0.05 * (3.0 * std::f32::consts::TAU * u).sin() * (0.5 + 0.5 * v);
                g.set(r, c, -1.0 + 2.0 * u + bend, -1.0 + 2.0 * v);
            }
        }
        let eps = 0.05f32;
        let gy = (rows - 1) as f32 / 2.0;
        let mut worst_x = 0.0f32;
        for k in 1..cols - 1 {
            let gx = k as f32;
            let (a, b, c2) =
                (map_at(&g, gx - eps, gy)[0], map_at(&g, gx, gy)[0], map_at(&g, gx + eps, gy)[0]);
            worst_x = worst_x.max(((b - a) - (c2 - b)).abs());
        }
        let gxm = (cols - 1) as f32 / 2.0;
        let mut worst_y = 0.0f32;
        for k in 1..rows - 1 {
            let gy2 = k as f32;
            let (a, b, c2) =
                (map_at(&g, gxm, gy2 - eps)[1], map_at(&g, gxm, gy2)[1], map_at(&g, gxm, gy2 + eps)[1]);
            worst_y = worst_y.max(((b - a) - (c2 - b)).abs());
        }
        assert!(worst_x < 2e-4, "x 기울기 꺾임={worst_x}");
        assert!(worst_y < 2e-4, "y 기울기 꺾임={worst_y}");
    }

    #[test]
    fn row_map_matches_tiny_grid() {
        // 2×2 모서리 그물을 3×3으로 펼치면(모서리 정렬) 가운데는 (0, 0), 모서리는 그대로다.
        let mut g = Grid::new(2, 2);
        g.set(0, 0, -1.0, -1.0);
        g.set(0, 1, 1.0, -1.0);
        g.set(1, 0, -1.0, 1.0);
        g.set(1, 1, 1.0, 1.0);
        let mut row = vec![0f32; 2 * 3];
        let close = |a: &[f32], b: &[f32]| {
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(b.iter()) {
                assert!((x - y).abs() < 1e-6, "{a:?} != {b:?}");
            }
        };
        row_map(&g, 0, 3, 3, &mut row);
        close(&row, &[-1.0, -1.0, 0.0, -1.0, 1.0, -1.0]);
        row_map(&g, 1, 3, 3, &mut row);
        close(&row, &[-1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        row_map(&g, 2, 3, 3, &mut row);
        close(&row, &[-1.0, 1.0, 0.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn file_status_checks_size_and_sha() {
        // 크기와 해시가 둘 다 맞아야 설치된 것으로 본다.
        let dir = tmpdir("status");
        let id = ModelId { len: 3, sha: ABC_SHA };
        for (tag, bytes) in [("good", b"abc".as_slice()), ("bad", b"abd".as_slice())] {
            let path = dir.join(format!("{tag}.onnx"));
            fs::write(&path, bytes).unwrap();
            let meta = fs::metadata(&path).unwrap();
            let st = file_status(&path, &meta, id);
            assert_eq!(st.bytes, bytes.len() as u64, "{tag}");
            assert_eq!(st.installed, tag == "good", "{tag}");
        }
        // 길이가 다르면 해시를 읽지 않고(캐시에 false) 거짓이다.
        let path = dir.join("short.onnx");
        fs::write(&path, b"ab").unwrap();
        let meta = fs::metadata(&path).unwrap();
        assert!(!file_status(&path, &meta, id).installed);
        // 모형이 없는 폴더는 바이트 0·미설치다.
        let empty = tmpdir("status-empty");
        assert_eq!(status(&empty), ModelStatus { installed: false, bytes: 0 });
    }

    #[test]
    fn verified_result_is_cached_per_file() {
        // 같은 파일의 둘째 확인은 해시를 다시 계산하지 않는다(호출마다 32MB를 읽지 않게).
        let dir = tmpdir("cache");
        let path = dir.join("m.onnx");
        fs::write(&path, b"abc").unwrap();
        let meta = fs::metadata(&path).unwrap();
        let id = ModelId { len: 3, sha: ABC_SHA };
        let before = HASHINGS.load(Ordering::Relaxed);
        assert!(verified(&path, &meta, id));
        assert!(verified(&path, &meta, id));
        assert_eq!(HASHINGS.load(Ordering::Relaxed) - before, 1, "해시는 한 번만 계산한다");
    }

    #[test]
    fn receive_writes_part_then_renames_on_match() {
        // 가짜 읽기(네트워크 없음)로 받는 길을 돈다. 맞으면 끝 이름으로 옮기고 .part를 남기지 않는다.
        let dir = tmpdir("receive-ok");
        let (part, fin) = (dir.join(PART_FILE), dir.join(MODEL_FILE));
        let id = ModelId { len: 3, sha: ABC_SHA };
        let mut progress = Vec::new();
        receive(&mut Cursor::new(b"abc"), &part, &fin, id, &mut |g, t| progress.push((g, t)))
            .expect("맞는 내용은 받아야 한다");
        assert_eq!(fs::read(&fin).unwrap(), b"abc");
        assert!(!part.exists(), ".part가 남으면 안 된다");
        assert_eq!(progress.first(), Some(&(0, 3)), "처음에 0을 알린다");
        assert_eq!(progress.last(), Some(&(3, 3)), "끝에 전체를 알린다");
    }

    #[test]
    fn receive_rejects_and_cleans_part() {
        // 해시가 어긋나거나 길면 실패하고 .part를 지운다.
        for (tag, bytes) in [("sha", b"abd".as_slice()), ("long", b"abcd".as_slice())] {
            let dir = tmpdir(&format!("receive-{tag}"));
            let (part, fin) = (dir.join(PART_FILE), dir.join(MODEL_FILE));
            let id = ModelId { len: 3, sha: ABC_SHA };
            let mut progress = Vec::new();
            assert!(receive(&mut Cursor::new(bytes), &part, &fin, id, &mut |g, t| progress.push((g, t))).is_err(), "{tag}");
            assert!(!part.exists(), "{tag}: .part가 남으면 안 된다");
            assert!(!fin.exists(), "{tag}: 끝 파일이 생기면 안 된다");
        }
    }

    /// 실제 모형 시험(기본에서 뺀다): `DW_UVDOC_ONNX`에 모형 경로를 주고
    /// `cargo test --release --lib dewarp_ml -- --ignored --nocapture`로 돈다.
    /// 합성 휨 쪽(`dewarp::synth_page`)을 펴고 ms와 곧음 전후를 찍는다.
    /// 모형 읽기·추론·그물 검사를 판정하고, 모형을 돌려쓰는 `rectify` 끝까지의 길도 판정한다.
    /// 모형을 앱 폴더 모양(`models/uvdoc_grid.onnx`)으로 복사해 둔다.
    #[test]
    #[ignore]
    fn real_model_flattens_synth_page() {
        let src = std::env::var("DW_UVDOC_ONNX").expect("DW_UVDOC_ONNX에 uvdoc_grid.onnx 경로");
        let dir = tmpdir("real-model");
        fs::create_dir_all(dir.join(MODELS_DIR)).unwrap();
        fs::copy(&src, dir.join(MODELS_DIR).join(MODEL_FILE)).expect("모형 복사");
        let models = dir.join(MODELS_DIR);
        let (w, h) = (560, 800);
        let gray = dewarp::synth_page(w, h, 12, 14.0);
        let rgb: Vec<u8> = gray.iter().flat_map(|g| [*g, *g, *g]).collect();
        let (rms_in, _) = dewarp::straightness(w, h, &gray).expect("입력에서 줄이 보여야 한다");
        // 모형 읽기·준비(첫 호출만 듦. 세션 동안 돌려쓴다).
        let t = Instant::now();
        let p = plan(&models).expect("모형을 읽고 준비해야 한다");
        let ms_plan = t.elapsed().as_secs_f64() * 1000.0;
        // 추론: 그물이 나와야 한다.
        let t = Instant::now();
        let grid = infer(&p, w, h, &rgb).expect("그물이 나와야 한다");
        let ms_infer = t.elapsed().as_secs_f64() * 1000.0;
        // 그물 검사: 접힘·경계·종횡·야코비를 통과해야 한다(출력은 자연 크기).
        let (ow, oh) = natural_size(&grid, w, h);
        let (jmin, jmax) = check_grid(&grid, w, h, ow, oh).expect("그물이 검사를 통과해야 한다");
        println!("uvdoc out={ow}x{oh}");
        // 다시 읽기: 곧음을 재고 전후를 찍는다.
        let flat = remap(w, h, ow, oh, &rgb, &grid);
        let to_gray =
            |px: &[u8]| px.chunks_exact(3).map(|p| ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8).collect::<Vec<_>>();
        let (rms_out, _) = dewarp::straightness(ow, oh, &to_gray(&flat)).expect("출력에서 줄이 보여야 한다");
        println!(
            "uvdoc w={w} h={h} out={ow}x{oh} rms_in={rms_in:.2}px rms_out={rms_out:.2}px plan_ms={ms_plan:.0} infer_ms={ms_infer:.0} jmin={jmin:.3} jmax={jmax:.3}"
        );
        // 끝까지의 길(모형 돌려쓰기). 시간 제한이 없으니 늘 결과가 나와야 한다.
        let t0 = Instant::now();
        let (ow2, oh2, second) = super::rectify(&models, w, h, &rgb, false).expect("rectify가 편 그림을 줘야 한다");
        assert_eq!((ow2, oh2), (ow, oh));
        assert_eq!(second.len(), flat.len());
        println!("uvdoc rectify cached_ms={:.0} ok", t0.elapsed().as_secs_f64() * 1000.0);
    }

    /// 실제 사진 탐침(기본에서 뺀다): `DW_PROBE_DIR`의 JPEG마다 기본·정밀 사슬을 돌려
    /// 고른 길·곧음 전후·ms를 찍고 결과를 `<이름>.basic.jpg`/`.precise.jpg`로 옆에 쓴다.
    /// 정밀은 `DW_UVDOC_ONNX`가 있을 때만. 실제 문서는 저장소 밖에 둔다.
    /// `cargo test --release --lib probe_dir -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn probe_dir() {
        let dir = std::path::PathBuf::from(std::env::var("DW_PROBE_DIR").expect("DW_PROBE_DIR"));
        let models = std::env::var("DW_UVDOC_ONNX").ok().map(|src| {
            let d = tmpdir("probe-model");
            fs::create_dir_all(d.join(MODELS_DIR)).unwrap();
            fs::copy(&src, d.join(MODELS_DIR).join(MODEL_FILE)).expect("모형 복사");
            d.join(MODELS_DIR)
        });
        let mut files: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".jpg") || name.contains(".basic.") || name.contains(".precise.") || name.contains(".uv")
            {
                continue;
            }
            let bytes = fs::read(&f).unwrap();
            let t = Instant::now();
            let r = dewarp::dewarp_chain(&bytes, false, None);
            let s = &r.stats;
            println!(
                "{name} basic path={:?} rows={} used={} rms_in={:.2} rms_out={:.2} ms={:.0}",
                r.path,
                s.rows,
                s.rows_used,
                s.rms_in,
                s.rms_out,
                t.elapsed().as_secs_f64() * 1000.0
            );
            if let Some(j) = &r.jpeg {
                fs::write(f.with_extension("basic.jpg"), j).unwrap();
            }
            if let Some(m) = &models {
                let uv = |w: usize, h: usize, rgb: &[u8]| super::rectify(m, w, h, rgb, false);
                let t = Instant::now();
                let r = dewarp::dewarp_chain(&bytes, true, Some(&uv));
                let s = &r.stats;
                // 출력(자연) 크기는 결과 JPEG에서 읽는다.
                let dims = r
                    .jpeg
                    .as_ref()
                    .and_then(|j| dewarp::decode_jpeg(j))
                    .map(|(a, b, _)| (a, b))
                    .unwrap_or((0, 0));
                println!(
                    "{name} precise path={:?} out={}x{} rows={} rms_in={:.2} rms_out={:.2} ms={:.0}",
                    r.path, dims.0, dims.1, s.rows, s.rms_in, s.rms_out, t.elapsed().as_secs_f64() * 1000.0
                );
                if let Some(j) = &r.jpeg {
                    fs::write(f.with_extension("precise.jpg"), j).unwrap();
                }
                // 모형만 쓴 결과(판정 전)와 그 곧음.
                let (w, h, rgb) = dewarp::decode_jpeg(&bytes).unwrap();
                if let Some((ow, oh, uvr)) = super::rectify(m, w, h, &rgb, false) {
                    let g: Vec<u8> = uvr
                        .chunks_exact(3)
                        .map(|p| ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8)
                        .collect();
                    let st = dewarp::straightness(ow, oh, &g);
                    println!("{name} uv_only out={ow}x{oh} rms={:?}", st.map(|x| (x.0 * 100.0).round() / 100.0));
                    fs::write(f.with_extension("uv.jpg"), dewarp::encode_jpeg(ow, oh, &uvr).unwrap()).unwrap();
                } else if let Some(p) = plan(m) {
                    // 그물을 버린 까닭과, 버리지 않았다면 나왔을 그림.
                    if let Some(g) = infer(&p, w, h, &rgb) {
                        let (ow, oh) = natural_size(&g, w, h);
                        println!(
                            "{name} uv_flaw={:?} jac={:?}",
                            check_grid(&g, w, h, ow, oh),
                            jacobian_range(&g, w, h, ow, oh)
                        );
                        fs::write(
                            f.with_extension("uvx.jpg"),
                            dewarp::encode_jpeg(ow, oh, &remap(w, h, ow, oh, &rgb, &g)).unwrap(),
                        )
                        .unwrap();
                    }
                }
            }
        }
    }

    // ── 스캐너 재현 탐침 도우미 ────────────────────────────────────────

    /// 스캐너 재현 탐침의 변형 이름 순서. rms·통과 배열의 색인과 나란하다.
    const CROP_VARIANTS: [&str; 9] = ["A", "Pr5", "Pr10", "Pr15", "Pg5", "Pg10", "Pg15", "R", "E"];

    /// 그물 네 모서리 절점을 원본 px로 옮긴다(왼위·오위·오아래·왼아래).
    fn quad_px(g: &Grid, w: usize, h: usize) -> [[f32; 2]; 4] {
        let (kx, ky) = (0.5 * (w - 1) as f32, 0.5 * (h - 1) as f32);
        let px = |p: [f32; 2]| [(p[0] + 1.0) * kx, (p[1] + 1.0) * ky];
        let (r, c) = (g.rows - 1, g.cols - 1);
        [px(g.get(0, 0)), px(g.get(0, c)), px(g.get(r, c)), px(g.get(r, 0))]
    }

    /// 네 점 대응(직사각형 → 사각형)으로 호모그래피 8계수를 가우스 소거로 푼다.
    /// 뒤로 매핑에 쓰게 출력 좌표 (x, y)가 어느 입력 좌표 (u, v)로 가는지 담는다.
    fn homography(dst: [[f64; 2]; 4], src: [[f64; 2]; 4]) -> [f64; 8] {
        let mut a = [[0.0f64; 8]; 8];
        let mut b = [0.0f64; 8];
        for i in 0..4 {
            let [x, y] = dst[i];
            let [u, v] = src[i];
            a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y];
            a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y];
            b[2 * i] = u;
            b[2 * i + 1] = v;
        }
        for col in 0..8 {
            // 부분 피벗.
            let piv =
                (col..8).max_by(|&r, &s| a[r][col].abs().total_cmp(&a[s][col].abs())).unwrap();
            a.swap(col, piv);
            b.swap(col, piv);
            for r in col + 1..8 {
                let f = a[r][col] / a[col][col];
                for c in col..8 {
                    a[r][c] -= f * a[col][c];
                }
                b[r] -= f * b[col];
            }
        }
        let mut hh = [0.0f64; 8];
        for r in (0..8).rev() {
            // 뒤대입: 이미 푼 뒤쪽 색인만 뺀다(앞쪽은 소거로 0이다).
            let s = b[r] - (r + 1..8).map(|c| a[r][c] * hh[c]).sum::<f64>();
            hh[r] = s / a[r][r];
        }
        hh
    }

    /// 입력의 쌍선형 샘플 한 칸(RGB). 바깥은 가장자리로 복제해 막는다.
    fn sample_bilinear(rgb: &[u8], w: usize, h: usize, sx: f32, sy: f32) -> [u8; 3] {
        let x = sx.clamp(0.0, (w - 1) as f32);
        let y = sy.clamp(0.0, (h - 1) as f32);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |xx: usize, yy: usize, c: usize| rgb[(yy * w + xx) * 3 + c] as f32;
        let mut v = [0f32; 3];
        for c in 0..3 {
            let top = p(x0, y0, c) * (1.0 - fx) + p(x1, y0, c) * fx;
            let bot = p(x0, y1, c) * (1.0 - fx) + p(x1, y1, c) * fx;
            v[c] = top * (1.0 - fy) + bot * fy;
        }
        v.map(|t| t.round().clamp(0.0, 255.0) as u8)
    }

    /// `quad`(왼위·오위·오아래·왼아래, 입력 px)가 덮은 영역을 직사각형 cw×ch로 옮겨 담는다.
    /// 뒤로 매핑: 출력 칸마다 호모그래피로 입력 자리를 얻어 쌍선형으로 읽는다.
    fn warp_quad(w: usize, h: usize, rgb: &[u8], quad: [[f32; 2]; 4], cw: usize, ch: usize) -> Vec<u8> {
        let dst = [[0.0, 0.0], [cw as f64 - 1.0, 0.0], [cw as f64 - 1.0, ch as f64 - 1.0], [0.0, ch as f64 - 1.0]];
        let src = quad.map(|p| [p[0] as f64, p[1] as f64]);
        let hh = homography(dst, src);
        let (xmax, ymax) = ((w - 1) as f32, (h - 1) as f32);
        let mut out = vec![0u8; cw * ch * 3];
        for y in 0..ch {
            for x in 0..cw {
                let (xx, yy) = (x as f64, y as f64);
                let d = hh[6] * xx + hh[7] * yy + 1.0;
                let sx = (((hh[0] * xx + hh[1] * yy + hh[2]) / d) as f32).clamp(0.0, xmax);
                let sy = (((hh[3] * xx + hh[4] * yy + hh[5]) / d) as f32).clamp(0.0, ymax);
                let [r, g, b] = sample_bilinear(rgb, w, h, sx, sy);
                let i = (y * cw + x) * 3;
                out[i] = r;
                out[i + 1] = g;
                out[i + 2] = b;
            }
        }
        out
    }

    /// 각 변을 `m`% 여백으로 늘린다. `fill`이 없으면 가장자리 픽셀 복제, 있으면 그 색으로 채운다.
    fn pad(w: usize, h: usize, rgb: &[u8], m: usize, fill: Option<[u8; 3]>) -> (usize, usize, Vec<u8>) {
        let (dx, dy) = (
            (w as f64 * m as f64 / 100.0).round() as usize,
            (h as f64 * m as f64 / 100.0).round() as usize,
        );
        let (pw, ph) = (w + 2 * dx, h + 2 * dy);
        let mut out = vec![0u8; pw * ph * 3];
        if let Some(c) = fill {
            for i in 0..pw * ph {
                out[i * 3..i * 3 + 3].copy_from_slice(&c);
            }
        }
        for y in 0..ph {
            for x in 0..pw {
                if fill.is_some() && (x < dx || x >= dx + w || y < dy || y >= dy + h) {
                    continue; // 여백은 이미 채웠다
                }
                let sx = x.saturating_sub(dx).min(w - 1);
                let sy = y.saturating_sub(dy).min(h - 1);
                let si = (sy * w + sx) * 3;
                let di = (y * pw + x) * 3;
                out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
            }
        }
        (pw, ph, out)
    }

    /// RGB → 회색(평균). 곧음 재기에 쓴다.
    fn gray3(px: &[u8]) -> Vec<u8> {
        px.chunks_exact(3).map(|p| ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8).collect()
    }

    /// 한 변형을 실제 경로(`rectify`)로 돌린다. 실패하면 까닭(추론 실패·그물 검사 탈락)을 돌려준다.
    fn variant_run(models: &Path, w: usize, h: usize, rgb: &[u8], framed: bool) -> Result<(usize, usize, Vec<u8>), String> {
        match super::rectify(models, w, h, rgb, framed) {
            Some(r) => Ok(r),
            None => match plan(models).and_then(|p| infer(&p, w, h, rgb)) {
                None => Err("infer".into()),
                Some(g) => {
                    let (ow, oh) = natural_size(&g, w, h);
                    Err(format!("grid/{:?}", check_grid(&g, w, h, ow, oh)))
                }
            },
        }
    }

    /// 실수 옵션을 표용 문자열로.
    fn fmt_opt(v: Option<f64>) -> String {
        match v {
            Some(x) => format!("{x:.2}"),
            None => "None".into(),
        }
    }

    /// 값들의 중앙값과 75분위수(가장 가까운 순위). 값이 없으면 `None`.
    fn med_p75(mut v: Vec<f64>) -> Option<(f64, f64)> {
        if v.is_empty() {
            return None;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let n = v.len();
        let med = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 };
        let p75 = v[(((n - 1) as f64 * 0.75).round()) as usize];
        Some((med, p75))
    }

    /// 스캐너 재현 탐침(기본에서 뺀다): VisionKit·ML Kit처럼 쪽만 자른 그림을 넣으면 UVDoc이
    /// 얼마나 못 펴는지, 여백 채움이 되살려 주는지 본다. 원본 사진마다 모형 그물 네 모서리로
    /// 쪽 사각형을 잡아 자연 크기 직사각형으로 자른 것이 스캐너 재현(A)이고, 가장자리 복제
    /// 여백(Pr)·어두운 여백 60,60,60(Pg)을 5·10·15%씩 덧대 본다. 원본 사진(R)은 기준 상한.
    /// 전부 실제 경로(`rectify`)로 펴고 결과 회색의 곧음 rms를 재서 생산에서 기대하는 값이
    /// 나오게 한다. 입력은 `DW_PROBE_DIR`에서만 읽고, 잘라 넣은 그림과 변형 결과는 모두
    /// `DW_PROBE_OUT`에 쓴다(입력 폴더는 건드리지 않는다).
    /// `DW_PROBE_DIR=… DW_PROBE_OUT=… DW_UVDOC_ONNX=… cargo test --release --lib probe_cropped -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn probe_cropped() {
        let dir = std::path::PathBuf::from(std::env::var("DW_PROBE_DIR").expect("DW_PROBE_DIR"));
        let out_dir = std::path::PathBuf::from(std::env::var("DW_PROBE_OUT").expect("DW_PROBE_OUT"));
        fs::create_dir_all(&out_dir).unwrap();
        let src = std::env::var("DW_UVDOC_ONNX").expect("DW_UVDOC_ONNX");
        let models = {
            let d = tmpdir("probe-crop-model");
            fs::create_dir_all(d.join(MODELS_DIR)).unwrap();
            fs::copy(&src, d.join(MODELS_DIR).join(MODEL_FILE)).expect("모형 복사");
            d.join(MODELS_DIR)
        };
        let mut files: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        // 페이지마다 변형별 (통과, 곧음 rms). 배열 색인은 CROP_VARIANTS 순서와 나란하다.
        let mut table: Vec<(String, [bool; 9], [Option<f64>; 9])> = Vec::new();
        for f in files {
            let stem = f.file_stem().unwrap().to_string_lossy().to_string();
            if !f.extension().is_some_and(|e| e == "jpg") {
                continue;
            }
            let (w, h, rgb) = match dewarp::decode_jpeg(&fs::read(&f).unwrap()) {
                Some(d) => d,
                None => {
                    println!("{stem} decode 실패, 건너뜀");
                    continue;
                }
            };
            let p = plan(&models).expect("모형 준비");
            let Some(grid) = infer(&p, w, h, &rgb) else {
                println!("{stem} infer=None, 건너뜀");
                continue;
            };
            // 스캐너 재현: 그물 네 모서리를 쪽 사각형으로 잡아 자연 크기 직사각형으로 자른다.
            // (가장자리·배경은 사라지고 쪽 안의 굽음은 남는다.)
            let (cw, ch) = natural_size(&grid, w, h);
            let quad = quad_px(&grid, w, h);
            println!("{stem} quad={quad:?}");
            let crop = warp_quad(w, h, &rgb, quad, cw, ch);
            let crop_rms = dewarp::straightness(cw, ch, &gray3(&crop)).map(|x| x.0);
            println!("{stem} crop={cw}x{ch} rms_in={}", fmt_opt(crop_rms));
            fs::write(
                out_dir.join(format!("{stem}.crop.jpg")),
                dewarp::encode_jpeg(cw, ch, &crop).unwrap(),
            )
            .unwrap();
            // 변형 입력: A는 잘라 넣은 그림, Pr은 가장자리 복제 여백, Pg는 어두운 여백, R은 원본.
            let mut inputs: Vec<(usize, usize, Vec<u8>)> = vec![(cw, ch, crop.clone())];
            for &m in &[5usize, 10, 15] {
                inputs.push(pad(cw, ch, &crop, m, None));
            }
            for &m in &[5usize, 10, 15] {
                inputs.push(pad(cw, ch, &crop, m, Some([60, 60, 60])));
            }
            inputs.push((w, h, rgb));
            // E: 잘라 넣은 그림을 스캐너 입력으로 알려(framed) 그물을 테두리까지 넓혀 편다.
            inputs.push((cw, ch, crop.clone()));
            // 잘림 정도: 잘라 넣은 그림에서 그물이 덮는 몫(1이면 쪽 전체를 쓴다). 2026-11-28 측정:
            // 중앙 0.84·최소 0.66 — 스캐너가 자른 쪽에서 UVDoc은 가장자리를 잘라 먹는다.
            if let Some(cg) = infer(&p, cw, ch, &crop) {
                let span_x: f32 = (0..cg.rows).map(|r| cg.get(r, cg.cols - 1)[0] - cg.get(r, 0)[0]).sum::<f32>() / (2.0 * cg.rows as f32);
                let span_y: f32 = (0..cg.cols).map(|c| cg.get(cg.rows - 1, c)[1] - cg.get(0, c)[1]).sum::<f32>() / (2.0 * cg.cols as f32);
                println!("{stem} crop_cover x={span_x:.3} y={span_y:.3} area={:.3}", span_x * span_y);
            }
            drop(crop);
            let mut pass = [false; 9];
            let mut rms: [Option<f64>; 9] = [None; 9];
            for (vi, name) in CROP_VARIANTS.iter().enumerate() {
                let (vw, vh, vrgb) = &inputs[vi];
                let t = Instant::now();
                let res = variant_run(&models, *vw, *vh, vrgb, *name == "E");
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                match res {
                    Ok((ow, oh, flat)) => {
                        pass[vi] = true;
                        rms[vi] = dewarp::straightness(ow, oh, &gray3(&flat)).map(|x| x.0);
                        println!("{stem} {name} pass=1 out={ow}x{oh} rms={} ms={ms:.0}", fmt_opt(rms[vi]));
                        fs::write(
                            out_dir.join(format!("{stem}.{name}.jpg")),
                            dewarp::encode_jpeg(ow, oh, &flat).unwrap(),
                        )
                        .unwrap();
                    }
                    Err(e) => println!("{stem} {name} pass=0 rms=None ms={ms:.0} why={e}"),
                }
            }
            table.push((stem, pass, rms));
        }
        // 요약: 변형마다 통과 수, 모든 변형에서 잴 수 있던 쪽만의 중앙값·75분위수, A보다 20%
        // 이상 곧게 편 쪽 수(변형과 A가 모두 잴 수 있던 쪽 기준).
        let total = table.len();
        let common = table.iter().filter(|r| r.2.iter().all(|x| x.is_some())).count();
        println!("SUMMARY pages={total} all_measurable={common}");
        for (vi, name) in CROP_VARIANTS.iter().enumerate() {
            let pass = table.iter().filter(|r| r.1[vi]).count();
            let (med, p75) = med_p75(table.iter().filter(|r| r.2.iter().all(|x| x.is_some())).filter_map(|r| r.2[vi]).collect())
                .map(|(m, p)| (format!("{m:.2}"), format!("{p:.2}")))
                .unwrap_or(("-".into(), "-".into()));
            let base = table.iter().filter(|r| r.2[vi].is_some() && r.2[0].is_some()).count();
            let beats = table
                .iter()
                .filter(|r| matches!((r.2[vi], r.2[0]), (Some(v), Some(a)) if v <= 0.8 * a))
                .count();
            println!("{name} pass={pass}/{total} median={med} p75={p75} beats_A20={beats}/{base}");
        }
    }
}
