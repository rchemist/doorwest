//! 데스크톱 문서 저장소(W0).
//!
//! - 데이터 뿌리는 `<app_data_dir>/desktop/`이다(모바일 앱의 `files/`와 갈라 둔다).
//! - 최근 문서 목록은 `recent.json`(최대 50, 정규화 경로로 겹치지 않게, 새 것부터).
//! - 문서를 처음 열면 그 순간의 원본을 `versions/<id>/<millis>-open.<ext>`로 남기고,
//!   저장할 때마다 `versions/<id>/<millis>-<source>.<ext>`(save·ai·restore)를 더한다.
//!   버전은 문서당 최대 30개(넘으면 가장 오래된 것부터 버린다).
//! - 저장은 원본 경로에 원자적으로 쓴다(같은 폴더 임시 파일 → fsync → 갈아끼우기).
//!   어느 단계가 실패해도 원본이 그대로 남는다.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 한 문서의 최대 크기(1 GiB). 넘으면 `too_large`.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// recent.json이 기억하는 최근 문서 수.
pub const MAX_RECENT: usize = 50;
/// 문서 하나가 남기는 버전 수.
pub const MAX_VERSIONS: usize = 30;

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

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn now_nanos() -> u128 {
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
    if !matches!(source, "save" | "ai" | "restore" | "open") {
        return None;
    }
    if !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((millis, seq, source.to_string(), ext.to_string()))
}

/// 쓰기 실패의 단계와 OS 오류 번호만 남긴다(파일 이름·내용은 적지 않는다).
fn write_failed(step: &'static str) -> impl Fn(std::io::Error) -> StoreError {
    move |e| {
        crate::log_dw(&format!("store write failed step={step} os={:?}", e.raw_os_error()));
        // 거부(Windows os error 5)는 보안 프로그램이 막는 일이 있어 화면이 따로 알린다.
        err(if e.kind() == std::io::ErrorKind::PermissionDenied { "write_denied" } else { "io" })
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
fn promote(tmp: &Path, target: &Path) -> StoreResult<()> {
    rename_over(tmp, target)?;
    if let Some(dir) = target.parent() {
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

/// 저장소. 한 실행(앱 프로세스)에 하나, 명령은 Arc<Store>로 공유한다.
pub struct Store {
    root: PathBuf,
    /// 이번 실행에 열린 문서(id → 기록).
    docs: Mutex<HashMap<String, DocRecord>>,
    /// 이번 실행에 열린 정규화 경로 → id(열기 버전을 실행마다 한 번만 남기는 판정).
    opened: Mutex<HashMap<String, String>>,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store {
            root,
            docs: Mutex::new(HashMap::new()),
            opened: Mutex::new(HashMap::new()),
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

        // 앱을 다시 켠 뒤에도 버전 폴더를 이어 쓰도록, 최근 목록에 있던 id를 재활용한다.
        let known = self
            .recent_records()
            .into_iter()
            .find(|r| r.path == canonical_str)
            .map(|r| r.id);
        let id = known.unwrap_or_else(new_id);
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
        fs::read(&path).map_err(|_| err("io"))
    }

    // ── 저장(원자적) ────────────────────────────────────────
    /// 열린 문서의 원본 경로에 바이트를 쓰고 `source` 버전을 더한다.
    /// 순서: 임시 파일(fsync) → 버전 → 갈아끼우기. 어느 단계든 실패하면 원본은 그대로다.
    pub fn save(&self, id: &str, bytes: &[u8], source: &str) -> StoreResult<()> {
        if !matches!(source, "save" | "ai" | "restore") {
            return Err(err("bad_source"));
        }
        let record = self.doc_record(id)?;
        let target = PathBuf::from(&record.path);
        let tmp = self.write_temp(&target, bytes)?;
        if let Err(e) = self.write_version(&record, bytes, source) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = promote(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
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
    /// `versions/<id>/<millis>-<source>.<ext>` 버전을 더하고 개수를 30으로 줄인다.
    fn write_version(&self, record: &DocRecord, bytes: &[u8], source: &str) -> StoreResult<PathBuf> {
        let dir = self.versions_dir(&record.id);
        fs::create_dir_all(&dir).map_err(write_failed("version_dir"))?;
        let ext = record
            .name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".into());
        let millis = now_millis();
        let mut name = format!("{millis}-{source}.{ext}");
        let mut seq = 1u32;
        // 같은 밀리초에 여러 버전이 몰리면 순서 번호를 더해 겹치지 않게 한다.
        while dir.join(&name).exists() {
            name = format!("{millis}-{seq}-{source}.{ext}");
            seq += 1;
        }
        let path = dir.join(&name);
        fs::write(&path, bytes).map_err(write_failed("version_write"))?;
        self.cap_versions(&record.id);
        Ok(path)
    }

    /// 버전이 30을 넘으면 (밀리초, 순서) 기준으로 가장 오래된 것부터 버린다.
    fn cap_versions(&self, id: &str) {
        let dir = self.versions_dir(id);
        let Ok(read) = fs::read_dir(&dir) else { return };
        let mut versions: Vec<(u64, u32, PathBuf)> = read
            .flatten()
            .filter_map(|e| parse_version_name(&e.file_name().to_string_lossy()).map(|v| (v.0, v.1, e.path())))
            .collect();
        if versions.len() <= MAX_VERSIONS {
            return;
        }
        versions.sort_by_key(|(millis, seq, _)| (*millis, *seq));
        let drop_count = versions.len() - MAX_VERSIONS;
        for (_, _, path) in versions.into_iter().take(drop_count) {
            let _ = fs::remove_file(path);
        }
    }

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

    /// 버전 하나의 바이트. version_id는 해석 가능한 버전 파일 이름만 받는다(경로 조각 금지).
    pub fn version_read(&self, id: &str, version_id: &str) -> StoreResult<Vec<u8>> {
        if !valid_id(id) || parse_version_name(version_id).is_none() {
            return Err(err("not_found"));
        }
        let path = self.versions_dir(id).join(version_id);
        if !path.is_file() {
            return Err(err("not_found"));
        }
        fs::read(&path).map_err(|_| err("io"))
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
        let tmp = self.write_temp(&target, bytes)?;
        // 버전의 확장자는 담긴 바이트의 형식, 곧 새 파일 이름을 따른다.
        let mut versioned = record.clone();
        if let Some(name) = target.file_name() {
            versioned.name = name.to_string_lossy().into_owned();
        }
        if let Err(e) = self.write_version(&versioned, bytes, source) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = promote(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let canonical = real_path(&target)
            .unwrap_or(target)
            .to_string_lossy()
            .into_owned();
        let name = Path::new(&canonical)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| record.name.clone());
        let mut updated = record;
        updated.path = canonical;
        updated.name = name;
        updated.kind = detect_kind(&updated.name).to_string();
        updated.saved_at = Some(now_millis());
        self.docs.lock().unwrap().insert(id.to_string(), updated.clone());
        self.push_recent(updated.clone());
        Ok(updated)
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
        let tmp = self.write_temp(&target, bytes)?;
        if let Err(e) = promote(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let record = self.open_path(new_path)?;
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
        assert_eq!(store2.versions(&rec1.id).unwrap().len(), 2);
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

    #[test]
    fn version_cap_is_thirty() {
        let (store, work) = temp_store("cap");
        let doc = work.join("cap.hwp");
        write_file(&doc, b"v0");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        for i in 0..35u32 {
            let bytes = format!("content-{i}").into_bytes();
            store.save(&rec.id, &bytes, "save").unwrap();
        }
        let versions = store.versions(&rec.id).unwrap();
        assert_eq!(versions.len(), MAX_VERSIONS, "30개를 넘기면 가장 오래된 것을 버린다");
        // 마지막 저장이 목록 맨 앞이고 파일 내용도 맞다.
        assert_eq!(versions[0].source, "save");
        let newest = store.version_read(&rec.id, &versions[0].id).unwrap();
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
    fn version_read_blocks_path_tricks() {
        let (store, work) = temp_store("traversal");
        let doc = work.join("t.hwp");
        write_file(&doc, b"x");
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(store.version_read(&rec.id, "../other.hwp").unwrap_err().0, "not_found");
        assert_eq!(store.version_read(&rec.id, "..").unwrap_err().0, "not_found");
        assert_eq!(store.version_read("../evil", "1-save.hwp").unwrap_err().0, "not_found");
        let versions = store.versions(&rec.id).unwrap();
        assert_eq!(store.version_read(&rec.id, &versions[0].id).unwrap(), b"x");
    }
}
