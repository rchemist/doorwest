//! 폴더 저장소. 문서 파일은 그대로 `docs/<id>/`에 두고, 어느 폴더에 속하는지는
//! 문서 메타(`DocMeta.folder`)에 적는다 — 옮기다 파일을 잃을 일이 없다. 폴더 목록은
//! `docs/folders.json` 한 파일로 남기고, 고치는 일은 모두 프로세스 전체 락 하나
//! 아래에서 읽고-고치고-쓴다(`write_atomic` 원자 쓰기). 이름 규칙(1~40자, 같은
//! 부모 아래 같은 이름 금지)과 순환 금지는 여기서 지키고, 어기면 웹에 `{kind}`
//! 오류를 돌려준다.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::{delete_doc_at, doc_dir, files_dir, new_id, now_ms, read_meta, valid_id, write_atomic, write_meta, DocMeta};

// ── 오류 ────────────────────────────────────────────────────

/// 폴더·썸네일 명령의 규칙 위반. 웹에는 `{kind}`로 나가고, 입출력이 망가졌을
/// 때만 사람이 읽을 `msg`가 덧붙는다.
#[derive(Serialize, Debug, Clone)]
pub(crate) struct StoreError {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    msg: Option<String>,
}

impl StoreError {
    pub(crate) fn new(kind: &'static str) -> Self {
        StoreError { kind, msg: None }
    }

    fn io_err(e: impl std::fmt::Display) -> Self {
        StoreError { kind: "io", msg: Some(e.to_string()) }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::io_err(e)
    }
}

pub(crate) type StoreResult<T> = Result<T, StoreError>;

// ── 저장 ────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Debug, Clone)]
pub(crate) struct Folder {
    pub(crate) id: String,
    pub(crate) name: String,
    /// 상위 폴더의 id. 없으면 맨 위다.
    pub(crate) parent: Option<String>,
    pub(crate) created_at: u64,
}

/// folders.json의 자리. 문서 폴더들과 나란히 둔다.
fn folders_path(base: &Path) -> PathBuf {
    base.join("docs").join("folders.json")
}

/// folders.json을 읽는다. 없거나 깨졌으면 빈 목록으로 본다 — 문서 메타에 남은
/// 폴더 id는 목록을 읽을 때 맨 위로 정리된다(`normalize_doc_folders`).
pub(crate) fn read_folders(base: &Path) -> Vec<Folder> {
    match fs::read(folders_path(base)) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            crate::log_s0(&format!("folders.json parse failed: {e}"));
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

/// folders.json을 고치는 모든 길이 지나가는 프로세스 전체 락.
static FOLDERS_LOCK: Mutex<()> = Mutex::new(());

/// 폴더 고치기는 락 하나 아래에서 읽고-고치고-쓴다. `f`가 규칙 위반으로 실패하면
/// 아무것도 쓰지 않는다.
fn mutate_folders<T>(base: &Path, f: impl FnOnce(&mut Vec<Folder>) -> StoreResult<T>) -> StoreResult<T> {
    let _lock = FOLDERS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut folders = read_folders(base);
    let out = f(&mut folders)?;
    let bytes = serde_json::to_vec(&folders).map_err(StoreError::io_err)?;
    // docs/는 문서를 받을 때 만들어지지만, 문서 하나 없이 폴더부터 만들 수도 있다.
    fs::create_dir_all(base.join("docs")).map_err(StoreError::from)?;
    write_atomic(&folders_path(base), &bytes)?;
    Ok(out)
}

/// 폴더 id가 실제로 있는지.
fn folder_exists(folders: &[Folder], id: &str) -> bool {
    folders.iter().any(|f| f.id == id)
}

/// 지금 저장된 폴더 id 집합. 문서 메타에 남은 폴더 id를 정리할 때 쓴다.
pub(crate) fn existing_folder_ids(base: &Path) -> HashSet<String> {
    read_folders(base).into_iter().map(|f| f.id).collect()
}

// ── 이름 규칙 ───────────────────────────────────────────────

/// 이름 규칙: 앞뒤 공백을 떼고 1~40자.
fn trimmed_name(name: &str) -> StoreResult<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(StoreError::new("name_empty"));
    }
    if n.chars().count() > 40 {
        return Err(StoreError::new("name_too_long"));
    }
    Ok(n.to_string())
}

/// 같은 부모 아래 같은 이름(대소문자 무시)이 이미 있는지. `exclude`는 검사에서
/// 빼는 폴더 id(이름 바꾸기가 자기 자신을 만나지 않게 한다).
fn name_taken(folders: &[Folder], parent: &Option<String>, name: &str, exclude: &[&str]) -> bool {
    let lower = name.to_lowercase();
    folders.iter().any(|f| {
        &f.parent == parent && !exclude.contains(&f.id.as_str()) && f.name.to_lowercase() == lower
    })
}

/// 옮기기·이름 바꾸기 뒤의 나무로, 같은 부모 아래 같은 이름(대소문자 무시)이
/// 없는지 본다.
fn check_unique_names(folders: &[Folder]) -> StoreResult<()> {
    let mut seen: HashMap<Option<&str>, HashSet<String>> = HashMap::new();
    for f in folders {
        let siblings = seen.entry(f.parent.as_deref()).or_default();
        if !siblings.insert(f.name.to_lowercase()) {
            return Err(StoreError::new("name_taken"));
        }
    }
    Ok(())
}

/// 나무에 순환이 없는지(모든 폴더의 조상을 따라 올라가면 맨 위에 닿는지).
/// 명령들이 순환을 만들지 않는지 확인하는 마지막 울타리다.
fn check_acyclic(folders: &[Folder]) -> StoreResult<()> {
    for f in folders {
        let mut cur = f.parent.clone();
        let mut steps = 0;
        while let Some(id) = cur {
            if id == f.id || steps > folders.len() {
                return Err(StoreError::new("cycle"));
            }
            steps += 1;
            cur = folders.iter().find(|p| p.id == id).and_then(|p| p.parent.clone());
        }
    }
    Ok(())
}

/// 새 폴더 id. 문서 id와 같은 규칙(16진수)이라 겹칠 일이 거의 없고, 그래도
/// 저장된 폴더와 겹치면 다시 뽑는다.
fn new_folder_id(folders: &[Folder]) -> String {
    loop {
        let id = new_id();
        if !folder_exists(folders, &id) {
            return id;
        }
    }
}

// ── 폴더 명령의 본체 ────────────────────────────────────────

pub(crate) fn create_folder_at(base: &Path, name: &str, parent: Option<String>) -> StoreResult<Folder> {
    let name = trimmed_name(name)?;
    mutate_folders(base, |folders| {
        if let Some(p) = &parent {
            if !folder_exists(folders, p) {
                return Err(StoreError::new("not_found"));
            }
        }
        if name_taken(folders, &parent, &name, &[]) {
            return Err(StoreError::new("name_taken"));
        }
        let folder = Folder { id: new_folder_id(folders), name, parent, created_at: now_ms() };
        folders.push(folder.clone());
        Ok(folder)
    })
}

pub(crate) fn rename_folder_at(base: &Path, id: &str, name: &str) -> StoreResult<Folder> {
    let name = trimmed_name(name)?;
    mutate_folders(base, |folders| {
        let pos = folders.iter().position(|f| f.id == id).ok_or_else(|| StoreError::new("not_found"))?;
        let parent = folders[pos].parent.clone();
        if name_taken(folders, &parent, &name, &[id]) {
            return Err(StoreError::new("name_taken"));
        }
        folders[pos].name = name;
        Ok(folders[pos].clone())
    })
}

/// 폴더 여러 개를 한 부모 아래로 옮긴다. parent가 None이면 맨 위. 자기 자신이나
/// 자기 하위로는 옮길 수 없고(cycle), 옮긴 뒤 같은 부모 아래 같은 이름이
/// 남으면 막는다(name_taken). 검사는 옮긴 뒤의 나무로 하고, 하나라도 어기면
/// 아무것도 쓰지 않는다.
pub(crate) fn move_folders_at(base: &Path, ids: &[String], parent: Option<String>) -> StoreResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    mutate_folders(base, |folders| {
        if let Some(p) = &parent {
            if !folder_exists(folders, p) {
                return Err(StoreError::new("not_found"));
            }
        }
        for id in ids {
            if !folder_exists(folders, id) {
                return Err(StoreError::new("not_found"));
            }
            // parent가 id 자신이거나 id의 하위면 순환이다. parent의 조상을 따라
            // 올라가 id에 닿으면 parent는 id의 하위다.
            if parent.as_deref() == Some(id.as_str()) {
                return Err(StoreError::new("cycle"));
            }
            let mut cur = parent.clone();
            while let Some(pid) = cur {
                if &pid == id {
                    return Err(StoreError::new("cycle"));
                }
                cur = folders.iter().find(|f| f.id == pid).and_then(|f| f.parent.clone());
            }
        }
        // 옮긴 뒤의 나무를 만들어 순환·이름 규칙을 확인하고 나서 반영한다.
        let moving: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut after = folders.clone();
        for f in after.iter_mut() {
            if moving.contains(f.id.as_str()) {
                f.parent = parent.clone();
            }
        }
        check_acyclic(&after)?;
        check_unique_names(&after)?;
        for f in folders.iter_mut() {
            if moving.contains(f.id.as_str()) {
                f.parent = parent.clone();
            }
        }
        Ok(())
    })
}

/// 폴더를 지운다. with_docs=false면 바로 아래 폴더·문서는 지워진 폴더의 상위로
/// 올라간다. with_docs=true면 하위 나무를 통째로 지우고, 나무 안 문서는 기존
/// 문서 지우기(delete_doc_at)로 폴더째 지운다(썸네일도 같이). 되돌리기는 웹이
/// 호출을 미루어 처리하므로 여기서는 바로 지운다.
pub(crate) fn delete_folder_at(base: &Path, id: &str, with_docs: bool) -> StoreResult<()> {
    mutate_folders(base, |folders| {
        let pos = folders.iter().position(|f| f.id == id).ok_or_else(|| StoreError::new("not_found"))?;
        let parent = folders[pos].parent.clone();
        if with_docs {
            // 하위 나무 전체를 모은다(위에서 아래로 몇 번 훑어 잎까지 채운다).
            let mut doomed: HashSet<String> = HashSet::new();
            doomed.insert(id.to_string());
            loop {
                let mut grew = false;
                for f in folders.iter() {
                    if let Some(p) = &f.parent {
                        if doomed.contains(p) && doomed.insert(f.id.clone()) {
                            grew = true;
                        }
                    }
                }
                if !grew {
                    break;
                }
            }
            for meta in crate::all_doc_metas(base) {
                if meta.folder.as_deref().is_some_and(|fid| doomed.contains(fid)) {
                    delete_doc_at(base, &meta.id)?;
                }
            }
            folders.retain(|f| !doomed.contains(&f.id));
        } else {
            // 바로 아래 폴더는 지워진 폴더의 상위로 올라간다(그 아래는 같이 옮겨진다).
            for f in folders.iter_mut() {
                if f.parent.as_deref() == Some(id) {
                    f.parent = parent.clone();
                }
            }
            // 바로 아래 문서도 상위로 올라간다.
            for mut meta in crate::all_doc_metas(base) {
                if meta.folder.as_deref() == Some(id) {
                    meta.folder = parent.clone();
                    let _ = write_meta(&doc_dir(base, &meta.id), &meta);
                }
            }
            folders.remove(pos);
        }
        Ok(())
    })
}

/// 문서 여러 개를 한 폴더로 옮긴다. folder가 None이면 맨 위. 없는 폴더로는
/// not_found고, 문서 하나라도 없으면 아무것도 쓰지 않고 not_found다. 문서를
/// 옮기는 일은 "고친 것"이 아니므로 modified_at은 그대로 둔다.
pub(crate) fn move_docs_at(base: &Path, ids: &[String], folder: Option<String>) -> StoreResult<()> {
    if ids.is_empty() {
        return Ok(());
    }
    // 폴더 존재 확인은 folders.json을 고치는 다른 명령과 같은 락 안에서 한다.
    // 확인 뒤 폴더가 지워지더라도 남은 폴더 id는 목록을 읽을 때 맨 위로 정리된다.
    let _lock = FOLDERS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(f) = &folder {
        if !folder_exists(&read_folders(base), f) {
            return Err(StoreError::new("not_found"));
        }
    }
    // 문서 id는 문서 폴더 이름 조각이므로 유효한 것만 받는다. 문서가 모두
    // 있는지 먼저 본다 — 하나라도 없으면 아무것도 쓰지 않는다.
    let mut metas = Vec::with_capacity(ids.len());
    for id in ids {
        if !valid_id(id) {
            return Err(StoreError::new("not_found"));
        }
        metas.push(read_meta(&doc_dir(base, id)).ok_or_else(|| StoreError::new("not_found"))?);
    }
    for (i, mut meta) in metas.into_iter().enumerate() {
        meta.folder = folder.clone();
        write_meta(&doc_dir(base, &ids[i]), &meta)?;
    }
    Ok(())
}

/// 문서 메타에 남은 폴더 id가 지워진 폴더면 맨 위(None)로 본다. 메타를
/// 지우는 길에 고쳐 쓴다(게으른 정리).
pub(crate) fn normalize_doc_folders(base: &Path, metas: &mut [DocMeta]) {
    let live = existing_folder_ids(base);
    if live.is_empty() && metas.iter().all(|m| m.folder.is_none()) {
        return;
    }
    for meta in metas.iter_mut() {
        if meta.folder.as_deref().is_some_and(|fid| !live.contains(fid)) {
            let mut fixed = meta.clone();
            fixed.folder = None;
            let _ = write_meta(&doc_dir(base, &fixed.id), &fixed);
            meta.folder = None;
        }
    }
}

// ── 웹 명령 ─────────────────────────────────────────────────

/// 블로킹 일을 UI 스레드 밖에서 돌린다(lib.rs의 blocking과 같은 일, 오류만 {kind}).
pub(crate) async fn blocking_store<T: Send + 'static>(f: impl FnOnce() -> StoreResult<T> + Send + 'static) -> StoreResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| StoreError::io_err(e.to_string()))?
}

/// 맨 위 폴더 목록(저장 순서). 화면의 정렬은 웹이 한다.
#[tauri::command]
pub(crate) async fn list_folders() -> Vec<Folder> {
    blocking_store(move || Ok(read_folders(files_dir()))).await.unwrap_or_default()
}

/// 새 폴더를 만든다. parent가 None이면 맨 위.
#[tauri::command]
pub(crate) async fn create_folder(name: String, parent: Option<String>) -> StoreResult<Folder> {
    blocking_store(move || create_folder_at(files_dir(), &name, parent)).await
}

/// 폴더 이름을 바꾼다.
#[tauri::command]
pub(crate) async fn rename_folder(id: String, name: String) -> StoreResult<Folder> {
    blocking_store(move || rename_folder_at(files_dir(), &id, &name)).await
}

/// 폴더 여러 개를 한 부모 아래로 옮긴다. parent가 None이면 맨 위.
#[tauri::command]
pub(crate) async fn move_folders(ids: Vec<String>, parent: Option<String>) -> StoreResult<()> {
    blocking_store(move || move_folders_at(files_dir(), &ids, parent)).await
}

/// 폴더를 지운다. with_docs가 true면 안의 하위 폴더·문서까지 지운다.
#[tauri::command]
pub(crate) async fn delete_folder(id: String, with_docs: bool) -> StoreResult<()> {
    blocking_store(move || delete_folder_at(files_dir(), &id, with_docs)).await
}

/// 문서 여러 개를 한 폴더로 옮긴다. folder가 None이면 맨 위.
#[tauri::command]
pub(crate) async fn move_docs(ids: Vec<String>, folder: Option<String>) -> StoreResult<()> {
    blocking_store(move || move_docs_at(files_dir(), &ids, folder)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{create_doc_at, list_docs_at, read_thumb_at, save_thumb_at};

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-folders-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 합성 문서를 하나 만든다.
    fn doc(base: &Path, name: &str, bytes: &[u8]) -> DocMeta {
        create_doc_at(base, name, "share", bytes).unwrap()
    }

    /// 문서를 폴더로 옮긴다(명령 계약 그대로).
    fn put_in_folder(base: &Path, doc_id: &str, folder_id: &str) {
        move_docs_at(base, &[doc_id.to_string()], Some(folder_id.to_string())).unwrap();
    }

    fn find<'a>(folders: &'a [Folder], id: &str) -> &'a Folder {
        folders.iter().find(|f| f.id == id).unwrap()
    }

    fn doc_folder(base: &Path, id: &str) -> Option<String> {
        read_meta(&doc_dir(base, id)).unwrap().folder
    }

    #[test]
    fn folder_create_rename_nested() {
        let base = temp_base("nested");
        let school = create_folder_at(&base, "학교", None).unwrap();
        assert!(!school.id.is_empty());
        assert_eq!(school.parent, None);
        assert!(school.created_at > 0);
        // 하위 폴더.
        let math = create_folder_at(&base, "수학", Some(school.id.clone())).unwrap();
        assert_eq!(math.parent.as_deref(), Some(school.id.as_str()));
        let listed = read_folders(&base);
        assert_eq!(listed.len(), 2);
        assert_eq!(find(&listed, &math.id).parent.as_deref(), Some(school.id.as_str()));
        // 없는 폴더 아래에는 만들 수 없고, 없는 폴더의 이름도 바꿀 수 없다.
        assert_eq!(create_folder_at(&base, "x", Some("dead00".into())).unwrap_err().kind, "not_found");
        assert_eq!(rename_folder_at(&base, "dead00", "x").unwrap_err().kind, "not_found");
        // 이름 바꾸기.
        let renamed = rename_folder_at(&base, &school.id, "학교 2026").unwrap();
        assert_eq!(renamed.name, "학교 2026");
        assert_eq!(renamed.id, school.id);
        assert_eq!(find(&read_folders(&base), &school.id).name, "학교 2026");
    }

    #[test]
    fn folder_name_rules() {
        let base = temp_base("names");
        assert_eq!(create_folder_at(&base, "", None).unwrap_err().kind, "name_empty");
        assert_eq!(create_folder_at(&base, "   ", None).unwrap_err().kind, "name_empty");
        assert_eq!(create_folder_at(&base, &"가".repeat(41), None).unwrap_err().kind, "name_too_long");
        // 40자는 통과하고 앞뒤 공백은 떨어져 저장된다.
        let edge = "나".repeat(40);
        let f = create_folder_at(&base, &format!("  {edge}  "), None).unwrap();
        assert_eq!(f.name, edge);
        // 같은 부모 아래 같은 이름(대소문자 무시)은 막는다.
        assert_eq!(create_folder_at(&base, &edge, None).unwrap_err().kind, "name_taken");
        let school = create_folder_at(&base, "school", None).unwrap();
        assert_eq!(create_folder_at(&base, "School", None).unwrap_err().kind, "name_taken");
        assert_eq!(rename_folder_at(&base, &school.id, &edge).unwrap_err().kind, "name_taken");
        assert_eq!(rename_folder_at(&base, &school.id, "school").unwrap().name, "school");
        assert_eq!(rename_folder_at(&base, &school.id, "  ").unwrap_err().kind, "name_empty");
        assert_eq!(rename_folder_at(&base, &school.id, &"x".repeat(41)).unwrap_err().kind, "name_too_long");
        // 다른 부모 아래에서는 같은 이름이 허용된다.
        let sub = create_folder_at(&base, "sub", None).unwrap();
        let under = create_folder_at(&base, "SCHOOL", Some(sub.id.clone())).unwrap();
        assert_eq!(under.name, "SCHOOL");
        assert_eq!(create_folder_at(&base, "school", Some(sub.id.clone())).unwrap_err().kind, "name_taken");
    }

    #[test]
    fn folder_move_rejects_cycle() {
        let base = temp_base("cycle");
        let a = create_folder_at(&base, "a", None).unwrap();
        let b = create_folder_at(&base, "b", Some(a.id.clone())).unwrap();
        let c = create_folder_at(&base, "c", Some(b.id.clone())).unwrap();
        // 자기 자신으로, 자기 하위로.
        assert_eq!(move_folders_at(&base, &[a.id.clone()], Some(a.id.clone())).unwrap_err().kind, "cycle");
        assert_eq!(move_folders_at(&base, &[a.id.clone()], Some(c.id.clone())).unwrap_err().kind, "cycle");
        assert_eq!(move_folders_at(&base, &[b.id.clone()], Some(b.id.clone())).unwrap_err().kind, "cycle");
        // 없는 폴더로 옮기기, 없는 폴더 옮기기.
        assert_eq!(move_folders_at(&base, &[b.id.clone()], Some("dead00".into())).unwrap_err().kind, "not_found");
        assert_eq!(move_folders_at(&base, &["dead00".to_string()], Some(a.id.clone())).unwrap_err().kind, "not_found");
        // 막힌 시도들은 아무것도 쓰지 않았다.
        let listed = read_folders(&base);
        assert_eq!(find(&listed, &b.id).parent.as_deref(), Some(a.id.as_str()));
        assert_eq!(find(&listed, &c.id).parent.as_deref(), Some(b.id.as_str()));
        // 맨 위로 옮기기(parent 없음)와 옮긴 뒤의 나무.
        move_folders_at(&base, &[c.id.clone()], None).unwrap();
        assert_eq!(find(&read_folders(&base), &c.id).parent, None);
    }

    #[test]
    fn folder_move_checks_names() {
        let base = temp_base("movenames");
        let src = create_folder_at(&base, "src", None).unwrap();
        let dst = create_folder_at(&base, "dst", None).unwrap();
        let a = create_folder_at(&base, "notes", Some(src.id.clone())).unwrap();
        create_folder_at(&base, "notes", Some(dst.id.clone())).unwrap();
        // 목적지에 같은 이름이 있으면 막는다.
        assert_eq!(move_folders_at(&base, &[a.id.clone()], Some(dst.id.clone())).unwrap_err().kind, "name_taken");
        // 대소문자만 달라도 같은 이름으로 친다.
        rename_folder_at(&base, &a.id, "NOTES").unwrap();
        assert_eq!(move_folders_at(&base, &[a.id.clone()], Some(dst.id.clone())).unwrap_err().kind, "name_taken");
        // 이름이 다르면 옮겨진다.
        rename_folder_at(&base, &a.id, "메모").unwrap();
        move_folders_at(&base, &[a.id.clone()], Some(dst.id.clone())).unwrap();
        assert_eq!(find(&read_folders(&base), &a.id).parent.as_deref(), Some(dst.id.as_str()));
        // 옮기는 것들끼리 같은 이름이어도 목적지에서 겹치면 막는다.
        let x = create_folder_at(&base, "같음", None).unwrap();
        let y = create_folder_at(&base, "같음", Some(src.id.clone())).unwrap();
        assert_eq!(
            move_folders_at(&base, &[x.id.clone(), y.id.clone()], Some(dst.id.clone())).unwrap_err().kind,
            "name_taken"
        );
        // 이름이 다르면 여러 개를 한 번에 옮긴다.
        rename_folder_at(&base, &y.id, "다름").unwrap();
        move_folders_at(&base, &[x.id.clone(), y.id.clone()], Some(src.id.clone())).unwrap();
        let listed = read_folders(&base);
        assert_eq!(find(&listed, &x.id).parent.as_deref(), Some(src.id.as_str()));
        assert_eq!(find(&listed, &y.id).parent.as_deref(), Some(src.id.as_str()));
    }

    #[test]
    fn folder_delete_children_move_up() {
        let base = temp_base("del-soft");
        let top = create_folder_at(&base, "top", None).unwrap();
        let mid = create_folder_at(&base, "mid", Some(top.id.clone())).unwrap();
        let leaf = create_folder_at(&base, "leaf", Some(mid.id.clone())).unwrap();
        let d1 = doc(&base, "가.hwp", b"1");
        let d2 = doc(&base, "나.hwp", b"2");
        put_in_folder(&base, &d1.id, &mid.id);
        put_in_folder(&base, &d2.id, &mid.id);
        // 문서까지 지우지 않는 길: 하위 폴더·문서는 지워진 폴더의 상위로 올라온다.
        delete_folder_at(&base, &mid.id, false).unwrap();
        let listed = read_folders(&base);
        assert!(listed.iter().all(|f| f.id != mid.id), "지운 폴더는 목록에서 없다");
        assert_eq!(find(&listed, &leaf.id).parent.as_deref(), Some(top.id.as_str()));
        assert_eq!(doc_folder(&base, &d1.id).as_deref(), Some(top.id.as_str()));
        assert_eq!(doc_folder(&base, &d2.id).as_deref(), Some(top.id.as_str()));
        // 문서 파일은 그대로다.
        assert!(doc_dir(&base, &d1.id).join("doc.hwp").exists());
        assert!(doc_dir(&base, &d2.id).join("doc.hwp").exists());
        // 맨 위 폴더를 문서까지 지우지 않으면 안의 것이 맨 위로 올라온다.
        delete_folder_at(&base, &top.id, false).unwrap();
        let listed = read_folders(&base);
        assert_eq!(find(&listed, &leaf.id).parent, None);
        assert_eq!(doc_folder(&base, &d1.id), None);
        // 없는 폴더는 지울 수 없다.
        assert_eq!(delete_folder_at(&base, "dead00", false).unwrap_err().kind, "not_found");
        assert_eq!(delete_folder_at(&base, "dead00", true).unwrap_err().kind, "not_found");
    }

    #[test]
    fn folder_delete_with_docs_removes_subtree() {
        let base = temp_base("del-hard");
        let top = create_folder_at(&base, "top", None).unwrap();
        let mid = create_folder_at(&base, "mid", Some(top.id.clone())).unwrap();
        let leaf = create_folder_at(&base, "leaf", Some(mid.id.clone())).unwrap();
        let inside = doc(&base, "안.hwp", b"in");
        let deep = doc(&base, "깊이.hwp", b"deep");
        let outside = doc(&base, "밖.hwp", b"out");
        put_in_folder(&base, &inside.id, &mid.id);
        put_in_folder(&base, &deep.id, &leaf.id);
        // 문서까지 지우면 나무의 폴더는 모두 없어지고 나무 안 문서는 폴더째 지워진다.
        delete_folder_at(&base, &top.id, true).unwrap();
        assert!(read_folders(&base).is_empty(), "나무의 폴더는 모두 없어진다");
        assert!(!doc_dir(&base, &inside.id).exists());
        assert!(!doc_dir(&base, &deep.id).exists());
        assert!(doc_dir(&base, &outside.id).exists(), "나무 밖 문서는 그대로다");
        assert_eq!(crate::all_doc_metas(&base).len(), 1);
        assert_eq!(crate::all_doc_metas(&base)[0].id, outside.id);
    }

    #[test]
    fn docs_move_to_folder_and_top() {
        let base = temp_base("movedocs");
        let f = create_folder_at(&base, "f", None).unwrap();
        let g = create_folder_at(&base, "g", None).unwrap();
        let d1 = doc(&base, "1.hwp", b"1");
        let d2 = doc(&base, "2.hwp", b"2");
        // 여러 개를 한 폴더로.
        move_docs_at(&base, &[d1.id.clone(), d2.id.clone()], Some(f.id.clone())).unwrap();
        let metas = crate::all_doc_metas(&base);
        assert!(metas.iter().all(|m| m.folder.as_deref() == Some(f.id.as_str())));
        // 맨 위로는 폴더가 없음(None)을 적는다.
        move_docs_at(&base, &[d1.id.clone()], None).unwrap();
        assert_eq!(doc_folder(&base, &d1.id), None);
        // 없는 폴더로는 not_found고 메타는 그대로다.
        assert_eq!(move_docs_at(&base, &[d1.id.clone()], Some("dead00".into())).unwrap_err().kind, "not_found");
        assert_eq!(doc_folder(&base, &d1.id), None);
        // 없는 문서가 섞여 있으면 아무것도 쓰지 않는다.
        assert_eq!(
            move_docs_at(&base, &[d2.id.clone(), "dead00".to_string()], Some(g.id.clone())).unwrap_err().kind,
            "not_found"
        );
        assert_eq!(doc_folder(&base, &d2.id).as_deref(), Some(f.id.as_str()));
        // 옮기기는 "고친 것"이 아니므로 modified_at은 그대로다.
        let before = read_meta(&doc_dir(&base, &d2.id)).unwrap().modified_at;
        move_docs_at(&base, &[d2.id.clone()], Some(g.id.clone())).unwrap();
        assert_eq!(read_meta(&doc_dir(&base, &d2.id)).unwrap().modified_at, before);
        assert_eq!(doc_folder(&base, &d2.id).as_deref(), Some(g.id.as_str()));
        // 목록 순서는 옮기기로 변하지 않는다(고친 시각 기준).
        let listed = list_docs_at(&base);
        assert_eq!(listed.len(), 2);
    }

    #[test]
    fn docs_in_deleted_folder_list_as_top() {
        let base = temp_base("orphan");
        let d = doc(&base, "1.hwp", b"1");
        // 폴더가 통째로 사라진 상태를 흉내 낸다(폴더 목록 파일이 없어짐).
        let f0 = create_folder_at(&base, "사라짐", None).unwrap();
        put_doc_in_raw_meta(&base, &d.id, &f0.id);
        fs::remove_file(folders_path(&base)).unwrap();
        let listed = list_docs_at(&base);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].folder, None, "지워진 폴더의 문서는 맨 위로 본다");
        // 게으른 정리: 메타에서도 폴더가 없어진다.
        assert_eq!(doc_folder(&base, &d.id), None);
        // 폴더는 남아 있어도 문서가 가리키는 id가 없으면 같다.
        create_folder_at(&base, "f2", None).unwrap();
        put_doc_in_raw_meta(&base, &d.id, "gone2");
        let listed = list_docs_at(&base);
        assert_eq!(listed[0].folder, None);
        assert_eq!(doc_folder(&base, &d.id), None);
        // 살아 있는 폴더 id는 정리되지 않는다.
        let f = create_folder_at(&base, "f3", None).unwrap();
        put_doc_in_raw_meta(&base, &d.id, &f.id);
        assert_eq!(list_docs_at(&base)[0].folder.as_deref(), Some(f.id.as_str()));
    }

    /// move_docs_at을 거치지 않고 메타에 폴더 id를 직접 적는다(옛 앱이 남긴 꼬라지 흉내).
    fn put_doc_in_raw_meta(base: &Path, doc_id: &str, folder_id: &str) {
        let dir = doc_dir(base, doc_id);
        let mut meta = read_meta(&dir).unwrap();
        meta.folder = Some(folder_id.to_string());
        write_meta(&dir, &meta).unwrap();
    }

    #[test]
    fn thumb_rejects_and_round_trips() {
        let base = temp_base("thumb");
        let d = doc(&base, "그림.hwp", b"b");
        let thumb_path = doc_dir(&base, &d.id).join("thumb.jpg");
        // JPEG 아닌 바이트는 막는다.
        assert_eq!(save_thumb_at(&base, &d.id, b"not-jpeg").unwrap_err().kind, "bad_image");
        assert!(!thumb_path.exists(), "막힌 저장은 파일을 남기지 않는다");
        assert_eq!(read_meta(&doc_dir(&base, &d.id)).unwrap().thumb, None);
        // 200KB를 넘는 그림도 막는다.
        let mut big = vec![0xFFu8, 0xD8, 0xE0, 0x00];
        big.resize(200 * 1024 + 1, 0xAA);
        assert_eq!(save_thumb_at(&base, &d.id, &big).unwrap_err().kind, "too_large");
        assert!(!thumb_path.exists());
        // 정확히 200KB는 통과한다.
        big.truncate(200 * 1024);
        save_thumb_at(&base, &d.id, &big).unwrap();
        assert_eq!(fs::read(&thumb_path).unwrap(), big);
        assert!(read_meta(&doc_dir(&base, &d.id)).unwrap().thumb.is_some(), "메타의 thumb이 새겨진다");
        // 없는 문서는 찾을 수 없다.
        assert_eq!(save_thumb_at(&base, "dead00", &[0xFF, 0xD8]).unwrap_err().kind, "not_found");
        assert_eq!(read_thumb_at(&base, "dead00").unwrap(), None);
        // 왕복: 저장한 그림이 그대로 읽힌다. 썸네일 없는 문서는 None.
        assert_eq!(read_thumb_at(&base, &d.id).unwrap().as_deref(), Some(big.as_slice()));
        let other = doc(&base, "없음.hwp", b"c");
        assert_eq!(read_thumb_at(&base, &other.id).unwrap(), None);
        // 다시 저장하면 thumb 시각이 갱신된다.
        let first = read_meta(&doc_dir(&base, &d.id)).unwrap().thumb;
        save_thumb_at(&base, &d.id, &[0xFF, 0xD8, 0x01]).unwrap();
        let second = read_meta(&doc_dir(&base, &d.id)).unwrap().thumb;
        assert!(second.unwrap() >= first.unwrap());
    }

    #[test]
    fn thumb_dies_with_doc() {
        let base = temp_base("thumb-del");
        let d = doc(&base, "지움.hwp", b"b");
        save_thumb_at(&base, &d.id, &[0xFF, 0xD8, 0x01]).unwrap();
        assert!(doc_dir(&base, &d.id).join("thumb.jpg").exists());
        // 문서를 지우면 썸네일도 같이 지워진다.
        delete_doc_at(&base, &d.id).unwrap();
        assert!(!doc_dir(&base, &d.id).exists());
        assert_eq!(read_thumb_at(&base, &d.id).unwrap(), None);
        // 폴더째 지우기(with_docs)에서도 나무 안 문서의 썸네일이 같이 지워진다.
        let f = create_folder_at(&base, "f", None).unwrap();
        let d2 = doc(&base, "2.hwp", b"2");
        save_thumb_at(&base, &d2.id, &[0xFF, 0xD8, 0x02]).unwrap();
        put_in_folder(&base, &d2.id, &f.id);
        delete_folder_at(&base, &f.id, true).unwrap();
        assert!(!doc_dir(&base, &d2.id).exists());
    }
}

