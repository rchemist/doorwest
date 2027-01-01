//! 프로필 = 이름 + 에이전트 + 설정 폴더(agy는 앱이 만든 `--gemini-dir`). 로그인은 사용자가 앱이 연 Terminal 창에서 CLI로
//! 한 번 한다. 앱은 토큰을 읽지도 옮기지도 않는다.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::catalog::AgentKind;
use super::launch::write_private;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub dir: PathBuf,
}

impl AgentKind {
    /// 설정 폴더를 바꾸는 환경 변수. agy는 환경 변수 대신 `--gemini-dir` 인자로 폴더를 바꾸고
    /// (catalog.rs), GLM은 키 목록에 있어 프로필이 없다.
    pub fn profile_variable(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("CLAUDE_CONFIG_DIR"),
            Self::Codex => Some("CODEX_HOME"),
            Self::Muse => Some("XDG_CONFIG_HOME"),
            Self::Agy | Self::Glm | Self::Local => None,
        }
    }
}

impl AgentKind {
    pub fn has_profiles(self) -> bool {
        self.profile_variable().is_some() || self == Self::Agy
    }
}

fn file(root: &Path) -> PathBuf {
    root.join("profiles.json")
}

pub fn list(root: &Path) -> Vec<Profile> {
    fs::read(file(root))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(root: &Path, profiles: &[Profile]) -> io::Result<()> {
    fs::create_dir_all(root)?;
    write_private(&file(root), &serde_json::to_vec(profiles)?)
}

/// 오류는 화면이 아는 종류: `name` · `agent` · `folder` · `io`.
/// `folder`가 비면 앱 자료 폴더 아래에 만든다. muse는 띄울 때 설정 파일을 지우므로 늘 앱 폴더다.
pub fn add(
    root: &Path,
    home: &Path,
    id: &str,
    name: &str,
    agent: &str,
    folder: &str,
) -> Result<Profile, &'static str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
        return Err("name");
    }
    let kind = AgentKind::parse(Some(agent));
    if kind.id() != agent || !kind.has_profiles() {
        return Err("agent");
    }
    let folder = folder.trim();
    let dir = match folder.strip_prefix("~/") {
        _ if folder.is_empty() => root.join("profiles").join(id),
        // muse는 띄울 때 설정 파일을 지우고, agy는 앱이 만든 `--gemini-dir`만 쓴다.
        _ if matches!(kind, AgentKind::Muse | AgentKind::Agy) => return Err("folder"),
        Some(rest) => home.join(rest),
        None => PathBuf::from(folder),
    };
    if !dir.is_absolute() {
        return Err("folder");
    }
    fs::create_dir_all(&dir).map_err(|_| "folder")?;
    let profile = Profile {
        id: id.into(),
        name: name.into(),
        agent: agent.into(),
        dir,
    };
    let mut profiles = list(root);
    profiles.push(profile.clone());
    save(root, &profiles).map_err(|_| "io")?;
    Ok(profile)
}

/// 목록에서만 뺀다. 로그인이 든 폴더는 지우지 않는다.
pub fn remove(root: &Path, id: &str) -> io::Result<()> {
    let mut profiles = list(root);
    profiles.retain(|p| p.id != id);
    save(root, &profiles)
}

pub fn find(root: &Path, kind: AgentKind, id: &str) -> Option<Profile> {
    list(root)
        .into_iter()
        .find(|p| p.id == id && p.agent == kind.id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_keep_a_folder_per_account() {
        let root = std::env::temp_dir().join(format!("dw-profiles-{}", std::process::id()));
        let home = root.join("home");
        let own = add(&root, &home, "p1", " Work ", "claude", "").unwrap();
        assert_eq!(own.name, "Work");
        assert!(own.dir.ends_with("profiles/p1") && own.dir.is_dir());
        let chosen = add(&root, &home, "p2", "Home", "codex", "~/codex-home").unwrap();
        assert_eq!(chosen.dir, home.join("codex-home"));
        assert_eq!(add(&root, &home, "p3", "", "claude", ""), Err("name"));
        let agy = add(&root, &home, "pa", "Second", "agy", "").unwrap();
        assert!(agy.dir.ends_with("profiles/pa") && agy.dir.is_dir());
        assert_eq!(add(&root, &home, "pb", "x", "agy", "/tmp/a"), Err("folder"));
        assert_eq!(find(&root, AgentKind::Agy, "pa"), Some(agy.clone()));
        remove(&root, "pa").unwrap();
        assert_eq!(add(&root, &home, "p3", "x", "glm", ""), Err("agent"));
        assert_eq!(
            add(&root, &home, "p3", "x", "muse", "/tmp/m"),
            Err("folder")
        );
        assert_eq!(add(&root, &home, "p3", "x", "codex", "rel"), Err("folder"));
        assert_eq!(find(&root, AgentKind::Claude, "p1"), Some(own.clone()));
        assert_eq!(find(&root, AgentKind::Codex, "p1"), None);
        remove(&root, "p1").unwrap();
        assert_eq!(list(&root), [chosen]);
        assert!(own.dir.is_dir());
        fs::remove_dir_all(root).unwrap();
    }
}
