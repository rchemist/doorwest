//! 저장하지 않은 작업의 임시 보관본.
//!
//! `<데이터 뿌리>/drafts/<보관본 id>/`에 내용(`bytes-*.bin`)과 설명(`meta.json`)을 둔다. 내용을 먼저,
//! 설명을 나중에 각각 임시 파일 → fsync → 이름 바꾸기로 쓴다. 설명이 가리키는 내용 파일은 새 설명이
//! 자리 잡은 뒤에야 지우므로, 쓰다가 죽어도 앞선 보관본이 온전히 남는다.
//!
//! 앱을 켤 때 남아 있던 것만 "저장하지 못한 문서"로 보인다. 지우는 것은 화면이 정한다
//! (저장됨·저장 안 함·버리기). 개수나 나이로는 지우지 않는다.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager};

use crate::store::{
    content_hash, now_millis, now_nanos, promote, unreadable, valid_id, write_failed, StoreError, StoreResult,
};
use crate::AppState;

const META: &str = "meta.json";

/// 고친 것의 바탕인 파일의 모습.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Base {
    pub size: u64,
    pub hash: String,
}

impl Base {
    pub fn new(size: u64, hash: u64) -> Base {
        Base { size, hash: format!("{hash:016x}") }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    /// 문서의 파일 경로. 저장한 적 없는 문서는 빈 글.
    pub path: String,
    pub name: String,
    pub kind: String,
    pub saved_at: u64,
    pub base: Option<Base>,
    /// 내용 파일 이름과 크기.
    pub file: String,
    pub size: u64,
    /// 옛 편집기 자동 저장에서 옮겨 온 것이면 그 행의 id.
    #[serde(default)]
    pub legacy: Option<String>,
}

/// 새로 쓰는 보관본의 설명.
pub struct Draft<'a> {
    pub path: &'a str,
    pub name: &'a str,
    pub kind: &'a str,
    pub saved_at: u64,
    pub base: Option<Base>,
    pub legacy: Option<&'a str>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub path: String,
    pub name: String,
    pub kind: String,
    pub saved_at: u64,
    /// `same`(바탕 그대로)·`changed`·`gone`·`unavailable`·`unsaved`(저장한 적 없음).
    pub state: &'static str,
}

type Writer = dyn Fn(&mut File, &[u8]) -> std::io::Result<()> + Send + Sync;

pub struct Drafts {
    root: PathBuf,
    /// 화면에 보일 것: 앱을 켤 때 있던 것과 탭을 닫고도 남긴 것. 열려 있는 탭의 것은 없다.
    leftover: Mutex<HashSet<String>>,
    /// 한 번에 하나씩 쓰고 지운다.
    lock: Mutex<()>,
    writer: Box<Writer>,
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl Drafts {
    pub fn new(data_root: &Path) -> Drafts {
        Drafts::with_writer(data_root, Box::new(|f, bytes| f.write_all(bytes).and_then(|()| f.sync_all())))
    }

    fn with_writer(data_root: &Path, writer: Box<Writer>) -> Drafts {
        let root = data_root.join("drafts");
        let leftover = fs::read_dir(&root)
            .map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| valid_id(n)).collect())
            .unwrap_or_default();
        Drafts { root, leftover: Mutex::new(leftover), lock: Mutex::new(()), writer }
    }

    fn dir(&self, id: &str) -> StoreResult<PathBuf> {
        if !valid_id(id) {
            return Err(StoreError("not_found"));
        }
        Ok(self.root.join(id))
    }

    fn meta(dir: &Path) -> Option<Meta> {
        let meta: Meta = serde_json::from_slice(&fs::read(dir.join(META)).ok()?).ok()?;
        // 내용 파일 이름은 우리가 지은 것만 받는다.
        let plain = meta.file.starts_with("bytes-") && !meta.file.contains(['/', '\\']);
        let whole = plain && fs::metadata(dir.join(&meta.file)).is_ok_and(|m| m.len() == meta.size);
        whole.then_some(meta)
    }

    fn place(&self, dir: &Path, name: &str, bytes: &[u8]) -> StoreResult<()> {
        let tmp = dir.join(format!(".{}.dwtmp", now_nanos()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp).map_err(write_failed("draft_create"))?;
        if let Err(e) = (self.writer)(&mut file, bytes) {
            let _ = fs::remove_file(&tmp);
            return Err(write_failed("draft_write")(e));
        }
        drop(file);
        promote(&tmp, &dir.join(name)).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    /// 옛 자동 저장을 옮긴다. 이미 있는 보관본(되살려 고쳤을 수 있다)은 덮지 않는다.
    pub fn import(&self, id: &str, draft: Draft, bytes: &[u8]) -> StoreResult<()> {
        if Drafts::meta(&self.dir(id)?).is_some() {
            return Ok(());
        }
        self.write(id, draft, bytes)?;
        self.release(id);
        Ok(())
    }

    pub fn write(&self, id: &str, draft: Draft, bytes: &[u8]) -> StoreResult<()> {
        let _guard = self.lock.lock().unwrap();
        let dir = self.dir(id)?;
        private_dir(&self.root).and_then(|()| private_dir(&dir)).map_err(write_failed("draft_dir"))?;
        let before = Drafts::meta(&dir);
        let meta = Meta {
            path: draft.path.into(),
            name: draft.name.into(),
            kind: draft.kind.into(),
            saved_at: draft.saved_at,
            base: draft.base,
            file: format!("bytes-{}.bin", now_nanos()),
            size: bytes.len() as u64,
            legacy: draft.legacy.map(String::from).or_else(|| before.and_then(|m| m.legacy)),
        };
        self.place(&dir, &meta.file, bytes)?;
        let json = serde_json::to_vec(&meta).map_err(|_| StoreError("io"))?;
        if let Err(e) = self.place(&dir, META, &json) {
            let _ = fs::remove_file(dir.join(&meta.file));
            return Err(e);
        }
        // 앞선 내용 파일과 끊긴 임시 파일을 치운다.
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name != META && name != meta.file.as_str() {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    fn state(meta: &Meta) -> &'static str {
        if meta.path.is_empty() {
            return "unsaved";
        }
        let path = Path::new(&meta.path);
        match fs::read(path) {
            Ok(bytes) => {
                let now = Base::new(bytes.len() as u64, content_hash(&bytes));
                if meta.base.as_ref() == Some(&now) { "same" } else { "changed" }
            }
            Err(e) => unreadable(path, e).0,
        }
    }

    /// 새 것부터.
    pub fn list(&self) -> Vec<Listed> {
        let ids: Vec<String> = self.leftover.lock().unwrap().iter().cloned().collect();
        let mut out: Vec<Listed> = ids
            .into_iter()
            .filter_map(|id| {
                let meta = Drafts::meta(&self.root.join(&id))?;
                let state = Drafts::state(&meta);
                Some(Listed { id, path: meta.path, name: meta.name, kind: meta.kind, saved_at: meta.saved_at, state })
            })
            .collect();
        out.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then_with(|| a.id.cmp(&b.id)));
        out
    }

    pub fn read(&self, id: &str) -> StoreResult<Vec<u8>> {
        let dir = self.dir(id)?;
        let meta = Drafts::meta(&dir).ok_or(StoreError("not_found"))?;
        fs::read(dir.join(meta.file)).map_err(|_| StoreError("io"))
    }

    /// 탭이 이어받았다: 목록에서 뺀다(파일은 그대로).
    pub fn claim(&self, id: &str) {
        self.leftover.lock().unwrap().remove(id);
    }

    /// 탭을 닫고도 남긴다: 목록에 넣는다.
    pub fn release(&self, id: &str) {
        if self.dir(id).is_ok_and(|d| d.is_dir()) {
            self.leftover.lock().unwrap().insert(id.to_string());
        }
    }

    /// 지운다. 옛 자동 저장에서 온 것이면 그 행의 id를 돌려준다. 없는 것을 지우는 것은 성공이다.
    pub fn remove(&self, id: &str) -> StoreResult<Option<String>> {
        let _guard = self.lock.lock().unwrap();
        let dir = self.dir(id)?;
        let legacy = Drafts::meta(&dir).and_then(|m| m.legacy);
        // 설명부터 지워야 지우다 멈춰도 반쪽이 보이지 않는다.
        let gone = |r: std::io::Result<()>| match r {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(write_failed("draft_remove")(e)),
            _ => Ok(()),
        };
        gone(fs::remove_file(dir.join(META)))?;
        gone(fs::remove_dir_all(&dir))?;
        self.leftover.lock().unwrap().remove(id);
        Ok(legacy)
    }
}

// ── 명령 ────────────────────────────────────────────────
async fn run<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle) -> StoreResult<T> + Send + 'static,
) -> StoreResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app)).await.map_err(|_| StoreError("io"))?
}

fn decode(b64: &str) -> StoreResult<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| StoreError("io"))
}

/// 열린 탭의 지금 내용. `doc_id`가 연 파일이 아니면(새 문서) 경로 없이 적는다.
#[tauri::command]
pub async fn draft_write(
    app: AppHandle,
    id: String,
    doc_id: String,
    name: String,
    kind: String,
    b64: String,
) -> Result<(), StoreError> {
    run(app, move |app| {
        let (path, base) = app.state::<AppState>().store.draft_basis(&doc_id).unwrap_or_default();
        let base = base.map(|(size, hash)| Base::new(size, hash));
        let draft = Draft { path: &path, name: &name, kind: &kind, saved_at: now_millis(), base, legacy: None };
        app.state::<Drafts>().write(&id, draft, &decode(&b64)?)
    })
    .await
}

/// 옛 편집기의 자동 저장 한 행을 저장한 적 없는 문서로 옮긴다. 곧바로 목록에 보인다.
#[tauri::command]
pub async fn draft_import(
    app: AppHandle,
    id: String,
    name: String,
    kind: String,
    saved_at: u64,
    legacy: String,
    b64: String,
) -> Result<(), StoreError> {
    run(app, move |app| {
        let draft = Draft { path: "", name: &name, kind: &kind, saved_at, base: None, legacy: Some(&legacy) };
        app.state::<Drafts>().import(&id, draft, &decode(&b64)?)
    })
    .await
}

#[tauri::command]
pub async fn draft_list(app: AppHandle) -> Result<Vec<Listed>, StoreError> {
    run(app, |app| Ok(app.state::<Drafts>().list())).await
}

#[tauri::command]
pub async fn draft_read(app: AppHandle, id: String) -> Result<Response, StoreError> {
    run(app, move |app| app.state::<Drafts>().read(&id)).await.map(Response::new)
}

#[tauri::command]
pub async fn draft_claim(app: AppHandle, id: String) -> Result<(), StoreError> {
    run(app, move |app| {
        app.state::<Drafts>().claim(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn draft_release(app: AppHandle, id: String) -> Result<(), StoreError> {
    run(app, move |app| {
        app.state::<Drafts>().release(&id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn draft_remove(app: AppHandle, id: String) -> Result<Option<String>, StoreError> {
    run(app, move |app| app.state::<Drafts>().remove(&id)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn temp(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("dw-drafts-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("work")).unwrap();
        root
    }

    fn draft<'a>(path: &'a str, base: Option<Base>) -> Draft<'a> {
        Draft { path, name: "a.docx", kind: "docx", saved_at: 1, base, legacy: None }
    }

    fn base_of(bytes: &[u8]) -> Option<Base> {
        Some(Base::new(bytes.len() as u64, content_hash(bytes)))
    }

    #[test]
    fn leftover_is_only_what_was_there_at_start() {
        let root = temp("start");
        let first = Drafts::new(&root);
        first.write("aa", draft("", None), b"one").unwrap();
        assert!(first.list().is_empty(), "이번 실행에 쓴 것은 보이지 않는다");

        let next = Drafts::new(&root);
        assert_eq!(next.list()[0].state, "unsaved");
        assert_eq!(next.read("aa").unwrap(), b"one");
        next.claim("aa");
        assert!(next.list().is_empty());
        assert_eq!(next.read("aa").unwrap(), b"one", "이어받아도 파일은 남는다");
        next.release("aa");
        assert_eq!(next.list().len(), 1);
    }

    #[test]
    fn a_second_write_replaces_the_first() {
        let root = temp("replace");
        let drafts = Drafts::new(&root);
        drafts.write("aa", draft("", None), b"one").unwrap();
        drafts.write("aa", draft("", None), b"two!").unwrap();
        assert_eq!(drafts.read("aa").unwrap(), b"two!");
        assert_eq!(fs::read_dir(root.join("drafts/aa")).unwrap().count(), 2, "내용 하나와 설명 하나");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_drafts() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp("mode");
        Drafts::new(&root).write("aa", draft("", None), b"one").unwrap();
        let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(root.join("drafts")), 0o700);
        assert_eq!(mode(root.join("drafts/aa")), 0o700);
        for entry in fs::read_dir(root.join("drafts/aa")).unwrap() {
            assert_eq!(mode(entry.unwrap().path()), 0o600);
        }
    }

    #[test]
    fn a_full_disk_between_bytes_and_meta_keeps_the_previous_draft() {
        let root = temp("full");
        Drafts::new(&root).write("aa", draft("", None), b"old").unwrap();
        // 내용은 써지고 설명에서 공간이 모자란다.
        for failing in [0, 1] {
            let calls = Arc::new(AtomicUsize::new(0));
            let seen = calls.clone();
            let drafts = Drafts::with_writer(
                &root,
                Box::new(move |f, bytes| {
                    if seen.fetch_add(1, Ordering::SeqCst) == failing {
                        return Err(std::io::Error::from(ErrorKind::StorageFull));
                    }
                    f.write_all(bytes)
                }),
            );
            assert_eq!(drafts.write("aa", draft("", None), b"newer").unwrap_err().0, "disk_full");
            assert_eq!(drafts.read("aa").unwrap(), b"old");
        }
        assert_eq!(fs::read_dir(root.join("drafts/aa")).unwrap().count(), 2);
    }

    #[test]
    fn a_crash_after_the_bytes_leaves_the_previous_draft() {
        let root = temp("crash");
        Drafts::new(&root).write("aa", draft("", None), b"old").unwrap();
        fs::write(root.join("drafts/aa/bytes-999.bin"), b"half").unwrap();
        fs::write(root.join("drafts/aa/.5.dwtmp"), b"{").unwrap();
        // 첫 보관본을 쓰다 죽은 것은 보이지 않는다.
        fs::create_dir_all(root.join("drafts/bb")).unwrap();
        fs::write(root.join("drafts/bb/bytes-1.bin"), b"x").unwrap();
        let drafts = Drafts::new(&root);
        assert_eq!(drafts.list().len(), 1);
        assert_eq!(drafts.read("aa").unwrap(), b"old");
    }

    #[test]
    fn base_stamp_same_changed_gone() {
        let root = temp("base");
        let file = root.join("work/a.docx");
        fs::write(&file, b"on disk").unwrap();
        let path = file.to_str().unwrap().to_string();
        Drafts::new(&root).write("aa", draft(&path, base_of(b"on disk")), b"edited").unwrap();
        let state = || Drafts::new(&root).list()[0].state;
        assert_eq!(state(), "same");
        fs::write(&file, b"on disK").unwrap();
        assert_eq!(state(), "changed", "크기가 같아도 내용을 본다");
        fs::remove_file(&file).unwrap();
        assert_eq!(state(), "gone");
        fs::remove_dir_all(root.join("work")).unwrap();
        assert_eq!(state(), "unavailable");
        assert_eq!(fs::read_dir(root.join("drafts/aa")).unwrap().count(), 2);
    }

    #[test]
    fn importing_again_does_not_overwrite_newer_work() {
        let root = temp("import");
        let first = Drafts::new(&root);
        first.import("aa", draft("", None), b"old row").unwrap();
        assert_eq!(first.list().len(), 1, "옮긴 것은 곧바로 보인다");
        first.claim("aa");
        first.write("aa", draft("", None), b"edited after restoring").unwrap();
        first.import("aa", draft("", None), b"old row").unwrap();
        assert_eq!(first.read("aa").unwrap(), b"edited after restoring");
        assert!(first.list().is_empty(), "탭이 가진 것은 다시 내놓지 않는다");
    }

    #[test]
    fn discard_removes_and_returns_the_legacy_row() {
        let root = temp("discard");
        let drafts = Drafts::new(&root);
        let mut old = draft("", None);
        old.legacy = Some("row-1");
        drafts.write("aa", old, b"one").unwrap();
        // 이어받아 다시 써도 어느 행에서 왔는지는 남는다.
        drafts.write("aa", draft("", None), b"two").unwrap();
        assert_eq!(drafts.remove("aa").unwrap().as_deref(), Some("row-1"));
        assert_eq!(drafts.remove("aa").unwrap(), None);
        assert!(!root.join("drafts/aa").exists());
        assert!(Drafts::new(&root).list().is_empty());
        assert_eq!(drafts.remove("../x").unwrap_err().0, "not_found");
    }
}
