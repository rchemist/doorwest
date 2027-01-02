//! 문서의 지난 버전: 경로 → 문서 id 색인, 보관 규칙, 이름, 받은 원본과 합친 목록, 되돌리기.
//!
//! - 색인 `docs.json`은 최근 목록과 상관없이 남는다. 처음 한 번 `recent.json`에서 옮긴다.
//!   앱 밖에서 옮기거나 이름을 바꾼 파일은 새 경로라 새 이력으로 시작한다.
//! - 보관: 이름 없는 버전은 최근 30개를 두고 더 오래된 것은 하루에 하나(그날의 마지막)를 남긴다.
//!   이름 붙인 버전과 받은 원본은 사람이 지우기 전에는 버리지 않는다.
//! - 다른 이름으로 저장하면 이력은 새 경로를 따라가고, 옛 경로에는 같은 파일들의 하드 링크로
//!   자기 이력이 남는다.

use std::collections::{BTreeMap, HashSet};

use chrono::{Local, TimeZone};

use super::*;

/// 이름 없는 버전 가운데 날짜와 상관없이 남기는 수.
pub const KEEP_LATEST: usize = 30;
const MAX_NAME_CHARS: usize = 100;
const ORIGINAL: &str = "original:";

/// 목록의 한 줄. `id`는 버전 파일 이름이나 `original:<원본 파일 이름>`이다.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub at: u64,
    /// original·open·save·ai·restore·before_restore·kept·named.
    pub kind: String,
    pub name: Option<String>,
    /// 이 줄을 지우면 비워지는 크기(같은 내용이라 감춘 열기 스냅샷 포함).
    pub size: u64,
    /// 지금 파일과 같은 형식이라 되돌릴 수 있는지.
    pub same_format: bool,
}

struct Version {
    file: String,
    millis: u64,
    seq: u32,
    kind: String,
    size: u64,
}

fn extension_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// 옛 Office 이름에 담긴 zip은 새 형식이다(고친 DOC의 내용은 DOCX로 뜬다).
fn content_extension(name: &str, bytes: &[u8]) -> String {
    let ext = extension_of(name);
    if super::new_in_old(&ext, bytes) {
        format!("{ext}x")
    } else {
        ext
    }
}

fn day_of(millis: u64) -> String {
    Local
        .timestamp_millis_opt(millis as i64)
        .earliest()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// 같은 폴더의 임시 파일에 쓰고 갈아끼운다. 반쯤 쓴 파일이 남지 않는다.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> StoreResult<()> {
    let dir = path.parent().ok_or_else(|| err("io"))?;
    let tmp = dir.join(format!(".{}.dwtmp", now_nanos()));
    let written = File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()));
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(write_failed("version_write")(e));
    }
    promote(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ()))
}

impl Store {
    // ── 경로 색인 ───────────────────────────────────────────
    fn index_file(&self) -> PathBuf {
        self.root.join("docs.json")
    }

    /// 있는데 읽지 못하는 색인은 `Err`다. 그때는 아무것도 저장하지 않아야 한다(덮어쓰면 최근 목록
    /// 밖의 문서가 이력을 잃는다).
    fn load_index(&self) -> StoreResult<BTreeMap<String, String>> {
        // 색인이 없던 판: 최근 목록에 남은 것을 옮긴다(버전 폴더는 그대로 쓴다).
        let recent = || -> BTreeMap<String, String> { self.recent_records().into_iter().map(|r| (r.path, r.id)).collect() };
        let unreadable = |e: std::io::Error| {
            crate::log_dw(&format!("store index read failed os={:?}", e.raw_os_error()));
            err("index_unreadable")
        };
        let bytes = match fs::read(self.index_file()) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(recent()),
            Err(e) => return Err(unreadable(e)),
        };
        if let Ok(index) = serde_json::from_slice(&bytes) {
            return Ok(index);
        }
        // 깨진 색인은 덮어쓰지 않고 치워 둔 뒤, 읽히는 줄을 건져 최근 목록과 합친다.
        fs::rename(self.index_file(), self.root.join(format!("docs.{}.bad", now_millis()))).map_err(unreadable)?;
        let mut index = recent();
        let recovered = recover_index(&bytes);
        crate::log_dw(&format!("store index broken, recovered={} recent={}", recovered.len(), index.len()));
        index.extend(recovered);
        self.save_index(&index);
        Ok(index)
    }

    fn save_index(&self, index: &BTreeMap<String, String>) {
        let written = fs::create_dir_all(&self.root)
            .map_err(write_failed("index_dir"))
            .and_then(|()| serde_json::to_vec_pretty(index).map_err(|_| err("io")))
            .and_then(|json| write_atomic(&self.index_file(), &json));
        if let Err(e) = written {
            crate::log_dw(&format!("store index write failed: {e}"));
        }
    }

    /// `path`의 문서 id. 처음 보는 경로면 새로 만들어 적는다.
    pub(super) fn id_for(&self, path: &str) -> String {
        let _guard = self.index_lock.lock().unwrap();
        let had_file = self.index_file().is_file();
        let Ok(mut index) = self.load_index() else {
            // 색인을 못 읽어도 문서는 열린다: 최근 목록의 id, 없으면 적지 않는 임시 id.
            let recent = self.recent_records().into_iter().find(|r| r.path == path);
            return recent.map(|r| r.id).filter(|id| valid_id(id)).unwrap_or_else(new_id);
        };
        let known = index.get(path).cloned().filter(|id| valid_id(id));
        let id = known.clone().unwrap_or_else(new_id);
        if known.is_none() || !had_file {
            index.insert(path.to_string(), id.clone());
            self.save_index(&index);
        }
        id
    }

    // ── 버전 파일 ───────────────────────────────────────────
    fn list_versions(&self, id: &str) -> Vec<Version> {
        let mut out: Vec<Version> = fs::read_dir(self.versions_dir(id))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let file = e.file_name().to_string_lossy().into_owned();
                let (millis, seq, kind, _) = parse_version_name(&file)?;
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                Some(Version { file, millis, seq, kind, size })
            })
            .collect();
        out.sort_by_key(|v| std::cmp::Reverse((v.millis, v.seq)));
        out
    }

    /// 이름 파일이 없을 때만 빈 목록이다. 못 읽거나 깨졌으면 `Err`이고, 깨진 것은 치워 둔다.
    fn names(&self, id: &str) -> StoreResult<BTreeMap<String, String>> {
        let dir = self.versions_dir(id);
        let file = dir.join("names.json");
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => {
                crate::log_dw(&format!("store names read failed os={:?}", e.raw_os_error()));
                return Err(err("names_unreadable"));
            }
        };
        serde_json::from_slice(&bytes).map_err(|_| {
            let moved = fs::rename(&file, dir.join(format!("names.{}.bad", now_nanos())));
            crate::log_dw(&format!("store names broken id={id} set_aside={}", moved.is_ok()));
            err("names_unreadable")
        })
    }

    /// 이름을 잃은 적이 있는 문서(`names.<millis>.bad`)다. 무엇에 이름이 있었는지 몰라 줄이지 않는다.
    fn names_lost(&self, id: &str) -> bool {
        fs::read_dir(self.versions_dir(id)).into_iter().flatten().flatten().any(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            file.starts_with("names.") && file.ends_with(".bad")
        })
    }

    fn mark_names_lost(&self, id: &str) {
        // 이미 표시가 있으면 그대로 둔다(치워 둔 원래 내용을 덮지 않는다).
        if self.names_lost(id) {
            return;
        }
        let dir = self.versions_dir(id);
        let mark = dir.join(format!("names.{}.bad", now_nanos()));
        if let Err(e) = fs::create_dir_all(&dir).and_then(|()| fs::write(mark, b"")) {
            crate::log_dw(&format!("store names mark failed os={:?}", e.raw_os_error()));
        }
    }

    fn save_names(&self, id: &str, names: &BTreeMap<String, String>) -> StoreResult<()> {
        let dir = self.versions_dir(id);
        fs::create_dir_all(&dir).map_err(write_failed("version_dir"))?;
        let json = serde_json::to_vec_pretty(names).map_err(|_| err("io"))?;
        write_atomic(&dir.join("names.json"), &json)
    }

    /// `versions/<id>/<millis>-<source>.<ext>`를 더하고 보관 규칙대로 줄인다.
    pub(super) fn write_version(&self, record: &DocRecord, bytes: &[u8], source: &str) -> StoreResult<PathBuf> {
        self.write_version_keeping(record, bytes, source, &[])
    }

    pub(super) fn write_version_keeping(
        &self,
        record: &DocRecord,
        bytes: &[u8],
        source: &str,
        keep: &[&str],
    ) -> StoreResult<PathBuf> {
        let dir = self.versions_dir(&record.id);
        fs::create_dir_all(&dir).map_err(write_failed("version_dir"))?;
        let ext = Some(content_extension(&record.name, bytes))
            .filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".into());
        // 열 때의 스냅샷은 가장 새 버전과 같으면 더하지 않는다(켤 때마다 같은 것이 쌓이지 않게).
        if source == "open" {
            if let Some(newest) = self.list_versions(&record.id).first() {
                if self.same_content(&dir.join(&newest.file), newest.size, bytes) {
                    return Ok(dir.join(&newest.file));
                }
            }
        }
        // 시계가 뒤로 가도 새 버전이 가장 새 것이 되게 한다.
        let newest = self.list_versions(&record.id).first().map_or(0, |v| v.millis);
        let millis = now_millis().max(newest);
        let mut name = format!("{millis}-{source}.{ext}");
        let taken: HashSet<(u64, u32)> = self.list_versions(&record.id).iter().map(|v| (v.millis, v.seq)).collect();
        // 같은 밀리초에 여러 버전이 몰리면 순서 번호를 더해 겹치지 않게 한다.
        let mut seq = 0u32;
        while taken.contains(&(millis, seq)) {
            seq += 1;
            name = format!("{millis}-{seq}-{source}.{ext}");
        }
        let path = dir.join(&name);
        write_atomic(&path, bytes)?;
        let mut kept = keep.to_vec();
        kept.push(&name);
        self.thin(&record.id, &kept);
        Ok(path)
    }

    fn same_content(&self, file: &Path, size: u64, bytes: &[u8]) -> bool {
        size == bytes.len() as u64 && fs::read(file).is_ok_and(|held| held == bytes)
    }

    /// 보관 규칙. `keep`의 파일은 버리지 않는다.
    pub(super) fn thin(&self, id: &str, keep: &[&str]) {
        // 이름을 읽지 못하면 아무것도 지우지 않는다.
        let Ok(names) = self.names(id) else { return };
        if self.names_lost(id) {
            return;
        }
        let mut days = HashSet::new();
        let unnamed = self.list_versions(id).into_iter().filter(|v| !names.contains_key(&v.file));
        // 새 것부터라 날마다 처음 만나는 것이 그날의 마지막이다.
        for (i, v) in unnamed.enumerate() {
            if i < KEEP_LATEST || keep.contains(&v.file.as_str()) {
                continue;
            }
            if !days.insert(day_of(v.millis)) {
                let _ = fs::remove_file(self.versions_dir(id).join(&v.file));
            }
        }
    }

    // ── 목록 ────────────────────────────────────────────────
    pub(super) fn original_files(&self, path: &str) -> Vec<(String, u64, u64)> {
        fs::read_dir(self.originals_dir(path))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let file = e.file_name().to_string_lossy().into_owned();
                let at = parse_original_name(&file)?;
                Some((file, at, e.metadata().map(|m| m.len()).unwrap_or(0)))
            })
            .collect()
    }

    /// 원본과 내용이 같은 열기 스냅샷들.
    fn twins(&self, record: &DocRecord, original: &str, size: u64, versions: &[Version]) -> Vec<String> {
        let Some(hash) = original.split_once('-').and_then(|(_, r)| r.split_once('.')).map(|(h, _)| h) else {
            return Vec::new();
        };
        let dir = self.versions_dir(&record.id);
        versions
            .iter()
            .filter(|v| v.kind == "open" && v.size == size)
            .filter(|v| fs::read(dir.join(&v.file)).is_ok_and(|b| stable_hash(&b) == hash))
            .map(|v| v.file.clone())
            .collect()
    }

    /// 열린 문서의 버전과 받은 원본을 한 목록으로(새 것부터).
    pub fn history(&self, id: &str) -> StoreResult<Vec<Entry>> {
        let record = self.doc_record(id)?;
        let versions = self.list_versions(&record.id);
        // 목록은 이름을 못 읽어도 보여 준다.
        let names = self.names(&record.id).unwrap_or_default();
        let format = extension_of(&record.name);
        let entry = |key: String, at, kind: &str, name: Option<String>, size, file: &str| Entry {
            same_format: extension_of(file) == format,
            id: key,
            at,
            kind: kind.to_string(),
            name,
            size,
        };
        let mut hidden = HashSet::new();
        let mut out = Vec::new();
        for (file, kept_at, size) in self.original_files(&record.path) {
            let twins = self.twins(&record, &file, size, &versions);
            // 받은 때는 가장 이른 열기 스냅샷의 때다.
            let at = versions.iter().filter(|v| twins.contains(&v.file)).map(|v| v.millis).fold(kept_at, u64::min);
            let key = format!("{ORIGINAL}{file}");
            let name = names.get(&key).or_else(|| twins.iter().find_map(|t| names.get(t))).cloned();
            let held: u64 = versions.iter().filter(|v| twins.contains(&v.file)).map(|v| v.size).sum();
            out.push(entry(key, at, "original", name, size + held, &file));
            hidden.extend(twins);
        }
        for v in &versions {
            if !hidden.contains(&v.file) {
                out.push(entry(v.file.clone(), v.millis, &v.kind, names.get(&v.file).cloned(), v.size, &v.file));
            }
        }
        out.sort_by_key(|e| std::cmp::Reverse(e.at));
        Ok(out)
    }

    fn entry_file(&self, record: &DocRecord, entry: &str) -> StoreResult<PathBuf> {
        let path = match entry.strip_prefix(ORIGINAL) {
            Some(file) if parse_original_name(file).is_some() => self.originals_dir(&record.path).join(file),
            None if parse_version_name(entry).is_some() => self.versions_dir(&record.id).join(entry),
            _ => return Err(err("not_found")),
        };
        path.is_file().then_some(path).ok_or_else(|| err("not_found"))
    }

    pub fn entry_read(&self, id: &str, entry: &str) -> StoreResult<Vec<u8>> {
        fs::read(self.entry_file(&self.doc_record(id)?, entry)?).map_err(|_| err("io"))
    }

    /// 버전을 고른 자리에 사본으로 쓴다. 그 자리에 받은 파일이 있으면 그것도 먼저 보관한다.
    pub fn entry_save(&self, id: &str, entry: &str, new_path: &str) -> StoreResult<()> {
        let target = Path::new(new_path);
        if !target.is_absolute() {
            return Err(err("not_absolute"));
        }
        let bytes = self.entry_read(id, entry)?;
        if let Ok(real) = real_path(target) {
            // 열어 둔 지금 파일은 덮어쓰지 않는다(그 길은 되돌리기다).
            if real.to_string_lossy() == self.doc_record(id)?.path.as_str() {
                return Err(err("same_file"));
            }
            self.keep_original(&real.to_string_lossy())?;
        }
        let tmp = self.write_temp(target, &bytes)?;
        promote(&tmp, target).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    // ── 이름 ────────────────────────────────────────────────
    /// 버전에 이름을 붙인다. 빈 이름은 뗀다.
    pub fn set_name(&self, id: &str, entry: &str, name: &str) -> StoreResult<()> {
        let record = self.doc_record(id)?;
        self.entry_file(&record, entry)?;
        let mut names = self.names(&record.id)?;
        let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
        if name.is_empty() {
            names.remove(entry);
        } else {
            names.insert(entry.to_string(), name);
        }
        self.save_names(&record.id, &names)
    }

    /// 지금 문서(`current`가 없으면 파일 내용)에 이름을 붙인다. 문서 파일은 쓰지 않는다.
    pub fn name_current(&self, id: &str, current: Option<&[u8]>, name: &str) -> StoreResult<()> {
        if name.trim().is_empty() {
            return Err(err("bad_name"));
        }
        let record = self.doc_record(id)?;
        // 이름을 적지 못할 버전은 만들지 않는다.
        self.names(&record.id)?;
        let bytes = self.current_bytes(&record, current)?;
        let same = self.list_versions(&record.id).into_iter().next().filter(|v| {
            self.same_content(&self.versions_dir(&record.id).join(&v.file), v.size, &bytes)
        });
        let file = match same {
            Some(v) => v.file,
            None => file_name_of(&self.write_version(&record, &bytes, "named")?),
        };
        self.set_name(id, &file, name)
    }

    fn current_bytes(&self, record: &DocRecord, current: Option<&[u8]>) -> StoreResult<Vec<u8>> {
        match current {
            Some(bytes) => Ok(bytes.to_vec()),
            None => {
                let path = Path::new(&record.path);
                fs::read(path).map_err(|e| unreadable(path, e))
            }
        }
    }

    /// 비교할 두 내용(그 버전, 지금 문서)과 문서 형식. 밖에서 바뀜 판정의 기준은 건드리지 않는다.
    pub fn compare_pair(&self, id: &str, entry: &str, current: Option<&[u8]>) -> StoreResult<(Vec<u8>, Vec<u8>, String)> {
        let record = self.doc_record(id)?;
        let new = self.current_bytes(&record, current)?;
        Ok((self.entry_read(id, entry)?, new, record.kind))
    }

    // ── 되돌리기 ────────────────────────────────────────────
    /// 지금 내용을 `before_restore`로 남기고 `entry`의 내용을 저장한다. 남기지 못하면 아무것도
    /// 쓰지 않는다. 남긴 버전의 id를 돌려준다(그것으로 되돌리면 취소다).
    pub fn restore(&self, id: &str, entry: &str, current: Option<&[u8]>) -> StoreResult<String> {
        let record = self.doc_record(id)?;
        let source = self.entry_file(&record, entry)?;
        if extension_of(&file_name_of(&source)) != extension_of(&record.name) {
            return Err(err("format_mismatch"));
        }
        let bytes = fs::read(&source).map_err(|_| err("io"))?;
        self.verify(id, Path::new(&record.path), false)?;
        let now = self.current_bytes(&record, current)?;
        let before = file_name_of(&self.write_version_keeping(&record, &now, "before_restore", &[entry])?);
        self.save_keeping(id, &bytes, "restore", &[before.as_str(), entry])?;
        Ok(before)
    }

    // ── 지우기 ──────────────────────────────────────────────
    /// 사람이 고른 줄을 지운다. 원본을 지우면 감췄던 같은 내용의 스냅샷도 함께 지운다.
    pub fn delete_entries(&self, id: &str, entries: &[String]) -> StoreResult<()> {
        let record = self.doc_record(id)?;
        let versions = self.list_versions(&record.id);
        // 아무것도 지우기 전에 읽는다.
        let mut names = self.names(&record.id)?;
        for entry in entries {
            let path = self.entry_file(&record, entry)?;
            if let Some(file) = entry.strip_prefix(ORIGINAL) {
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                for twin in self.twins(&record, file, size, &versions) {
                    let _ = fs::remove_file(self.versions_dir(&record.id).join(&twin));
                    names.remove(&twin);
                }
            }
            fs::remove_file(&path).map_err(|_| err("io"))?;
            names.remove(entry);
        }
        self.save_names(&record.id, &names)
    }

    // ── 다른 이름으로 저장 ──────────────────────────────────
    /// `from`의 이력을 `to`가 이어 가게 한다. `from`에는 `skip`(방금 새 자리에 쓴 버전)을 뺀 사본이
    /// 남고, `to`에 있던 이력은 합친다. 실패해도 저장은 이미 끝났으므로 적기만 한다.
    pub(super) fn carry_history(&self, id: &str, from: &str, to: &str, skip: &str) {
        if from == to {
            return;
        }
        let _guard = self.index_lock.lock().unwrap();
        // 색인을 못 읽으면 색인은 그대로 둔다(부분만 담긴 것으로 덮어쓰지 않는다).
        if let Ok(mut index) = self.load_index() {
            let copy = new_id();
            if let Err(e) = self.link_history(id, &copy, skip) {
                crate::log_dw(&format!("store history copy failed: {e}"));
            }
            index.insert(from.to_string(), copy);
            if let Some(other) = index.get(to).filter(|other| *other != id && valid_id(other)).cloned() {
                if let Err(e) = self.link_history(&other, id, "") {
                    crate::log_dw(&format!("store history merge failed: {e}"));
                }
            }
            index.insert(to.to_string(), id.to_string());
            self.save_index(&index);
        }
        if let Err(e) = self.link_originals(from, to) {
            crate::log_dw(&format!("store originals carry failed os={:?}", e.raw_os_error()));
        }
    }

    fn link_history(&self, from: &str, to: &str, skip: &str) -> std::io::Result<()> {
        let versions = self.list_versions(from);
        // 깨진 이름 파일은 여기서 치워지므로 names_lost보다 먼저 읽는다.
        let read = (self.names(from), self.names(to));
        let lost = self.names_lost(from);
        if versions.is_empty() && !lost && matches!(&read.0, Ok(names) if names.is_empty()) {
            return Ok(());
        }
        let dir = self.versions_dir(to);
        fs::create_dir_all(&dir)?;
        // 파일은 이름을 못 읽어도 옮긴다. 그때 받는 쪽은 줄이지 않게 표시한다.
        for v in versions.iter().filter(|v| v.file != skip) {
            let target = dir.join(&v.file);
            if !target.exists() {
                link_or_copy(&self.versions_dir(from).join(&v.file), &target)?;
            }
        }
        if lost {
            self.mark_names_lost(to);
        }
        let (Ok(from_names), Ok(mut names)) = read else {
            self.mark_names_lost(to);
            return Err(std::io::Error::other("names_unreadable"));
        };
        for (key, name) in from_names {
            if key != skip {
                names.entry(key).or_insert(name);
            }
        }
        if !names.is_empty() {
            self.save_names(to, &names).map_err(|e| {
                self.mark_names_lost(to);
                std::io::Error::other(e.0)
            })?;
        }
        Ok(())
    }

    fn link_originals(&self, from: &str, to: &str) -> std::io::Result<()> {
        let files = self.original_files(from);
        if files.is_empty() {
            return Ok(());
        }
        let dir = self.originals_dir(to);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("path.txt"), to)?;
        for (file, ..) in files {
            if !dir.join(&file).exists() {
                link_or_copy(&self.originals_dir(from).join(&file), &dir.join(&file))?;
            }
        }
        self.carry_relock_answer(from, to)?;
        Ok(())
    }
}

/// 깨진 색인에서 읽히는 `"경로": "id"` 줄만 건진다(우리는 한 줄에 하나씩 적는다).
fn recover_index(bytes: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_end_matches(',');
            serde_json::from_str::<BTreeMap<String, String>>(&format!("{{{line}}}")).ok()
        })
        .flatten()
        .filter(|(_, id)| valid_id(id))
        .collect()
}

fn file_name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;

    fn setup(tag: &str) -> (Store, PathBuf, PathBuf, DocRecord) {
        let root = std::env::temp_dir().join(format!("dw-history-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let store = Store::new(root);
        let doc = work.join("doc.hwpx");
        fs::write(&doc, b"received").unwrap();
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        store.read(&rec.id).unwrap();
        (store, work, doc, rec)
    }

    fn contents(store: &Store, id: &str) -> Vec<Vec<u8>> {
        store.history(id).unwrap().iter().map(|e| store.entry_read(id, &e.id).unwrap()).collect()
    }

    fn kinds(store: &Store, id: &str) -> Vec<String> {
        store.history(id).unwrap().into_iter().map(|e| e.kind).collect()
    }

    #[test]
    fn older_than_the_latest_thirty_keeps_one_a_day_and_every_named_one() {
        let (store, _work, _doc, rec) = setup("retention");
        let dir = store.versions_dir(&rec.id);
        // 정오 무렵에 잡아 시간대와 상관없이 하루의 것이 한 날에 든다.
        let noon = Local.with_ymd_and_hms(2026, 3, 10, 12, 0, 0).unwrap().timestamp_millis() as u64;
        for day in 0..3 {
            for i in 0..4 {
                fs::write(dir.join(format!("{}-save.hwpx", noon + day * DAY + i)), b"old").unwrap();
            }
        }
        let named = format!("{}-save.hwpx", noon + 1);
        store.set_name(&rec.id, &named, "보낸 판").unwrap();
        for i in 0..KEEP_LATEST {
            fs::write(dir.join(format!("{}-ai.hwpx", noon + 10 * DAY + i as u64)), b"new").unwrap();
        }
        store.thin(&rec.id, &[]);
        let left: Vec<String> = store.history(&rec.id).unwrap().into_iter().map(|e| e.id).collect();
        // 최근 30개: 방금 연 스냅샷(지금 시각) + ai 29개. 남은 ai 하나는 그날의 것으로 남는다.
        assert_eq!(left.iter().filter(|f| f.ends_with("-ai.hwpx")).count(), KEEP_LATEST);
        let old: Vec<&String> = left.iter().filter(|f| f.ends_with("-save.hwpx")).collect();
        let want = [2 * DAY + 3, DAY + 3, 3, 1].map(|d| format!("{}-save.hwpx", noon + d));
        assert_eq!(old, want.iter().collect::<Vec<_>>());
    }

    #[test]
    fn names_survive_a_restart_and_the_recent_list() {
        let (store, _work, doc, rec) = setup("names");
        store.save(&rec.id, b"sent", "save").unwrap();
        let sent = store.history(&rec.id).unwrap()[0].id.clone();
        store.set_name(&rec.id, &sent, "  거래처 보낸 판 ").unwrap();
        // 저장하지 않은 내용에 이름을 붙여도 파일은 그대로다.
        store.name_current(&rec.id, Some(b"unsaved"), "검토용").unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"sent");
        assert_eq!(store.history(&rec.id).unwrap()[0].kind, "named");
        store.recent_remove(&rec.id).unwrap();

        let again = Store::new(store.root().to_path_buf());
        let rec2 = again.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec2.id, rec.id, "최근 목록에서 빠져도 이력을 잇는다");
        let named: Vec<String> = again.history(&rec2.id).unwrap().into_iter().filter_map(|e| e.name).collect();
        assert_eq!(named, ["검토용", "거래처 보낸 판"]);
        again.set_name(&rec2.id, &sent, "").unwrap();
        assert_eq!(again.history(&rec2.id).unwrap().iter().filter(|e| e.name.is_some()).count(), 1);
        assert!(again.set_name(&rec2.id, "../x", "a").is_err());
        assert_eq!(again.name_current(&rec2.id, None, " ").unwrap_err().0, "bad_name");
    }

    #[test]
    fn an_older_build_hands_its_folders_to_the_index() {
        let root = std::env::temp_dir().join(format!("dw-history-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("versions/abc123")).unwrap();
        let doc = root.join("old.hwp");
        fs::write(&doc, b"now").unwrap();
        let path = real_path(&doc).unwrap().to_string_lossy().into_owned();
        let recent = serde_json::json!([{ "id": "abc123", "path": path, "name": "old.hwp", "kind": "hwp", "openedAt": 1, "savedAt": null }]);
        fs::write(root.join("recent.json"), recent.to_string()).unwrap();
        fs::write(root.join("versions/abc123/1000-save.hwp"), b"past").unwrap();

        let store = Store::new(root.clone());
        let rec = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_eq!(rec.id, "abc123");
        assert!(contents(&store, &rec.id).contains(&b"past".to_vec()));
        assert!(root.join("docs.json").is_file());
    }

    #[test]
    fn the_original_and_its_open_snapshot_appear_once() {
        let (store, _work, _doc, rec) = setup("once");
        assert_eq!(kinds(&store, &rec.id), ["open"]);
        store.save(&rec.id, b"mine", "save").unwrap();
        assert_eq!(kinds(&store, &rec.id), ["save", "original"]);
        // 원본을 지우면 감췄던 스냅샷도 사라진다.
        let original = store.history(&rec.id).unwrap()[1].id.clone();
        store.delete_entries(&rec.id, &[original]).unwrap();
        assert_eq!(contents(&store, &rec.id), [b"mine".to_vec()]);
    }

    /// 오래된 이름 없는 버전을 잔뜩 둔다(이름을 읽을 수 있으면 대부분 지워질 것들). 가장 오래된
    /// 것의 파일 이름을 돌려준다.
    fn old_versions(store: &Store, id: &str) -> String {
        let noon = Local.with_ymd_and_hms(2026, 3, 10, 12, 0, 0).unwrap().timestamp_millis() as u64;
        for i in 0..(KEEP_LATEST as u64 + 5) {
            fs::write(store.versions_dir(id).join(format!("{}-save.hwpx", noon + i)), b"old").unwrap();
        }
        format!("{noon}-save.hwpx")
    }

    fn bad_names(store: &Store, id: &str) -> Vec<PathBuf> {
        fs::read_dir(store.versions_dir(id))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "bad"))
            .collect()
    }

    #[test]
    fn unreadable_names_delete_nothing_and_are_never_written_over() {
        let (store, _work, _doc, rec) = setup("names-unreadable");
        let named = old_versions(&store, &rec.id);
        store.set_name(&rec.id, &named, "보낸 판").unwrap();
        let dir = store.versions_dir(&rec.id);
        fs::rename(dir.join("names.json"), dir.join("held")).unwrap();
        fs::create_dir(dir.join("names.json")).unwrap();
        let before = store.list_versions(&rec.id).len();
        store.thin(&rec.id, &[]);
        assert_eq!(store.list_versions(&rec.id).len(), before);
        assert_eq!(store.history(&rec.id).unwrap().len(), before);
        assert_eq!(store.set_name(&rec.id, &named, "다른").unwrap_err().0, "names_unreadable");
        assert_eq!(store.name_current(&rec.id, Some(b"x"), "다른").unwrap_err().0, "names_unreadable");
        assert_eq!(store.delete_entries(&rec.id, std::slice::from_ref(&named)).unwrap_err().0, "names_unreadable");
        assert!(store.link_history(&rec.id, "copy", "").is_err());
        assert!(dir.join("names.json").is_dir(), "이름 파일을 쓰지 않았다");
        assert!(dir.join(&named).is_file());
        // 파일은 옮겨 갔고, 받은 쪽은 줄이지 않는다.
        assert_eq!(store.list_versions("copy").len(), before);
        store.thin("copy", &[]);
        assert_eq!(store.list_versions("copy").len(), before);

        fs::remove_dir(dir.join("names.json")).unwrap();
        fs::rename(dir.join("held"), dir.join("names.json")).unwrap();
        store.thin(&rec.id, &[]);
        assert!(dir.join(&named).is_file(), "다시 읽히면 이름 붙인 것은 남는다");
        assert!(store.list_versions(&rec.id).len() < before);
    }

    #[test]
    fn a_broken_names_file_is_set_aside_and_thinning_stays_off() {
        let (store, _work, _doc, rec) = setup("names-broken");
        let named = old_versions(&store, &rec.id);
        let dir = store.versions_dir(&rec.id);
        fs::write(dir.join("names.json"), b"{\"").unwrap();
        let before = store.list_versions(&rec.id).len();
        store.thin(&rec.id, &[]);
        assert_eq!(store.list_versions(&rec.id).len(), before);
        let aside = bad_names(&store, &rec.id);
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read(&aside[0]).unwrap(), b"{\"");
        // 새 이름은 붙일 수 있지만 그 문서는 더 줄이지 않는다.
        store.set_name(&rec.id, &named, "보낸 판").unwrap();
        store.write_version(&rec, b"newer", "save").unwrap();
        assert_eq!(store.list_versions(&rec.id).len(), before + 1);
    }

    #[test]
    fn an_unreadable_index_is_never_written_over() {
        let (store, work, doc, rec) = setup("index-unreadable");
        let root = store.root().to_path_buf();
        // 최근 목록에 없고 색인에만 있는 문서.
        let mut index = store.load_index().unwrap();
        index.insert("/gone/from/recent.hwpx".into(), "abc0099".into());
        store.save_index(&index);
        fs::rename(root.join("docs.json"), root.join("held")).unwrap();
        fs::create_dir(root.join("docs.json")).unwrap();

        let again = Store::new(root.clone());
        assert_eq!(again.open_path(doc.to_str().unwrap()).unwrap().id, rec.id, "최근 목록의 id");
        let fresh = work.join("fresh.hwpx");
        fs::write(&fresh, b"fresh").unwrap();
        let opened = again.open_path(fresh.to_str().unwrap()).unwrap();
        again.read(&opened.id).unwrap();
        again.save_as(&opened.id, work.join("moved.hwpx").to_str().unwrap(), b"moved", "save").unwrap();
        assert!(root.join("docs.json").is_dir());

        fs::remove_dir(root.join("docs.json")).unwrap();
        fs::rename(root.join("held"), root.join("docs.json")).unwrap();
        assert_eq!(again.load_index().unwrap(), index);
    }

    #[test]
    fn a_broken_index_is_set_aside_and_its_readable_lines_kept() {
        let (store, _work, _doc, rec) = setup("index-broken");
        let root = store.root().to_path_buf();
        let broken = "{\n  \"/gone/from/recent.hwpx\": \"abc0099\",\n  \"/half/written";
        fs::write(root.join("docs.json"), broken).unwrap();
        let index = store.load_index().unwrap();
        assert_eq!(index.get("/gone/from/recent.hwpx").map(String::as_str), Some("abc0099"));
        assert_eq!(index.get(&rec.path), Some(&rec.id));
        assert_eq!(store.load_index().unwrap(), index, "건진 것은 새 색인에 적었다");
        let aside: Vec<PathBuf> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "bad"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(fs::read_to_string(&aside[0]).unwrap(), broken);
    }

    #[test]
    fn a_comparison_reads_the_version_and_the_current_content_without_moving_the_baseline() {
        let (store, _work, doc, rec) = setup("compare");
        let first = store.history(&rec.id).unwrap()[0].id.clone();
        fs::write(&doc, b"changed outside").unwrap();
        let (old, new, kind) = store.compare_pair(&rec.id, &first, None).unwrap();
        assert_eq!((old.as_slice(), new.as_slice(), kind.as_str()), (&b"received"[..], &b"changed outside"[..], "hwpx"));
        // 비교가 파일을 읽어도 "밖에서 바뀜"은 그대로 잡힌다.
        assert_eq!(store.save(&rec.id, b"mine", "save").unwrap_err().0, "changed");
        assert_eq!(store.compare_pair(&rec.id, &first, Some(b"unsaved")).unwrap().1, b"unsaved");
    }

    #[test]
    fn going_back_keeps_the_current_content_and_can_be_undone() {
        let (store, _work, doc, rec) = setup("restore");
        store.save(&rec.id, b"first", "save").unwrap();
        let first = store.history(&rec.id).unwrap()[0].id.clone();
        store.save(&rec.id, b"second", "save").unwrap();

        let before = store.restore(&rec.id, &first, Some(b"unsaved work")).unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"first");
        assert_eq!(kinds(&store, &rec.id)[..2], ["restore", "before_restore"]);
        assert_eq!(store.entry_read(&rec.id, &before).unwrap(), b"unsaved work");

        store.restore(&rec.id, &before, None).unwrap();
        assert_eq!(fs::read(&doc).unwrap(), b"unsaved work");

        // 밖에서 바뀌었으면 쓰지 않는다.
        fs::write(&doc, b"theirs").unwrap();
        assert_eq!(store.restore(&rec.id, &first, None).unwrap_err().0, "changed");
        assert_eq!(fs::read(&doc).unwrap(), b"theirs");
    }

    #[test]
    fn nothing_is_written_when_the_current_content_cannot_be_kept() {
        let (store, _work, doc, rec) = setup("no-before");
        store.save(&rec.id, b"first", "save").unwrap();
        let original = store.history(&rec.id).unwrap()[1].id.clone();
        let dir = store.versions_dir(&rec.id);
        fs::remove_dir_all(&dir).unwrap();
        fs::write(&dir, b"a file where the folder should be").unwrap();
        assert!(store.restore(&rec.id, &original, Some(b"unsaved")).is_err());
        assert_eq!(fs::read(&doc).unwrap(), b"first");
    }

    #[test]
    fn save_as_takes_the_history_along_and_leaves_a_copy_behind() {
        let (store, work, doc, rec) = setup("save-as");
        store.save(&rec.id, b"first", "save").unwrap();
        let first = store.history(&rec.id).unwrap()[0].id.clone();
        store.set_name(&rec.id, &first, "판 1").unwrap();
        let target = work.join("copy.hwpx");
        store.save_as(&rec.id, target.to_str().unwrap(), b"second", "save").unwrap();

        let all = contents(&store, &rec.id);
        assert_eq!(all, [b"second".to_vec(), b"first".to_vec(), b"received".to_vec()]);
        let old = store.open_path(doc.to_str().unwrap()).unwrap();
        assert_ne!(old.id, rec.id);
        assert_eq!(contents(&store, &old.id), [b"first".to_vec(), b"received".to_vec()]);
        assert!(store.history(&old.id).unwrap().iter().any(|e| e.name.as_deref() == Some("판 1")));
        // 한쪽에서 지워도 다른 쪽은 남는다.
        store.delete_entries(&old.id, std::slice::from_ref(&first)).unwrap();
        assert_eq!(store.entry_read(&rec.id, &first).unwrap(), b"first");

        let out = work.join("saved-copy.hwpx");
        store.entry_save(&rec.id, &first, out.to_str().unwrap()).unwrap();
        assert_eq!(fs::read(&out).unwrap(), b"first");
        assert_eq!(store.entry_save(&rec.id, &first, target.to_str().unwrap()).unwrap_err().0, "same_file");

        // 다른 형식으로는 되돌리지 않는다.
        let hwp = work.join("other.hwp");
        store.save_as(&rec.id, hwp.to_str().unwrap(), b"hwp", "save").unwrap();
        assert_eq!(store.restore(&rec.id, &first, None).unwrap_err().0, "format_mismatch");
        assert!(!store.history(&rec.id).unwrap().iter().find(|e| e.id == first).unwrap().same_format);
    }
}
