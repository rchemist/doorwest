//! Files placed in a Claude Code session folder and the argument list that starts `claude`.
//!
//! The folder holds `mcp.json` (the app's MCP endpoint and bearer token), `settings.json` (deny and
//! ask rules) and `system.md` (the system prompt). Secrets live only in 0600 files.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// Built-in tools the CLI may offer: read-only context, web with per-call consent, structured
/// questions and the todo list. `TodoWrite` has no side effects, so the policy allows it.
pub const TOOLS: [&str; 7] = [
    "Read",
    "Glob",
    "Grep",
    "WebSearch",
    "WebFetch",
    "AskUserQuestion",
    "TodoWrite",
];

pub const MCP_FILE: &str = "mcp.json";
pub const SETTINGS_FILE: &str = "settings.json";
pub const SYSTEM_FILE: &str = "system.md";

/// Name of the app's MCP server inside `mcp.json`.
const MCP_SERVER: &str = "doorwest";
/// Per-call MCP limit in ms: above the app's own 300 s write limit so the app answers first, and
/// above the CLI's 60 s default for a single HTTP request.
const MCP_TIMEOUT_MS: u64 = 310_000;

/// Workflow rules for DoorWest documents (product text, kept as a resource).
const BASE_PROMPT: &str = include_str!("system.md");

/// The language progress notes and answers are written in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Korean,
    #[default]
    English,
}

impl Language {
    /// Chosen from the user's message; short or non-letter messages follow the UI language.
    pub fn of(message: &str, ui: &str) -> Language {
        let hangul = message
            .chars()
            .any(|c| matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{3131}'..='\u{318E}'));
        if hangul {
            return Language::Korean;
        }
        let words = message
            .split(|c: char| !c.is_ascii_alphabetic())
            .filter(|w| w.len() >= 2)
            .count();
        if words >= 3 || ui != "ko" {
            Language::English
        } else {
            Language::Korean
        }
    }

    /// A line appended to tool results so the model keeps writing in the user's language.
    pub fn reminder(self) -> Option<&'static str> {
        (self == Language::Korean)
            .then_some("다음 진행 안내와 답은 한국어로 씁니다(Write your next note in Korean).")
    }
}

/// The system prompt: workflow rules, then the user's language last so English tool results do
/// not pull the progress notes into English.
pub(super) fn system_prompt(language: Language) -> String {
    let (name, closing) = match language {
        Language::Korean => (
            "Korean",
            "\n도구 호출 사이의 진행 안내는 문장 전체를 한국어로 씁니다. 영어 문장이나 영어 토막을 쓰지 않고, 한국어 문장에 영어 낱말을 섞지 않습니다(고유명사는 예외). 예: \"4장을 쓰겠습니다\"(\"Chapter 4를 쓰겠습니다\" 아님), \"오탈자를 고친 뒤 쪽 나눔을 확인하겠습니다\"(\"Fix typos, then page breaks.\" 아님). 영어 도구 결과를 읽은 직후에도 그 표현을 옮기지 말고 하려는 일을 한국어로 새로 씁니다. 한국어로 쓸 말이 없으면 안내 없이 다음 도구를 부릅니다.\n사용자에게 보이는 모든 글은 한국어로 씁니다.",
        ),
        Language::English => ("English", ""),
    };
    format!(
        "{BASE_PROMPT}
# Language

The user's language is {name}. Write the document and every word the user sees in {name}: answers, questions, summaries, and the short notes between tool calls, including a note that announces your next step (\"쪽 나누기를 넣겠습니다\", never \"Now set page breaks\"). Tool names, tool descriptions, guides and tool results are English; that never changes the language you write in. With nothing to tell, call the next tool without writing text. If the user starts writing in another language, follow them.{closing}
"
    )
}

/// The `claude` argument list. Paths are single arguments; no secret or URL appears here.
pub fn args(session_dir: &Path, resume: Option<&str>) -> Vec<String> {
    let file = |name: &str| session_dir.join(name).to_string_lossy().into_owned();
    let mut list: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--restricted",
        "--setting-sources",
        "",
        "--tools",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    list.push(TOOLS.join(","));
    list.extend([
        "--strict-mcp-config".into(),
        "--mcp-config".into(),
        file(MCP_FILE),
    ]);
    list.extend(["--settings".into(), file(SETTINGS_FILE)]);
    list.extend(
        [
            "--permission-mode",
            "manual",
            "--permission-prompts",
            "host",
            "--permission-prompt-tool",
            "stdio",
            "--disable-slash-commands",
            "--append-system-prompt-file",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    list.push(file(SYSTEM_FILE));
    if let Some(id) = resume.filter(|id| !id.is_empty()) {
        list.extend(["--resume".into(), id.to_string()]);
    }
    list
}

/// `//abs/path` rule form of an absolute path; None when the path cannot be written safely.
fn rule_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let text = if cfg!(windows) {
        // Claude Code는 Windows 경로를 `/c/Users/…` 꼴로 바꿔 견준다. UNC는 적을 수 없다.
        let plain = text.strip_prefix(r"\\?\").unwrap_or(text);
        let (drive, rest) = plain.split_once(':')?;
        if drive.len() != 1 || !path.is_absolute() {
            return None;
        }
        format!("/{}{}", drive.to_ascii_lowercase(), rest.replace('\\', "/"))
    } else if path.is_absolute() {
        text.to_string()
    } else {
        return None;
    };
    let plain = !text.contains(['(', ')', '*', '?', '[', ']', '{', '}']);
    plain.then(|| format!("/{text}"))
}

/// The CLI's permission rules. Protected folders are closed to every file tool, secret files to
/// reading, and open documents to writing (they change only through the app's MCP tools).
/// A path the CLI cannot express is skipped; the app's own policy still blocks it per call.
pub fn settings(protected: &[PathBuf], secret_files: &[PathBuf], open_docs: &[PathBuf]) -> Value {
    let mut deny: Vec<String> = Vec::new();
    for path in protected.iter().filter_map(|p| rule_path(p)) {
        for tool in ["Read", "Edit", "Write"] {
            deny.push(format!("{tool}({path})"));
            deny.push(format!("{tool}({path}/**)"));
        }
    }
    deny.extend(
        secret_files
            .iter()
            .filter_map(|p| rule_path(p))
            .map(|path| format!("Read({path})")),
    );
    for path in open_docs.iter().filter_map(|p| rule_path(p)) {
        deny.push(format!("Edit({path})"));
        deny.push(format!("Write({path})"));
    }
    json!({
        "permissions": {
            "blockReadsOutsideWorkingDirectories": true,
            "deny": deny,
            // The CLI may fetch some documentation sites without asking; the app wants every web call.
            "ask": ["WebFetch", "WebSearch"],
        }
    })
}

/// `mcp.json`: the app's endpoint with the session's bearer token.
pub fn mcp_config(url: &str, token: &str) -> Value {
    json!({
        "mcpServers": {
            MCP_SERVER: {
                "type": "http",
                "url": url,
                "headers": { "Authorization": format!("Bearer {token}") },
                "timeout": MCP_TIMEOUT_MS,
            }
        }
    })
}

/// Writes `body` to a new file only the owner can read; an existing file is replaced.
pub fn write_private(path: &Path, body: &[u8]) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(body)?;
    file.flush()
}

/// Creates the session folder with `mcp.json` and `system.md`; calling it again replaces both.
pub fn prepare(session_dir: &Path, url: &str, token: &str, language: Language) -> io::Result<()> {
    std::fs::create_dir_all(session_dir)?;
    let config = mcp_config(url, token).to_string();
    write_private(&session_dir.join(MCP_FILE), config.as_bytes())?;
    write_private(
        &session_dir.join(SYSTEM_FILE),
        system_prompt(language).as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-launch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn after<'a>(list: &'a [String], flag: &str) -> &'a str {
        let at = list
            .iter()
            .position(|a| a == flag)
            .unwrap_or_else(|| panic!("{flag}"));
        &list[at + 1]
    }

    #[test]
    fn arguments_carry_every_required_flag() {
        let dir = Path::new("/nx/with space/s");
        let list = args(dir, None);
        for flag in [
            "-p",
            "--verbose",
            "--include-partial-messages",
            "--restricted",
            "--strict-mcp-config",
            "--disable-slash-commands",
        ] {
            assert!(list.iter().any(|a| a == flag), "{flag}");
        }
        assert_eq!(after(&list, "--input-format"), "stream-json");
        assert_eq!(after(&list, "--output-format"), "stream-json");
        assert_eq!(after(&list, "--setting-sources"), "");
        assert_eq!(after(&list, "--tools"), TOOLS.join(","));
        let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
        assert_eq!(after(&list, "--mcp-config"), file("mcp.json"));
        assert_eq!(after(&list, "--settings"), file("settings.json"));
        assert_eq!(after(&list, "--permission-mode"), "manual");
        assert_eq!(after(&list, "--permission-prompts"), "host");
        assert_eq!(after(&list, "--permission-prompt-tool"), "stdio");
        assert_eq!(
            after(&list, "--append-system-prompt-file"),
            file("system.md")
        );
        assert!(!list.iter().any(|a| a == "--resume"));
    }

    #[test]
    fn arguments_never_loosen_the_sandbox() {
        let all = args(Path::new("/s"), Some("abc")).join(" ");
        for banned in [
            "--bare",
            "dangerously",
            "bypassPermissions",
            "acceptEdits",
            "dontAsk",
            "auto",
            "http",
            "Bearer",
        ] {
            assert!(!all.contains(banned), "{banned}");
        }
    }

    #[test]
    fn resume_is_the_last_pair() {
        assert!(!args(Path::new("/s"), Some(""))
            .iter()
            .any(|a| a == "--resume"));
        let list = args(Path::new("/s"), Some("sess-1"));
        assert_eq!(&list[list.len() - 2..], ["--resume", "sess-1"]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_rules_use_the_posix_form() {
        assert_eq!(
            rule_path(Path::new(r"C:\Users\a b\.ssh")).as_deref(),
            Some("//c/Users/a b/.ssh")
        );
        assert_eq!(
            rule_path(Path::new(r"\\?\D:\x")).as_deref(),
            Some("//d/x")
        );
        assert_eq!(rule_path(Path::new(r"\\server\share\x")), None);
        assert_eq!(rule_path(Path::new(r"rel\x")), None);
    }

    #[cfg(unix)]
    #[test]
    fn settings_deny_and_ask_rules() {
        let value = settings(
            &[
                PathBuf::from("/h/.ssh"),
                PathBuf::from("/h/(x).hwpx"),
                PathBuf::from("rel"),
            ],
            &[PathBuf::from("/s/mcp.json"), PathBuf::from("/s/a*")],
            &[PathBuf::from("/d/a.hwpx")],
        );
        let permissions = &value["permissions"];
        assert_eq!(value.as_object().unwrap().len(), 1);
        assert_eq!(permissions["blockReadsOutsideWorkingDirectories"], true);
        assert_eq!(permissions["ask"], json!(["WebFetch", "WebSearch"]));
        assert_eq!(
            permissions["deny"],
            json!([
                "Read(//h/.ssh)",
                "Read(//h/.ssh/**)",
                "Edit(//h/.ssh)",
                "Edit(//h/.ssh/**)",
                "Write(//h/.ssh)",
                "Write(//h/.ssh/**)",
                "Read(//s/mcp.json)",
                "Edit(//d/a.hwpx)",
                "Write(//d/a.hwpx)",
            ])
        );
    }

    #[test]
    fn mcp_config_shape() {
        let config = mcp_config("http://127.0.0.1:5/mcp", "tok");
        let server = &config["mcpServers"]["doorwest"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], "http://127.0.0.1:5/mcp");
        assert_eq!(server["timeout"], 310_000);
        assert_eq!(server["headers"]["Authorization"], "Bearer tok");
        assert_eq!(config.to_string().matches("tok").count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_owner_only_and_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("private");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("f");
        std::fs::write(&file, "old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&file, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(write_private(&dir.join("missing/f"), b"x").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prepare_replaces_both_files() {
        let dir = temp("prepare").join("nested");
        prepare(&dir, "http://h/mcp", "one", Language::English).unwrap();
        prepare(&dir, "http://h/mcp", "two", Language::Korean).unwrap();
        let config = std::fs::read_to_string(dir.join(MCP_FILE)).unwrap();
        assert!(config.contains("two") && !config.contains("one"));
        let system = std::fs::read_to_string(dir.join(SYSTEM_FILE)).unwrap();
        assert!(system.ends_with("사용자에게 보이는 모든 글은 한국어로 씁니다.\n"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_prompt_ends_with_the_language() {
        let english = system_prompt(Language::English);
        assert!(english.starts_with("You are working inside DoorWest"));
        assert!(english.contains("The user's language is English."));
        assert!(english.ends_with("follow them.\n"));
        let korean = system_prompt(Language::Korean);
        assert!(korean.contains("The user's language is Korean."));
        assert!(korean.contains("영어 낱말을 섞지 않습니다"));
        assert!(!english.contains("영어 낱말"));
    }

    #[test]
    fn language_follows_the_message_then_the_ui() {
        for (message, ui, want) in [
            ("제안서를 써 줘", "en", Language::Korean),
            ("ㅇㅋ", "en", Language::Korean),
            ("Write a proposal for this", "ko", Language::English),
            ("make it short", "ko", Language::English),
            ("make short", "ko", Language::Korean),
            ("ok", "ko", Language::Korean),
            ("/tmp/a.hwpx", "en", Language::English),
            ("/tmp/a.hwpx", "ko", Language::Korean),
        ] {
            assert_eq!(Language::of(message, ui), want, "{message} {ui}");
        }
        assert!(Language::Korean.reminder().is_some());
        assert!(Language::English.reminder().is_none());
    }
}
