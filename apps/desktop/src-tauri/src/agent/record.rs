//! 세션 기록: 앱을 다시 켜거나 유휴로 내린 뒤 다음 메시지에서 대화를 잇는다.
//! 창 하나에 대화 하나라 파일 하나다. 대화 글은 담지 않는다(지난 말은 곁의 journal.rs).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::launch::write_private;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub agent: String,
    pub profile: Option<String>,
    /// 공급자(Claude 세션, Codex thread, ACP session)의 id.
    pub session_id: String,
    pub transcript: Option<PathBuf>,
    pub work_dir: PathBuf,
    /// 대화에서 열려 있던 문서 경로.
    pub documents: Vec<String>,
    /// working · idle · ended
    pub state: String,
    /// epoch 초
    pub started: u64,
    pub updated: u64,
    pub ended: Option<u64>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `<root>/session.json`
pub fn path(root: &Path) -> PathBuf {
    root.join("session.json")
}

pub fn load(root: &Path) -> Option<Record> {
    serde_json::from_slice(&fs::read(path(root)).ok()?).ok()
}

pub fn save(root: &Path, record: &Record) -> io::Result<()> {
    fs::create_dir_all(root)?;
    write_private(&path(root), &serde_json::to_vec(record)?)
}

/// 기록과 함께 그 대화의 지난 말(journal)도 지운다.
pub fn clear(root: &Path) {
    let _ = fs::remove_file(path(root));
    super::journal::clear(root);
}

/// 세션이 끝났을 때 기록에 할 일. `own`이 아닌 세션(흐름의 차례)은 사용자 대화의 기록을 두고,
/// `resumable`이 아니면(새 대화·로그인 없음·재개 실패) 잇지 않게 지운다.
pub fn close(root: &Path, own: bool, resumable: bool) {
    if !own {
        return;
    }
    if !resumable {
        return clear(root);
    }
    let Some(mut kept) = load(root) else { return };
    kept.state = "ended".into();
    kept.ended = Some(now());
    if let Err(e) = save(root, &kept) {
        crate::log_dw(&format!("agent record write failed: {e}"));
    }
}

impl Record {
    /// 이 에이전트·프로필이 이을 수 있는 대화인가.
    pub fn resumable(&self, agent: &str, profile: Option<&str>) -> bool {
        self.agent == agent && self.profile.as_deref() == profile && !self.session_id.is_empty()
    }
}

/// Claude Code가 대화를 적는 파일: `<설정 폴더>/projects/<작업 폴더 이름>/<id>.jsonl`.
pub fn claude_transcript(config_dir: &Path, work_dir: &Path, id: &str) -> PathBuf {
    let real = crate::store::real_path(work_dir).unwrap_or_else(|_| work_dir.to_path_buf());
    let slug: String = real
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    config_dir
        .join("projects")
        .join(slug)
        .join(format!("{id}.jsonl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_record_survives_a_restart_and_matches_agent_and_profile() {
        let root = std::env::temp_dir().join(format!("dw-record-{}", std::process::id()));
        let record = Record {
            agent: "codex".into(),
            profile: Some("p1".into()),
            session_id: "t1".into(),
            transcript: None,
            work_dir: root.join("s"),
            documents: vec!["/d/a.hwpx".into()],
            state: "idle".into(),
            started: 1,
            updated: 2,
            ended: None,
        };
        save(&root, &record).unwrap();
        let loaded = load(&root).unwrap();
        assert_eq!(loaded, record);
        assert!(loaded.resumable("codex", Some("p1")));
        assert!(!loaded.resumable("codex", None));
        assert!(!loaded.resumable("claude", Some("p1")));
        // 흐름의 차례가 어떻게 끝나든 사용자 대화는 그대로 남는다.
        for resumable in [true, false] {
            close(&root, false, resumable);
            assert_eq!(load(&root).as_ref(), Some(&record));
        }
        close(&root, true, true);
        assert_eq!(load(&root).unwrap().state, "ended");
        close(&root, true, false);
        assert!(load(&root).is_none());
        save(&root, &record).unwrap();
        clear(&root);
        assert!(load(&root).is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn claude_transcripts_are_named_after_the_work_folder() {
        let path = claude_transcript(Path::new("/h/.claude"), Path::new("/nx/a b/s.1"), "id");
        assert_eq!(path, Path::new("/h/.claude/projects/-nx-a-b-s-1/id.jsonl"));
    }
}
