//! macOS 판의 네이티브 층. 모바일 화면을 그대로 쓰고, 데스크톱에서 문서가 들어오고
//! 나가는 길만 맞춘다.
//!
//! - 들어오기: Finder "다음으로 열기"·더블클릭(`RunEvent::Opened`)과 창에 끌어 놓기
//!   (`WindowEvent::DragDrop`)는 파일을 `incoming/`에 복사하고 "incoming" 이벤트를
//!   보낸다. 웹 화면은 모바일과 같은 길(`import_incoming`)로 문서를 만든다.
//! - 나가기: 보내기(`share_file`)는 저장 패널을 띄워 고른 자리에 복사한다.

use std::fs;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Emitter, Url};
use tauri_plugin_dialog::DialogExt;

use super::{files_dir, log_s0};

/// 받은 파일 이름에서 경로 구분자·금지 문자를 걷어 낸다(iOS·Android와 같은 규칙).
fn safe_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    if cleaned.trim().is_empty() { "document.hwp".to_string() } else { cleaned }
}

/// 파일 하나를 `incoming/`에 복사한다. 모바일과 같이 마지막에 받은 문서 하나만 둔다.
/// 복사 중인 파일은 `.part-` 이름으로 두었다가 끝나면 바꿔 가져오기가 덜 쓴 파일을 줍지 않게 한다.
fn copy_to_incoming(src: &Path) -> bool {
    if !src.is_file() {
        log_s0(&format!("opened path is not a file: {}", src.display()));
        return false;
    }
    let dir = files_dir().join("incoming");
    let _ = fs::remove_dir_all(&dir);
    if let Err(e) = fs::create_dir_all(&dir) {
        log_s0(&format!("receive failed mkdir: {e}"));
        return false;
    }
    let name = safe_name(&src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let part = dir.join(format!("{}{name}", super::INCOMING_PART_PREFIX));
    let out = dir.join(&name);
    match fs::copy(src, &part).and_then(|n| fs::rename(&part, &out).map(|_| n)) {
        Ok(n) => {
            log_s0(&format!("received {name} bytes={n} from={}", src.display()));
            true
        }
        Err(e) => {
            log_s0(&format!("receive failed copy {}: {e}", src.display()));
            let _ = fs::remove_file(&part);
            false
        }
    }
}

/// 여러 파일이 한꺼번에 오면 마지막 것만 연다(화면은 문서 하나씩 본다).
fn receive(app: &AppHandle, paths: &[PathBuf]) {
    let Some(last) = paths.iter().rev().find(|p| p.is_file()) else { return };
    if copy_to_incoming(last) {
        if let Err(e) = app.emit("incoming", ()) {
            log_s0(&format!("emit incoming failed: {e}"));
        }
    }
}

/// `RunEvent::Opened`(Finder 열기·Dock 아이콘에 놓기).
pub fn on_opened(app: &AppHandle, urls: &[Url]) {
    let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
    receive(app, &paths);
}

/// 창에 끌어 놓은 파일.
pub fn on_dropped(app: &AppHandle, paths: &[PathBuf]) {
    receive(app, paths);
}

/// 앱 전용 폴더(files/) 안의 실제 파일만 내보낸다.
fn checked_path(path: &str) -> Option<PathBuf> {
    let file = fs::canonicalize(path).ok()?;
    let root = fs::canonicalize(files_dir()).ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// 보내기: 저장 패널을 띄워 고른 자리에 복사한다. 패널을 띄웠으면 true.
/// 패널은 비동기로 뜨므로 명령은 바로 돌아온다(메인 스레드를 막지 않는다).
pub fn share_file(app: &AppHandle, path: &str) -> Result<bool, String> {
    let Some(file) = checked_path(path) else {
        return Err(super::user_err("보낼 파일이 아닙니다", "This is not a file to send."));
    };
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut dialog = app.dialog().file().set_file_name(&name);
    if let Some(dir) = dirs_downloads() {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file(move |picked| {
        let Some(target) = picked.and_then(|p| p.into_path().ok()) else { return };
        if let Err(e) = fs::copy(&file, &target) {
            log_s0(&format!("save failed {}: {e}", target.display()));
        }
    });
    Ok(true)
}

fn dirs_downloads() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let dir = PathBuf::from(home).join("Downloads");
    dir.is_dir().then_some(dir)
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[test]
    fn safe_name_strips_path_and_forbidden() {
        assert_eq!(safe_name("a/b/c.hwp"), "c.hwp");
        assert_eq!(safe_name("x:y?.pdf"), "x_y_.pdf");
        assert_eq!(safe_name(""), "document.hwp");
    }
}
