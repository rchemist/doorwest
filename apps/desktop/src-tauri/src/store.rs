//! 데스크톱 문서 저장소(W0).
//!
//! - 데이터 뿌리는 `<app_data_dir>/desktop/`이다(모바일 앱의 `files/`와 갈라 둔다).
//! - 최근 문서 목록은 `recent.json`(최대 50, 정규화 경로로 겹치지 않게, 새 것부터).
//! - 문서를 처음 열면 그 순간의 내용을 `versions/<id>/<millis>-open.<ext>`로 남기고(가장 새
//!   버전과 같으면 건너뜀), 저장할 때마다 `<millis>-<source>.<ext>`를 더한다. 보관 규칙·경로 색인·
//!   이름·되돌리기는 `history.rs`.
//! - 저장은 원본 경로에 원자적으로 쓴다(같은 폴더 임시 파일 → fsync → 갈아끼우기).
//!   어느 단계가 실패해도 원본이 그대로 남는다.
//! - 연 때와 저장한 뒤의 파일 모습을 기억한다. 그 사이 밖에서 내용이 바뀌었거나(`changed`), 파일이
//!   없어졌거나(`gone`), 폴더·저장 장치를 찾을 수 없으면(`unavailable`) 쓰지 않는다.
//! - 받은 원본: 우리가 쓰지 않은 내용의 파일을 갈아끼우기 전에 `originals/<경로 해시>/`에 따로
//!   보관한다. 버전 상한·최근 목록과 상관없고, 사람이 지우기 전에는 버리지 않는다. 보관하지 못하면
//!   덮어쓰지 않는다(`original_not_kept`). 밖에서 새 파일로 바뀐 뒤의 저장은 그것도 원본으로 더한다.
//!   다른 이름으로 저장한 새 파일은 우리가 만든 것이라 원본이 없고, 원본은 받은 파일 경로에 남는다.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

mod history;
mod locked;
pub use history::Entry;

/// 한 문서의 최대 크기(1 GiB). 넘으면 `too_large`.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// recent.json이 기억하는 최근 문서 수.
pub const MAX_RECENT: usize = 50;

/// 링크를 푼 절대 경로. Windows가 붙이는 `\\?\` 머리는 뗀다 — 화면과 다른 프로그램은 `C:\…`를 쓴다.
pub fn real_path(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(plain) = real.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        if plain.as_bytes().get(1) == Some(&b':') {
            return Ok(plain.into());
        }
        if let Some(share) = plain.strip_prefix(r"UNC\") {
            return Ok(format!(r"\\{share}").into());
        }
    }
    Ok(real)
}

/// 명령이 돌려주는 안정 코드("not_found" 같은 문자열 하나). 화면이 이걸 문구로 바꾼다.
#[derive(Debug)]
pub struct StoreError(pub &'static str);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for StoreError {}
impl Serialize for StoreError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}
pub type StoreResult<T> = Result<T, StoreError>;
const fn err(code: &'static str) -> StoreError {
    StoreError(code)
}

/// 열린 문서(최근 목록 항목과 같은 모양. camelCase로 직렬화해 화면 계약과 맞춘다).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DocRecord {
    pub id: String,
    /// 원본 파일의 절대(정규화) 경로.
    pub path: String,
    pub name: String,
    pub kind: String,
    pub opened_at: u64,
    pub saved_at: Option<u64>,
}

/// versions_list의 한 항목.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    /// 버전 파일 이름(`<millis>-<source>.<ext>`, 충돌 때 `<millis>-<seq>-<source>.<ext>`).
    pub id: String,
    pub saved_at: u64,
    pub source: String,
    pub size: u64,
}

/// 디스크에 남는 해시(FNV-1a). 앱을 다시 켜도, 도구 판이 바뀌어도 같아야 한다.
fn stable_hash(bytes: &[u8]) -> String {
    format!("{:016x}", content_hash(bytes))
}

fn parse_original_name(name: &str) -> Option<u64> {
    let (millis, rest) = name.split_once('-')?;
    let (hash, ext) = rest.split_once('.')?;
    let plain = valid_id(hash) && !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric());
    plain.then(|| millis.parse().ok()).flatten()
}

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

static ID_SEQ: AtomicU64 = AtomicU64::new(0);

/// 문서·버전의 짧은 식별자(16진수만 — 경로 조각으로 쓰므로).
fn new_id() -> String {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{:012x}{:04x}", now_nanos() as u64, seq & 0xffff)
}

/// 경로 조각으로 쓰는 아이디 검사(16진수만).
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_hexdigit())
}

/// 옛 Office 형식(DOC·XLS·PPT)의 이름에 새 형식(zip)을 담으려 한다.
fn new_in_old(ext: &str, bytes: &[u8]) -> bool {
    matches!(ext, "doc" | "xls" | "ppt") && bytes.starts_with(b"PK")
}

/// 파일 이름에서 문서 형식을 정한다. 모르는 확장자는 `other`.
pub fn detect_kind(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "hwp" => "hwp",
        "hwpx" => "hwpx",
        "pdf" => "pdf",
        "docx" => "docx",
        "xlsx" => "xlsx",
        "pptx" => "pptx",
        "odt" => "odt",
        "ods" => "ods",
        "odp" => "odp",
        "doc" => "doc",
        "xls" => "xls",
        "ppt" => "ppt",
        _ => "other",
    }
}

/// 버전 파일 이름 해석: `<millis>-<source>.<ext>` 또는 `<millis>-<seq>-<source>.<ext>`.
fn parse_version_name(name: &str) -> Option<(u64, u32, String, String)> {
    let mut parts = name.split('-');
    let millis = parts.next()?.parse::<u64>().ok()?;
    let second = parts.next()?;
    let (seq, source_ext) = if !second.is_empty() && second.chars().all(|c| c.is_ascii_digit()) {
        (second.parse::<u32>().ok()?, parts.next()?)
    } else {
        (0u32, second)
    };
    if parts.next().is_some() {
        return None;
    }
    let (source, ext) = source_ext.rsplit_once('.')?;
    if !matches!(source, "save" | "ai" | "restore" | "open" | "before_restore" | "kept" | "named") {
        return None;
    }
    if !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((millis, seq, source.to_string(), ext.to_string()))
}

/// 쓰기 실패의 단계와 OS 오류 번호만 남긴다(파일 이름·내용은 적지 않는다).
pub(crate) fn write_failed(step: &'static str) -> impl Fn(std::io::Error) -> StoreError {
    move |e| {
        crate::log_dw(&format!("store write failed step={step} os={:?}", e.raw_os_error()));
        // 거부(Windows os error 5)는 보안 프로그램이 막는 일이 있어 화면이 따로 알린다.
        err(match e.kind() {
            std::io::ErrorKind::PermissionDenied => "write_denied",
            std::io::ErrorKind::StorageFull => "disk_full",
            _ => "io",
        })
    }
}

#[cfg(not(windows))]
fn rename_over(tmp: &Path, target: &Path) -> StoreResult<()> {
    fs::rename(tmp, target).map_err(write_failed("rename"))
}

/// Windows는 다른 프로그램이 지우기 공유 없이 연 파일을 갈아끼우지 못한다. 백신·OneDrive·색인기는
/// 잠깐만 잡으므로 1초쯤 다시 해 보고, 그래도 안 되면 누가 잡고 있으면 `in_use`,
/// 잡은 곳이 없는데 거부되면 `write_denied`.
#[cfg(windows)]
fn rename_over(tmp: &Path, target: &Path) -> StoreResult<()> {
    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    const HELD: [i32; 3] = [5, 32, 33];
    for attempt in 0.. {
        match fs::rename(tmp, target) {
            Ok(()) => return Ok(()),
            Err(e) if e.raw_os_error().is_some_and(|c| HELD.contains(&c)) && target.is_file() => {
                if attempt == 10 {
                    crate::log_dw(&format!("store write failed step=rename os={:?}", e.raw_os_error()));
                    return Err(err(if held_by_another(target) { "in_use" } else { "write_denied" }));
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(write_failed("rename")(e)),
        }
    }
    unreachable!("the retry loop returns")
}

/// 거부 코드(5)는 열린 파일과 막힌 파일이 같아, 지우기 접근으로 열어 공유 위반인지 본다.
#[cfg(windows)]
fn held_by_another(target: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const SHARE_ALL: u32 = 7;
    OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(SHARE_ALL)
        .open(target)
        .is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
}

/// 임시 파일을 원본 자리로 갈아끼운다(같은 폴더 안이라 rename은 원자적이다).
pub(crate) fn promote(tmp: &Path, target: &Path) -> StoreResult<()> {
    rename_over(tmp, target)?;
    if let Some(dir) = target.parent() {
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

/// 우리가 마지막으로 읽었거나 쓴 파일의 모습.
#[derive(Clone, Copy)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    hash: u64,
}

/// 파일 내용의 FNV-1a. 임시 보관본의 바탕 확인(drafts.rs)에도 적어 두므로 판이 바뀌어도 같아야 한다.
pub(crate) fn content_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// 있어야 할 파일을 못 읽은 까닭. 폴더까지 없거나 읽기 자체가 실패하면 저장 장치·연결 쪽이다.
pub(crate) fn unreadable(path: &Path, e: std::io::Error) -> StoreError {
    if e.kind() == ErrorKind::NotFound && path.parent().is_some_and(Path::is_dir) {
        err("gone")
    } else {
        err("unavailable")
    }
}

/// 저장소. 한 실행(앱 프로세스)에 하나, 명령은 Arc<Store>로 공유한다.
pub struct Store {
    root: PathBuf,
    /// 이번 실행에 열린 문서(id → 기록).
    docs: Mutex<HashMap<String, DocRecord>>,
    /// 이번 실행에 열린 정규화 경로 → id(열기 버전을 실행마다 한 번만 남기는 판정).
    opened: Mutex<HashMap<String, String>>,
    /// id → 마지막으로 본 파일 모습.
    seen: Mutex<HashMap<String, Stamp>>,
    /// 원본을 새로 보관하고 아직 화면에 알리지 않은 문서 id.
    untold: Mutex<HashSet<String>>,
    index_lock: Mutex<()>,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store {
            root,
            docs: Mutex::new(HashMap::new()),
            opened: Mutex::new(HashMap::new()),
            seen: Mutex::new(HashMap::new()),
            untold: Mutex::new(HashSet::new()),
            index_lock: Mutex::new(()),
        }
    }

    /// 앱 데이터 뿌리(`.../desktop`). 홈 화면의 첫 쪽 그림·보던 쪽 기록이 이 아래에 선다.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn versions_dir(&self, id: &str) -> PathBuf {
        self.root.join("versions").join(id)
    }

    fn recent_file(&self) -> PathBuf {
        self.root.join("recent.json")
    }

    fn doc_record(&self, id: &str) -> StoreResult<DocRecord> {
        self.docs
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or_else(|| err("not_found"))
    }

    // ── 열기 ────────────────────────────────────────────────
    /// 원본 경로로 문서를 연다. 이번 실행에 이미 열린 경로면 같은 기록을 돌려준다.
    /// 이번 실행에 처음 열리는 경로는 `open` 버전(원본 스냅샷)을 남긴다.
    pub fn open_path(&self, path: &str) -> StoreResult<DocRecord> {
        let p = Path::new(path);
        if !p.is_absolute() {
            return Err(err("not_absolute"));
        }
        let canonical = real_path(p).map_err(|_| err("not_found"))?;
        if !canonical.is_file() {
            return Err(err("not_found"));
        }
        let meta = fs::metadata(&canonical).map_err(|_| err("io"))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(err("too_large"));
        }
        let canonical_str = canonical.to_string_lossy().into_owned();

        if let Some(id) = self.opened.lock().unwrap().get(&canonical_str).cloned() {
            if let Some(rec) = self.docs.lock().unwrap().get(&id) {
                return Ok(rec.clone());
            }
        }

        // 앱을 다시 켠 뒤에도 같은 경로는 같은 버전 폴더를 쓴다.
        let id = self.id_for(&canonical_str);
        let name = canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| err("not_found"))?;
        let kind = detect_kind(&name);
        let record = DocRecord {
            id: id.clone(),
            path: canonical_str.clone(),
            name,
            kind: kind.to_string(),
            opened_at: now_millis(),
            saved_at: None,
        };

        // 원본 스냅샷을 열기 버전으로 남긴다. 실패해도 열기 자체는 계속한다(원본은 그대로).
        if let Ok(bytes) = fs::read(&canonical) {
            self.remember(&id, meta.modified().ok(), &bytes);
            if self.write_version(&record, &bytes, "open").is_err() {
                // 버전 남기기 실패는 열기를 막지 않는다.
            }
        }

        self.docs.lock().unwrap().insert(id.clone(), record.clone());
        self.opened.lock().unwrap().insert(canonical_str, id);
        self.push_recent(record.clone());
        Ok(record)
    }

    // ── 읽기 ────────────────────────────────────────────────
    /// 열린 문서의 현재 바이트(원본 경로에서 읽는다).
    pub fn read(&self, id: &str) -> StoreResult<Vec<u8>> {
        let path = PathBuf::from(&self.doc_record(id)?.path);
        // 시각을 먼저 읽는다: 읽는 사이에 바뀌면 다음 확인이 내용을 다시 본다.
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let bytes = fs::read(&path).map_err(|_| err("io"))?;
        self.remember(id, modified, &bytes);
        Ok(bytes)
    }

    // ── 밖에서 바뀜 ─────────────────────────────────────────
    fn remember(&self, id: &str, modified: Option<SystemTime>, bytes: &[u8]) {
        let stamp = Stamp { size: bytes.len() as u64, modified, hash: content_hash(bytes) };
        self.seen.lock().unwrap().insert(id.to_string(), stamp);
    }

    /// 파일이 우리가 아는 내용 그대로인지. 시각만 바뀐 것은 바뀜이 아니다.
    /// `quick`은 크기·시각이 같으면 내용을 읽지 않는다(창을 다시 볼 때). 저장할 때는 늘 내용을 본다
    /// (공유 폴더는 시각이 거칠다).
    fn verify(&self, id: &str, path: &Path, quick: bool) -> StoreResult<()> {
        let Some(seen) = self.seen.lock().unwrap().get(id).copied() else { return Ok(()) };
        let meta = fs::metadata(path).map_err(|e| unreadable(path, e))?;
        if !meta.is_file() || meta.len() != seen.size {
            return Err(err("changed"));
        }
        let modified = meta.modified().ok();
        if quick && modified == seen.modified {
            return Ok(());
        }
        if content_hash(&fs::read(path).map_err(|e| unreadable(path, e))?) != seen.hash {
            return Err(err("changed"));
        }
        self.seen.lock().unwrap().insert(id.to_string(), Stamp { modified, ..seen });
        Ok(())
    }

    /// 연 문서의 경로와, 지금 고친 것의 바탕인 파일 모습(크기·내용 해시). 임시 보관본이 적는다.
    pub(crate) fn draft_basis(&self, id: &str) -> Option<(String, Option<(u64, u64)>)> {
        let path = self.doc_record(id).ok()?.path;
        let base = self.seen.lock().unwrap().get(id).map(|s| (s.size, s.hash));
        Some((path, base))
    }

    /// 창을 다시 볼 때의 확인. 저장할 때와 같은 코드(`changed`·`gone`·`unavailable`)를 낸다.
    pub fn check(&self, id: &str) -> StoreResult<()> {
        self.verify(id, Path::new(&self.doc_record(id)?.path), true)
    }

    /// 원본 파일은 두고 내 내용만 버전에 남긴다(바뀐 파일을 다시 열기 전).
    pub fn keep(&self, id: &str, bytes: &[u8]) -> StoreResult<()> {
        self.write_version(&self.doc_record(id)?, bytes, "kept").map(|_| ())
    }

    // ── 받은 원본 ───────────────────────────────────────────
    fn originals_dir(&self, path: &str) -> PathBuf {
        self.root.join("originals").join(stable_hash(path.as_bytes()))
    }

    /// `path`의 지금 내용이 우리가 쓴 것이 아니면 보관한다. 새로 보관했으면 true.
    fn keep_original(&self, path: &str) -> StoreResult<bool> {
        let source = Path::new(path);
        if !source.is_file() {
            return Ok(false);
        }
        let failed = |e: std::io::Error| {
            crate::log_dw(&format!("store original failed os={:?}", e.raw_os_error()));
            err("original_not_kept")
        };
        let bytes = fs::read(source).map_err(failed)?;
        let hash = stable_hash(&bytes);
        let dir = self.originals_dir(path);
        if fs::read_to_string(dir.join("ours")).is_ok_and(|ours| ours == hash) {
            return Ok(false);
        }
        let held = format!("-{hash}.");
        if fs::read_dir(&dir).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().contains(&held))) {
            return Ok(false);
        }
        let ext = source
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .filter(|e| e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".into());
        fs::create_dir_all(&dir).map_err(failed)?;
        fs::write(dir.join("path.txt"), path).map_err(failed)?;
        let tmp = dir.join("keeping.tmp");
        let written = File::create(&tmp)
            .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&tmp, dir.join(format!("{}-{hash}.{ext}", now_millis()))));
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(failed(e));
        }
        Ok(true)
    }

    /// 우리가 `path`에 쓴 내용을 적어 둔다(다음 저장이 그것을 받은 원본으로 여기지 않게).
    /// 못 적으면 다음에 한 벌 더 보관할 뿐이다.
    fn mark_ours(&self, path: &str, bytes: &[u8]) {
        let dir = self.originals_dir(path);
        let _ = fs::create_dir_all(&dir).and_then(|()| fs::write(dir.join("ours"), stable_hash(bytes)));
    }

    /// 이 문서의 원본을 새로 보관했다는 것을 한 번만 알려 준다.
    pub fn original_news(&self, id: &str) -> bool {
        self.untold.lock().unwrap().remove(id)
    }

    // ── 저장(원자적) ────────────────────────────────────────
    /// 열린 문서의 원본 경로에 바이트를 쓰고 `source` 버전을 더한다.
    /// 순서: 임시 파일(fsync) → 버전 → 갈아끼우기. 어느 단계든 실패하면 원본은 그대로다.
    pub fn save(&self, id: &str, bytes: &[u8], source: &str) -> StoreResult<()> {
        self.save_keeping(id, bytes, source, &[])
    }

    /// `keep`의 버전은 이번 저장의 정리에서 버리지 않는다.
    fn save_keeping(&self, id: &str, bytes: &[u8], source: &str, keep: &[&str]) -> StoreResult<()> {
        if !matches!(source, "save" | "ai" | "restore") {
            return Err(err("bad_source"));
        }
        let record = self.doc_record(id)?;
        let target = PathBuf::from(&record.path);
        self.verify(id, &target, false)?;
        if self.keep_original(&record.path)? {
            self.untold.lock().unwrap().insert(id.to_string());
        }
        let tmp = self.write_temp(&target, bytes)?;
        if let Err(e) = self.write_version_keeping(&record, bytes, source, keep) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let modified = fs::metadata(&tmp).and_then(|m| m.modified()).ok();
        // 쓰는 동안 바뀌었을 수 있어 갈아끼우기 바로 앞에서 한 번 더 본다.
        if let Err(e) = self.verify(id, &target, false).and_then(|()| promote(&tmp, &target)) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        self.remember(id, modified, bytes);
        self.mark_ours(&record.path, bytes);
        {
            let mut docs = self.docs.lock().unwrap();
            if let Some(rec) = docs.get_mut(id) {
                rec.saved_at = Some(now_millis());
            }
        }
        // 저장된 문서를 최근 목록 맨 앞으로(기록 갱신 실패는 저장을 막지 않는다).
        if let Some(rec) = self.doc_record(id).ok() {
            self.push_recent(rec);
        }
        Ok(())
    }

    /// 같은 폴더의 임시 파일에 바이트를 쓰고 fsync한다. 실패하면 임시 파일을 치운다.
    fn write_temp(&self, target: &Path, bytes: &[u8]) -> StoreResult<PathBuf> {
        // 옛 형식의 원본을 이름과 다른 내용으로 덮지 않는다.
        let ext = target.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if new_in_old(&ext, bytes) {
            return Err(err("old_format"));
        }
        // Windows의 읽기 전용 속성은 갈아끼우기를 막는다. 임시 파일을 만들기 전에 알린다.
        #[cfg(windows)]
        if fs::metadata(target).is_ok_and(|m| m.permissions().readonly()) {
            return Err(err("read_only"));
        }
        let dir = target.parent().ok_or_else(|| err("io"))?;
        let tmp = dir.join(format!(
            ".{}.{}.dwtmp",
            target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "doc".into()),
            now_nanos()
        ));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(write_failed("temp_create"))?;
        if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(write_failed("temp_write")(e));
        }
        drop(f);
        // 원본 파일의 권한 모드를 유지한다.
        #[cfg(unix)]
        if let Ok(md) = fs::metadata(target) {
            let _ = fs::set_permissions(&tmp, md.permissions());
        }
        Ok(tmp)
    }

    // ── 버전 ────────────────────────────────────────────────
    /// 열린 문서의 버전 목록(새 것부터). 앱을 다시 켠 뒤에도 id만 알면 본다.
    pub fn versions(&self, id: &str) -> StoreResult<Vec<VersionInfo>> {
        if !valid_id(id) {
            return Err(err("not_found"));
        }
        let dir = self.versions_dir(id);
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|_| err("not_found"))?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some((millis, _, source, _)) = parse_version_name(&name) {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                out.push(VersionInfo { id: name, saved_at: millis, source, size });
            }
        }
        out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        Ok(out)
    }

    // ── 다른 이름으로 저장 ──────────────────────────────────
    /// 열린 문서를 새 자리에 쓰고 기록의 경로·이름·형식을 바꾼다(버전은 원래 id에 계속 쌓인다).
    pub fn save_as(&self, id: &str, new_path: &str, bytes: &[u8], source: &str) -> StoreResult<DocRecord> {
        if !matches!(source, "save" | "ai") {
            return Err(err("bad_source"));
        }
        let p = Path::new(new_path);
        if !p.is_absolute() {
            return Err(err("not_absolute"));
        }
        let record = self.doc_record(id)?;
        let target = p.to_path_buf();
        // 고른 자리가 지금 연 파일이면 저장과 같이 확인한다.
        let own = real_path(&target).is_ok_and(|real| real.to_string_lossy() == record.path.as_str());
        let unchanged = || if own { self.verify(id, &target, false) } else { Ok(()) };
        unchanged()?;
        if let Ok(real) = real_path(&target) {
            if self.keep_original(&real.to_string_lossy())? {
                self.untold.lock().unwrap().insert(id.to_string());
            }
        }
        let tmp = self.write_temp(&target, bytes)?;
        // 버전의 확장자는 담긴 바이트의 형식, 곧 새 파일 이름을 따른다.
        let mut versioned = record.clone();
        if let Some(name) = target.file_name() {
            versioned.name = name.to_string_lossy().into_owned();
        }
        let version = match self.write_version(&versioned, bytes, source) {
            Ok(version) => version,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        let modified = fs::metadata(&tmp).and_then(|m| m.modified()).ok();
        if let Err(e) = unchanged().and_then(|()| promote(&tmp, &target)) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        self.remember(id, modified, bytes);
        let canonical = real_path(&target)
            .unwrap_or(target)
            .to_string_lossy()
            .into_owned();
        self.mark_ours(&canonical, bytes);
        let name = Path::new(&canonical)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| record.name.clone());
        let version = version.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.carry_history(id, &record.path, &canonical, &version);
        // 옛 경로를 다시 열면 그 파일이 새 문서로 열려야 한다.
        {
            let mut opened = self.opened.lock().unwrap();
            opened.remove(&record.path);
            opened.insert(canonical.clone(), id.to_string());
        }
        let mut updated = record;
        updated.path = canonical;
        updated.name = name;
        updated.kind = detect_kind(&updated.name).to_string();
        updated.saved_at = Some(now_millis());
        self.docs.lock().unwrap().insert(id.to_string(), updated.clone());
        self.push_recent(updated.clone());
        Ok(updated)
    }

    /// 내보낸 사본을 쓴다(문서 기록은 그대로). 그 자리에 받은 파일이 있으면 저장처럼 먼저 보관한다.
    pub fn export(&self, path: &str, bytes: &[u8]) -> StoreResult<()> {
        let target = Path::new(path);
        if !target.is_absolute() {
            return Err(err("not_absolute"));
        }
        if let Ok(real) = real_path(target) {
            self.keep_original(&real.to_string_lossy())?;
        }
        let tmp = self.write_temp(target, bytes)?;
        promote(&tmp, target).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        if let Ok(real) = real_path(target) {
            self.mark_ours(&real.to_string_lossy(), bytes);
        }
        Ok(())
    }

    /// 아직 경로가 없는 새 문서를 처음 저장한다: 파일을 원자적으로 쓰고 연 문서로 등록한다.
    pub fn save_new(&self, new_path: &str, bytes: &[u8], source: &str) -> StoreResult<DocRecord> {
        if !matches!(source, "save" | "ai") {
            return Err(err("bad_source"));
        }
        let p = Path::new(new_path);
        if !p.is_absolute() {
            return Err(err("not_absolute"));
        }
        let target = p.to_path_buf();
        // 있던 파일을 바꾸는 것이면 그 내용은 원본으로 남긴다.
        let replaced = match real_path(&target) {
            Ok(real) => self.keep_original(&real.to_string_lossy())?,
            Err(_) => false,
        };
        let tmp = self.write_temp(&target, bytes)?;
        if let Err(e) = promote(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let record = self.open_path(new_path)?;
        self.mark_ours(&record.path, bytes);
        if replaced {
            self.untold.lock().unwrap().insert(record.id.clone());
        }
        // 이번 실행에 연 적 있는 경로면 open_path가 새로 읽지 않는다.
        self.remember(&record.id, fs::metadata(&target).and_then(|m| m.modified()).ok(), bytes);
        // 방금 open_path가 같은 내용을 열기 스냅샷으로 남겼으면 저장 버전 하나로 둔다.
        if let Some(first) = self.versions(&record.id).ok().and_then(|v| v.into_iter().next()) {
            let file = self.versions_dir(&record.id).join(&first.id);
            if first.source == "open" && fs::read(&file).is_ok_and(|held| held == bytes) {
                let _ = fs::remove_file(file);
            }
        }
        // 파일은 이미 저장됐다. 버전을 못 남겨도 실패로 알리지 않는다.
        if let Err(e) = self.write_version(&record, bytes, source) {
            crate::log_dw(&format!("save_new version failed id={}: {e}", record.id));
        }
        let mut updated = record;
        updated.saved_at = Some(now_millis());
        self.docs.lock().unwrap().insert(updated.id.clone(), updated.clone());
        self.push_recent(updated.clone());
        Ok(updated)
    }

    // ── 최근 목록 ───────────────────────────────────────────
    /// recent.json을 읽는다(없으면 빈 목록). 새 것부터.
    pub fn recent_records(&self) -> Vec<DocRecord> {
        let Ok(text) = fs::read_to_string(self.recent_file()) else { return Vec::new() };
        let records: Vec<DocRecord> = serde_json::from_str(&text).unwrap_or_default();
        let mut records = records;
        records.sort_by(|a, b| b.opened_at.cmp(&a.opened_at));
        records
    }

    pub fn recent_list(&self) -> Vec<DocRecord> {
        self.recent_records()
    }

    /// 최근 목록 맨 앞에 넣는다(같은 경로·같은 id는 하나만). 50개를 넘으면 뒤부터 버린다.
    fn push_recent(&self, record: DocRecord) {
        let mut records: Vec<DocRecord> = self
            .recent_records()
            .into_iter()
            .filter(|r| r.path != record.path && r.id != record.id)
            .collect();
        records.insert(0, record);
        records.truncate(MAX_RECENT);
        // 최근 목록 저장 실패는 문서 열기·저장을 막지 않는다.
        let _ = self.save_recent(&records);
    }

    /// 최근 목록에서 문서 하나를 뺀다.
    pub fn recent_remove(&self, id: &str) -> StoreResult<()> {
        let before = self.recent_records();
        let mut after: Vec<DocRecord> = before.iter().filter(|r| r.id != id).cloned().collect();
        if after.len() == before.len() {
            return Err(err("not_found"));
        }
        let _ = self.save_recent(&mut after);
        Ok(())
    }

    fn save_recent(&self, records: &[DocRecord]) -> StoreResult<()> {
        fs::create_dir_all(&self.root).map_err(write_failed("recent_dir"))?;
        let json = serde_json::to_string_pretty(records).map_err(|_| err("io"))?;
        let tmp = self.root.join(format!(".recent.{}.dwtmp", now_nanos()));
        let mut f = File::create(&tmp).map_err(write_failed("recent_create"))?;
        if let Err(e) = f.write_all(json.as_bytes()).and_then(|_| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(write_failed("recent_write")(e));
        }
        drop(f);
        promote(&tmp, &self.recent_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험용 저장소. 문서는 뿌리 밖 `work/`에 둔다(원본 경로가 저장 자리다).
    fn temp_store(tag: &str) -> (Store, PathBuf) {
        let root = std::env::temp_dir().join(format!("dw-store-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("work")).unwrap();
        (Store::new(root.clone()), root.join("work"))
    }

    fn write_file(path: &Path, bytes: &[u8]) {
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn full_disk_has_its_own_code() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(write_failed("temp_write")(full).0, "disk_full");
    }

    #[test]
    fn detect_kind_by_extension() {
        assert_eq!(detect_kind("a.HWP"), "hwp");
        assert_eq!(detect_kind("b.hwpx"), "hwpx");
        assert_eq!(detect_kind("c.pdf"), "pdf");
        for (name, want) in [("d.docx", "docx"), ("e.xlsx", "xlsx"), ("f.pptx", "pptx"), ("g.doc", "doc"), ("h.xls", "xls"), ("i.ppt", "ppt")] {
            assert_eq!(detect_kind(name), want, "{name}");
        }
        assert_eq!(detect_kind("j.txt"), "other");
        assert_eq!(detect_kind("k"), "other");
        assert_eq!(detect_kind("l.hwp.bak"), "other");
    }

    #[test]
    fn parse_version_name_shapes() {
        let (millis, seq, source, ext) = parse_version_name("1712345678901-save.hwp").unwrap();
        assert_eq!((millis, seq, source.as_str(), ext.as_str()), (1712345678901, 0, "save", "hwp"));
        let (millis, seq, source, _) = parse_version_name("1712345678901-3-ai.hwpx").unwrap();
        assert_eq!((millis, seq, source.as_str()), (1712345678901, 3, "ai"));
        assert!(parse_version_name("../escape.hwp").is_none());
        assert!(parse_version_name("nope").is_none());
        assert!(parse_version_name("1712345678901-attack.hwp").is_none());
        assert!(parse_version_name("1712345678901-save.hwp/..").is_none());
    }

    #[test]
    fn open_path_checks_path_and_size() {
        let (store, work) = temp_store("open-check");
        // 상대 경로는 not_absolute.
        assert_eq!(store.open_path("work/a.hwp").unwrap_err().0, "not_absolute");
        // 없는 파일은 not_found.
        let missing = work.join("nonexistent-xyz").join("a.hwp");
        assert_eq!(store.open_path(missing.to_str().unwrap()).unwrap_err().0, "not_found");
        // 1 GiB를 넘으면 too_large.
        let big = work.join("big.hwp");
        let f = File::create(&big).unwrap();
        f.set_len(MAX_FILE_BYTES + 1).unwrap();
        drop(f);
        assert_eq!(store.open_path(big.to_str().unwrap()).unwrap_err().0, "too_large");
    }

    #[test]
    fn open_records_once_per_run_and_dedupes_recent() {
        let (store, work) = temp_store("open-once");
        let doc = work.join("doc.hwp");
        write_file(&doc, b"one");

        let rec1 = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec1.kind, "hwp");
        assert_eq!(rec1.name, "doc.hwp");
        // 이번 실행에 다시 열면 같은 기록(새 버전 없음).
        let rec2 = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec1.id, rec2.id);
        let versions = store.versions(&rec1.id).unwrap();
        assert_eq!(versions.len(), 1, "open 버전은 실행마다 한 번");
        assert_eq!(versions[0].source, "open");
        // 최근 목록에는 하나(정규화 경로로 겹치지 않는다).
        assert_eq!(store.recent_list().len(), 1);

        // 다른 실행(새 Store)에서 같은 뿌리를 쓰면 id를 이어 쓰고 open 버전을 하나 더 남긴다.
        let store2 = Store::new(store.versions_dir(&rec1.id).parent().unwrap().parent().unwrap().to_path_buf());
        let rec3 = store2.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec3.id, rec1.id, "재시작해도 버전 폴더를 이어 쓴다");
        assert_eq!(store2.versions(&rec1.id).unwrap().len(), 1, "같은 내용은 다시 남기지 않는다");
    }

    #[test]
    fn read_and_save_roundtrip() {
        let (store, work) = temp_store("roundtrip");
        let doc = work.join("r.hwp");
        write_file(&doc, b"original-bytes");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();

        assert_eq!(store.read(&rec.id).unwrap(), b"original-bytes");
        store.save(&rec.id, b"new-bytes", "save").unwrap();
        assert_eq!(store.read(&rec.id).unwrap(), b"new-bytes");
        assert_eq!(fs::read(&doc).unwrap(), b"new-bytes", "원본 경로에 쓴다");
        // 원본 파일 권한 모드 유지(644).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&doc).unwrap().permissions().mode() & 0o777, 0o644);
        }
        let sources: Vec<String> = store.versions(&rec.id).unwrap().into_iter().map(|v| v.source).collect();
        assert!(sources.contains(&"save".to_string()) && sources.contains(&"open".to_string()));
        // 알 수 없는 source는 거절.
        assert_eq!(store.save(&rec.id, b"x", "wifi").unwrap_err().0, "bad_source");
        // 알 수 없는 id는 not_found.
        assert_eq!(store.read("deadbeef").unwrap_err().0, "not_found");
    }

    #[cfg(unix)]
    #[test]
    fn failed_save_keeps_original() {
        let (store, work) = temp_store("atomic");
        let doc = work.join("keep.hwp");
        write_file(&doc, b"keep-me");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();

        // 문서 폴더를 쓰기 금지로 만들면 임시 파일이 못 생겨 저장이 실패한다.
        let mut perms = fs::metadata(&work).unwrap().permissions();
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o555);
        fs::set_permissions(&work, perms).unwrap();
        let result = store.save(&rec.id, b"must-not-land", "save");
        let mut perms = fs::metadata(&work).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&work, perms).unwrap();

        assert_eq!(result.unwrap_err().0, "write_denied");
        assert_eq!(fs::read(&doc).unwrap(), b"keep-me", "원본은 그대로여야 한다");
        // 임시 파일이 남지 않는다.
        let leftovers: Vec<_> = fs::read_dir(&work).unwrap().flatten().map(|e| e.file_name()).filter(|n| n.to_string_lossy().contains("dwtmp")).collect();
        assert!(leftovers.is_empty(), "임시 파일 잔여: {leftovers:?}");
        // 실패 후 정상 저장은 다시 된다.
        store.save(&rec.id, b"after-failure", "save").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"after-failure");
    }

    #[cfg(windows)]
    fn leftovers(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("dwtmp")).count()
    }

    /// 다른 프로그램(워드 등)처럼 지우기 공유 없이 연 파일: 원본이 남고 `in_use`, 닫으면 저장된다.
    #[cfg(windows)]
    #[test]
    fn save_over_a_held_file_keeps_original() {
        use std::os::windows::fs::OpenOptionsExt;
        let (store, work) = temp_store("held");
        let doc = work.join("held.hwpx");
        write_file(&doc, b"keep-me");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        let held = OpenOptions::new().read(true).share_mode(1 /* FILE_SHARE_READ */).open(&doc).unwrap();
        assert_eq!(store.save(&rec.id, b"must-not-land", "save").unwrap_err().0, "in_use");
        assert_eq!(fs::read(&doc).unwrap(), b"keep-me");
        assert_eq!(leftovers(&work), 0);
        drop(held);
        store.save(&rec.id, b"after-close", "save").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"after-close");
    }

    #[cfg(windows)]
    #[test]
    fn save_over_a_read_only_file_is_refused() {
        let (store, work) = temp_store("readonly");
        let doc = work.join("ro.hwpx");
        write_file(&doc, b"keep-me");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        let set = |on: bool| {
            let mut p = fs::metadata(&doc).unwrap().permissions();
            p.set_readonly(on);
            fs::set_permissions(&doc, p).unwrap();
        };
        set(true);
        assert_eq!(store.save(&rec.id, b"must-not-land", "save").unwrap_err().0, "read_only");
        assert_eq!(fs::read(&doc).unwrap(), b"keep-me");
        assert_eq!(leftovers(&work), 0);
        set(false);
    }

    /// 폴더에 새 파일을 못 만드는 거부(여기서는 ACL)는 `write_denied`. 갈아끼우기의 거부는
    /// 잡은 곳이 없으면 `in_use`가 아니다.
    #[cfg(windows)]
    #[test]
    fn save_denied_by_the_system_is_not_reported_as_in_use() {
        let (store, work) = temp_store("denied");
        let doc = work.join("denied.hwpx");
        write_file(&doc, b"keep-me");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert!(!held_by_another(&doc));
        let icacls = |args: &[&str]| {
            assert!(std::process::Command::new("icacls").arg(&work).args(args).output().unwrap().status.success());
        };
        let user = std::env::var("USERNAME").unwrap();
        icacls(&["/deny", &format!("{user}:(WD)")]);
        let result = store.save(&rec.id, b"must-not-land", "save");
        icacls(&["/remove:d", &user]);
        assert_eq!(result.unwrap_err().0, "write_denied");
        assert_eq!(fs::read(&doc).unwrap(), b"keep-me");
        assert_eq!(leftovers(&work), 0);
    }

    /// 260자를 넘는 한글 경로. 기록의 경로에는 `\\?\` 머리가 없다.
    #[test]
    fn long_korean_paths_open_and_save() {
        let (store, work) = temp_store("long");
        let mut dir = work;
        for _ in 0..6 {
            dir = dir.join("아주 긴 한글 폴더 이름 ".repeat(4).trim_end());
        }
        fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("제안서 (최종).hwpx");
        write_file(&doc, b"one");
        assert!(doc.to_str().unwrap().encode_utf16().count() > 260);
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert!(!rec.path.starts_with(r"\\?\"));
        store.save(&rec.id, b"two", "save").unwrap();
        assert_eq!(store.read(&rec.id).unwrap(), b"two");
        assert_eq!(store.open_path(&rec.path).unwrap().id, rec.id);
    }

    /// 열고 화면이 읽은 상태의 문서.
    fn opened(tag: &str) -> (Store, PathBuf, PathBuf, DocRecord) {
        let (store, work) = temp_store(tag);
        let doc = work.join("shared.hwpx");
        write_file(&doc, b"original");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        store.read(&rec.id).unwrap();
        (store, work, doc, rec)
    }

    fn touch(path: &Path) {
        let later = SystemTime::now() + std::time::Duration::from_secs(90);
        OpenOptions::new().write(true).open(path).unwrap().set_modified(later).unwrap();
    }

    #[test]
    fn save_refuses_a_file_changed_outside() {
        let (store, work, doc, rec) = opened("changed");
        // 크기가 같아도 내용이 다르면 바뀜이다.
        write_file(&doc, b"theirs!!");
        touch(&doc);
        assert_eq!(store.check(&rec.id).unwrap_err().0, "changed");
        for source in ["save", "ai", "restore"] {
            assert_eq!(store.save(&rec.id, b"mine", source).unwrap_err().0, "changed", "{source}");
        }
        assert_eq!(fs::read(&doc).unwrap(), b"theirs!!");
        assert_eq!(fs::read_dir(&work).unwrap().count(), 1, "임시 파일이 남지 않는다");
        // 같은 자리로의 다른 이름 저장도 덮어쓰지 않는다.
        let path = doc.to_str().unwrap();
        assert_eq!(store.save_as(&rec.id, path, b"mine", "ai").unwrap_err().0, "changed");
        assert_eq!(fs::read(&doc).unwrap(), b"theirs!!");
        // 다시 읽으면(다시 열기) 그 내용 위에 저장된다. 내 내용은 버전에 남길 수 있다.
        store.keep(&rec.id, b"mine").unwrap();
        let versions = store.versions(&rec.id).unwrap();
        assert!(versions.iter().any(|v| store.entry_read(&rec.id, &v.id).unwrap() == b"mine"));
        assert_eq!(fs::read(&doc).unwrap(), b"theirs!!");
        store.read(&rec.id).unwrap();
        store.save(&rec.id, b"merged", "save").unwrap();
    }

    #[test]
    fn a_touched_file_is_not_a_conflict() {
        let (store, _work, doc, rec) = opened("touched");
        touch(&doc);
        store.check(&rec.id).unwrap();
        touch(&doc);
        store.save(&rec.id, b"mine", "save").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"mine");
    }

    #[test]
    fn own_saves_follow_each_other() {
        let (store, _work, doc, rec) = opened("consecutive");
        for bytes in [&b"one"[..], b"two", b"two", b"three-longer"] {
            store.save(&rec.id, bytes, "save").unwrap();
            store.check(&rec.id).unwrap();
        }
        store.save(&rec.id, b"restored", "restore").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"restored");
    }

    #[test]
    fn save_as_moves_the_watch_to_the_new_file() {
        let (store, work, doc, rec) = opened("moved-watch");
        write_file(&doc, b"theirs!!");
        let mine = work.join("mine.hwpx");
        store.save_as(&rec.id, mine.to_str().unwrap(), b"mine", "save").unwrap();
        store.save(&rec.id, b"mine-2", "save").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"theirs!!");
        write_file(&mine, b"edited outside");
        assert_eq!(store.save(&rec.id, b"mine-3", "save").unwrap_err().0, "changed");
        // 옛 경로를 다시 열면 내 사본이 아니라 그 파일이 열린다.
        let again = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_ne!(again.id, rec.id);
        assert_eq!(store.read(&again.id).unwrap(), b"theirs!!");
    }

    #[test]
    fn save_refuses_a_deleted_file_and_a_missing_folder() {
        let (store, work, doc, rec) = opened("gone");
        fs::remove_file(&doc).unwrap();
        assert_eq!(store.check(&rec.id).unwrap_err().0, "gone");
        assert_eq!(store.save(&rec.id, b"mine", "save").unwrap_err().0, "gone");
        assert!(!doc.exists(), "지워진 파일을 되살리지 않는다");
        // 다른 이름으로 저장은 같은 자리에도 새로 쓸 수 있다.
        store.save_as(&rec.id, doc.to_str().unwrap(), b"mine", "save").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"mine");
        // 폴더째 없어지면(저장 장치가 빠지면) 다른 코드다.
        fs::remove_dir_all(&work).unwrap();
        assert_eq!(store.check(&rec.id).unwrap_err().0, "unavailable");
        assert_eq!(store.save(&rec.id, b"mine", "save").unwrap_err().0, "unavailable");
    }

    #[test]
    fn a_new_document_is_watched_after_its_first_save() {
        let (store, work) = temp_store("new-watch");
        let doc = work.join("new.hwpx");
        let rec = store.save_new(doc.to_str().unwrap(), b"first", "save").unwrap();
        store.save(&rec.id, b"second", "save").unwrap();
        write_file(&doc, b"theirs");
        assert_eq!(store.save(&rec.id, b"third", "save").unwrap_err().0, "changed");
    }

    #[test]
    fn the_received_original_outlives_versions_restarts_and_the_recent_list() {
        let (store, _work, doc, rec) = opened("original");
        assert!(kept_originals(&store).is_empty(), "보기만 한 파일은 보관하지 않는다");
        store.save(&rec.id, b"mine-0", "save").unwrap();
        assert!(store.original_news(&rec.id));
        assert!(!store.original_news(&rec.id), "한 번만 알린다");
        for i in 1..35u32 {
            store.save(&rec.id, format!("mine-{i}").as_bytes(), "ai").unwrap();
        }
        assert!(!store.original_news(&rec.id));
        store.recent_remove(&rec.id).unwrap();

        let again = Store::new(store.root().to_path_buf());
        let rec2 = again.open_path(doc.to_str().unwrap()).unwrap();
        again.read(&rec2.id).unwrap();
        // 지난 실행에 우리가 쓴 내용은 받은 원본이 아니다.
        again.save(&rec2.id, b"next run", "save").unwrap();
        assert_eq!(kept_originals(&again), [b"original".to_vec()]);

        // 밖에서 새 파일로 바뀌면 그것도 원본이다(둘 다 남는다).
        write_file(&doc, b"received again");
        again.read(&rec2.id).unwrap();
        again.save(&rec2.id, b"mine again", "save").unwrap();
        assert!(again.original_news(&rec2.id));
        let bytes = kept_originals(&again);
        assert_eq!(bytes.len(), 2);
        assert!(bytes.contains(&b"original".to_vec()) && bytes.contains(&b"received again".to_vec()));

        // 고른 자리에 저장하고, 사람이 지우면 없어진다.
        let out = doc.with_file_name("copy.hwpx");
        let first = again.history(&rec2.id).unwrap().into_iter().filter(|e| e.kind == "original").last().unwrap();
        again.entry_save(&rec2.id, &first.id, out.to_str().unwrap()).unwrap();
        assert!(out.is_file());
        again.delete_entries(&rec2.id, std::slice::from_ref(&first.id)).unwrap();
        assert_eq!(kept_originals(&again).len(), 1);
    }

    /// 어느 문서 것이든 보관해 둔 받은 원본의 내용.
    fn kept_originals(store: &Store) -> Vec<Vec<u8>> {
        fs::read_dir(store.root().join("originals"))
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|dir| fs::read_dir(dir.path()).into_iter().flatten().flatten())
            .filter(|e| parse_original_name(&e.file_name().to_string_lossy()).is_some())
            .map(|e| fs::read(e.path()).unwrap())
            .collect()
    }

    #[test]
    fn no_overwrite_when_the_original_cannot_be_kept() {
        let (store, work, doc, rec) = opened("no-snapshot");
        write_file(&store.root().join("originals"), b"a file where the folder should be");
        assert_eq!(store.save(&rec.id, b"mine", "save").unwrap_err().0, "original_not_kept");
        assert_eq!(store.save(&rec.id, b"mine", "ai").unwrap_err().0, "original_not_kept");
        assert_eq!(fs::read(&doc).unwrap(), b"original");
        store.save_as(&rec.id, work.join("mine.hwpx").to_str().unwrap(), b"mine", "save").unwrap();
    }

    #[test]
    fn a_new_document_has_no_original_and_replaced_files_are_kept() {
        let (store, work, doc, rec) = opened("new-original");
        let fresh = work.join("fresh.hwpx");
        let new = store.save_new(fresh.to_str().unwrap(), b"first", "save").unwrap();
        store.save(&new.id, b"second", "save").unwrap();
        assert!(kept_originals(&store).is_empty());
        // 다른 이름으로 저장은 받은 파일을 건드리지 않아 원본을 만들지 않는다.
        store.save_as(&rec.id, work.join("copy.hwpx").to_str().unwrap(), b"mine", "save").unwrap();
        assert!(kept_originals(&store).is_empty());
        // 있던 받은 파일 위에 쓰면 그 내용을 보관한다.
        store.save_as(&new.id, doc.to_str().unwrap(), b"over", "save").unwrap();
        assert_eq!(kept_originals(&store), [b"original".to_vec()]);
    }

    #[test]
    fn an_export_over_a_received_file_keeps_it_and_leaves_the_document_alone() {
        let (store, work, doc, rec) = opened("export");
        let out = work.join("copy.hwp");
        let versions = store.versions(&rec.id).unwrap().len();
        store.export(out.to_str().unwrap(), b"one").unwrap();
        store.export(out.to_str().unwrap(), b"two").unwrap();
        assert!(kept_originals(&store).is_empty(), "우리가 낸 사본은 원본이 아니다");
        write_file(&out, b"theirs");
        store.export(out.to_str().unwrap(), b"three").unwrap();
        assert_eq!(kept_originals(&store), [b"theirs".to_vec()]);
        assert_eq!(fs::read(&doc).unwrap(), b"original");
        assert_eq!(store.versions(&rec.id).unwrap().len(), versions);
    }

    #[test]
    fn a_day_of_saves_keeps_the_latest_thirty_and_one_more() {
        let (store, work) = temp_store("cap");
        let doc = work.join("cap.hwp");
        write_file(&doc, b"v0");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        for i in 0..35u32 {
            let bytes = format!("content-{i}").into_bytes();
            store.save(&rec.id, &bytes, "save").unwrap();
        }
        let versions = store.versions(&rec.id).unwrap();
        assert_eq!(versions.len(), history::KEEP_LATEST + 1, "오래된 것은 하루에 하나");
        // 마지막 저장이 목록 맨 앞이고 파일 내용도 맞다.
        assert_eq!(versions[0].source, "save");
        let newest = store.entry_read(&rec.id, &versions[0].id).unwrap();
        assert_eq!(newest, b"content-34");
        // 최근 것은 남아 있고 목록은 새 것부터다.
        let mut sorted = versions.clone();
        sorted.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        assert_eq!(versions, sorted);
    }

    #[test]
    fn save_as_updates_record_and_path() {
        let (store, work) = temp_store("save-as");
        let doc = work.join("first.hwp");
        write_file(&doc, b"one");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();

        let target = work.join("second.hwpx");
        let updated = store.save_as(&rec.id, target.to_str().unwrap(), b"two", "ai").unwrap();
        assert_eq!(updated.path, real_path(&target).unwrap().to_string_lossy());
        assert_eq!(updated.name, "second.hwpx");
        assert_eq!(updated.kind, "hwpx");
        assert!(updated.saved_at.is_some());
        assert_eq!(fs::read(&doc).unwrap(), b"one", "원래 파일은 그대로");
        assert_eq!(fs::read(&target).unwrap(), b"two");
        // 최근 목록에서 옛 경로는 빠지고 새 경로만 남는다.
        let recent = store.recent_list();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].path, updated.path);
        assert_eq!(store.read(&rec.id).unwrap(), b"two", "id는 같은 문서를 가리킨다");
        // 저장 한 번에 버전 하나, 출처는 부른 쪽이 준 것.
        let added: Vec<String> =
            store.versions(&rec.id).unwrap().into_iter().map(|v| v.source).filter(|s| s != "open").collect();
        assert_eq!(added, ["ai"]);
        // HWPX 바이트를 담은 버전은 .hwpx다(옛 이름의 확장자가 아니다).
        let ai = store.versions(&rec.id).unwrap().into_iter().find(|v| v.source == "ai").unwrap();
        assert!(ai.id.ends_with(".hwpx"), "{}", ai.id);
    }

    #[test]
    fn save_new_succeeds_when_only_the_version_fails() {
        let (store, work) = temp_store("save-new-noversion");
        // 버전 폴더 자리에 파일이 있으면 버전을 남길 수 없다.
        write_file(&work.parent().unwrap().join("versions"), b"x");
        let target = work.join("new.hwp");
        let rec = store.save_new(target.to_str().unwrap(), b"body", "save").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"body");
        assert!(rec.saved_at.is_some());
        assert_eq!(store.read(&rec.id).unwrap(), b"body", "연 문서로 등록한다");
        assert_eq!(store.recent_list()[0].path, rec.path);
    }

    #[test]
    fn recent_caps_and_removes() {
        let (store, work) = temp_store("recent");
        for i in 0..55u32 {
            let doc = work.join(format!("doc{i}.txt"));
            write_file(&doc, b"x");
            store.open_path(doc.to_str().unwrap()).unwrap();
        }
        assert_eq!(store.recent_list().len(), MAX_RECENT, "50개만 남는다");
        // 새 것이 맨 앞.
        let list = store.recent_list();
        assert_eq!(list[0].name, "doc54.txt");
        // 하나 빼기.
        let id = list[0].id.clone();
        store.recent_remove(&id).unwrap();
        assert_eq!(store.recent_list().len(), MAX_RECENT - 1);
        assert!(store.recent_list().iter().all(|r| r.id != id));
        assert_eq!(store.recent_remove("deadbeef").unwrap_err().0, "not_found");
    }

    #[test]
    fn entry_read_blocks_path_tricks() {
        let (store, work) = temp_store("traversal");
        let doc = work.join("t.hwp");
        write_file(&doc, b"x");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(store.entry_read(&rec.id, "../other.hwp").unwrap_err().0, "not_found");
        assert_eq!(store.entry_read(&rec.id, "original:../../recent.json").unwrap_err().0, "not_found");
        assert_eq!(store.entry_read("../evil", "1-save.hwp").unwrap_err().0, "not_found");
        let versions = store.versions(&rec.id).unwrap();
        assert_eq!(store.entry_read(&rec.id, &versions[0].id).unwrap(), b"x");
    }

    #[test]
    fn an_old_office_file_is_never_overwritten_with_the_new_format() {
        let (store, work) = temp_store("old-office");
        let doc = work.join("옛 문서.DOC");
        fs::write(&doc, b"\xd0\xcf\x11\xe0old").unwrap();
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec.kind, "doc");
        let zip = b"PK\x03\x04new";
        assert_eq!(store.save(&rec.id, zip, "save").unwrap_err().0, "old_format");
        assert_eq!(store.save_as(&rec.id, doc.to_str().unwrap(), zip, "save").unwrap_err().0, "old_format");
        assert_eq!(store.export(doc.to_str().unwrap(), zip).unwrap_err().0, "old_format");
        // 고치던 내용의 버전은 담긴 형식의 이름으로 남는다.
        store.keep(&rec.id, zip).unwrap();
        assert!(store.versions(&rec.id).unwrap().iter().any(|v| v.source == "kept" && v.id.ends_with(".docx")));
        let target = work.join("옛 문서.docx");
        let saved = store.save_as(&rec.id, target.to_str().unwrap(), zip, "save").unwrap();
        assert_eq!((saved.kind.as_str(), fs::read(&target).unwrap().as_slice()), ("docx", zip.as_slice()));
        assert_eq!(fs::read(&doc).unwrap(), b"\xd0\xcf\x11\xe0old");
    }
}
