//! 대화 기록(journal): 재개한 대화의 지난 말을 패널에 다시 그리려고 사용자 글·답 글·단계 요약을
//! 재개 기록(`session.json`) 곁 `journal.jsonl`에 둔다. 에이전트 쪽 재생은 쓰지 않는다(Claude는
//! stream-json, Codex는 `excludeTurns`, ACP는 `session/load` 재생을 버린다). 서버 없이 이 기기에만 둔다.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::launch::write_private;

/// 파일이 이 크기를 넘으면 오래된 쪽부터 덜어 `KEEP_BYTES` 안으로 줄인다(Orca는 재생 16MiB).
const MAX_BYTES: u64 = 1024 * 1024;
const KEEP_BYTES: usize = 512 * 1024;
/// 한 줄(사용자 글·답 글·요약)의 글자 수 상한.
const MAX_TEXT: usize = 32 * 1024;
/// 돌려주는 줄 수 상한(Orca의 재생 프레임 상한 20,000보다 훨씬 작게: 사람이 읽는 화면용).
const MAX_ENTRIES: usize = 2000;

pub fn path(root: &Path) -> PathBuf {
    root.join("journal.jsonl")
}

pub fn clear(root: &Path) {
    let _ = fs::remove_file(path(root));
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

fn append(root: &Path, entry: &Value) {
    let write = || -> io::Result<()> {
        fs::create_dir_all(root)?;
        let file = path(root);
        #[cfg(unix)]
        let fresh = !file.exists();
        let mut open = fs::OpenOptions::new();
        open.append(true).create(true);
        let mut f = open.open(&file)?;
        #[cfg(unix)]
        if fresh {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        }
        writeln!(f, "{entry}")?;
        if f.metadata()?.len() > MAX_BYTES {
            compact(&file)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        crate::log_dw(&format!("agent journal write failed: {}", e.kind()));
    }
}

/// 오래된 줄을 덜어낸다. 남는 첫 줄은 사용자 글이 되게 해, 답만 남은 대화로 시작하지 않는다.
fn compact(file: &Path) -> io::Result<()> {
    let text = fs::read_to_string(file)?;
    let mut keep = 0usize;
    let mut size = 0usize;
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate().rev() {
        size += line.len() + 1;
        if size > KEEP_BYTES {
            keep = i + 1;
            break;
        }
    }
    let mut start = keep;
    while start < lines.len() && !lines[start].contains("\"k\":\"user\"") {
        start += 1;
    }
    if start >= lines.len() {
        start = keep;
    }
    let mut out = lines[start..].join("\n");
    out.push('\n');
    write_private(file, out.as_bytes())
}

pub fn user(root: &Path, text: &str) {
    append(root, &json!({ "k": "user", "text": clip(text) }));
}

/// 화면으로 가는 이벤트에서 기록할 것만 줄로 옮긴다. `pending`은 아직 끝나지 않은 답 글.
pub fn observe(root: &Path, pending: &mut String, event: &Value) {
    let flush = |pending: &mut String| {
        if !pending.trim().is_empty() {
            append(root, &json!({ "k": "text", "text": clip(pending) }));
        }
        pending.clear();
    };
    match event["type"].as_str() {
        Some("text_delta") => pending.push_str(event["text"].as_str().unwrap_or_default()),
        Some("text") => {
            // 완성된 글이 오면 앞서 흘러온 조각을 대신한다.
            pending.clear();
            pending.push_str(event["text"].as_str().unwrap_or_default());
            flush(pending);
        }
        Some("tool_start") | Some("result") => flush(pending),
        Some("tool_end") => {
            flush(pending);
            append(
                root,
                &json!({
                    "k": "tool",
                    "name": event["name"],
                    "text": clip(event["summary"]["text"].as_str().unwrap_or_default()),
                    "ok": event["ok"],
                    "denied": event["denied"],
                }),
            );
        }
        Some("status") if event["state"] != "working" && event["state"] != "ready" => {
            flush(pending)
        }
        _ => {}
    }
}

/// 지난 대화의 줄들(오래된 것부터). 읽을 수 없는 줄은 건너뛴다.
pub fn load(root: &Path) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(path(root)) else {
        return Vec::new();
    };
    let mut entries: Vec<Value> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    if entries.len() > MAX_ENTRIES {
        entries.drain(..entries.len() - MAX_ENTRIES);
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("dw-journal-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[cfg(unix)]
    #[test]
    fn turns_are_kept_in_order_and_survive_a_reload() {
        let root = temp("order");
        let mut pending = String::new();
        user(&root, "안녕");
        for e in [
            json!({"type":"text_delta","text":"반갑"}),
            json!({"type":"text_delta","text":"습니다"}),
            json!({"type":"tool_start","id":"a","name":"doc_read","summary":{"text":"x"}}),
            json!({"type":"tool_end","id":"a","name":"doc_read","summary":{"text":"x.hwpx"},"ok":true,"denied":false}),
            json!({"type":"text","text":"끝"}),
            json!({"type":"result","ok":true,"interrupted":false}),
        ] {
            observe(&root, &mut pending, &e);
        }
        let got = load(&root);
        let kinds: Vec<_> = got.iter().map(|e| e["k"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["user", "text", "tool", "text"]);
        assert_eq!(got[1]["text"], "반갑습니다");
        assert_eq!(got[2]["text"], "x.hwpx");
        assert_eq!(got[3]["text"], "끝");
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(
                &fs::metadata(path(&root)).unwrap().permissions()
            ) & 0o777,
            0o600
        );
        clear(&root);
        assert!(load(&root).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn journal_stays_bounded_and_restarts_at_a_user_line() {
        let root = temp("bound");
        let big = "가".repeat(MAX_TEXT);
        for _ in 0..40 {
            user(&root, &big);
            append(&root, &json!({"k":"text","text": big}));
        }
        assert!(fs::metadata(path(&root)).unwrap().len() <= MAX_BYTES);
        let got = load(&root);
        assert!(!got.is_empty() && got.len() < 80);
        assert_eq!(got[0]["k"], "user");
        assert_eq!(got.last().unwrap()["k"], "text");
        assert!(
            got.last().unwrap()["text"]
                .as_str()
                .unwrap()
                .chars()
                .count()
                <= MAX_TEXT
        );
        let _ = fs::remove_dir_all(root);
    }
}
