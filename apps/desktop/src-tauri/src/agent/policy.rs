//! What the app allows when the CLI or an MCP call asks.
//!
//! The model reads documents and web pages that may carry injected instructions, so the CLI's own
//! rules are only a first line: every request is judged again here. The goals are that the agent
//! never reads the app's data, the user's secret folders, other sessions or this session's token
//! file; never writes or runs anything through CLI tools (edits go through the app's MCP tools);
//! and needs the user's consent each time for anything that leaves the machine or changes or
//! destroys a user file, unless the user allowed a safe kind for the rest of the session.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

/// Prefix of the app's own MCP tools as the CLI names them.
pub const MCP_PREFIX: &str = "mcp__doorwest__";

/// Where the session runs and which places are off limits.
#[derive(Debug, Default, Clone)]
pub struct Context {
    pub session_dir: PathBuf,
    /// Folders closed to the agent (app data, secret folders, other sessions).
    pub protected: Vec<PathBuf>,
    /// Files closed to the agent even inside the session folder.
    pub secrets: Vec<PathBuf>,
    /// Places `Read` may open without asking (not searches).
    pub readable: Vec<PathBuf>,
}

/// What the user allowed "for this session". Kept in memory only.
#[derive(Debug, Default, Clone)]
pub struct Allowances {
    pub web_search: bool,
    pub web_hosts: Vec<String>,
    /// Comparable paths of documents the user let the agent open.
    pub open_paths: Vec<PathBuf>,
    /// Comparable paths the user let the agent read.
    pub read_paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(&'static str),
    Ask,
    Question,
}

/// One-shot record that the CLI already got the user's yes for a guarded document action.
type Grant = (&'static str, PathBuf, String);

#[derive(Debug, Clone)]
pub struct Permits {
    pub ctx: Context,
    pub allow: Allowances,
    grants: Vec<Grant>,
}

impl Permits {
    pub fn new(ctx: Context) -> Self {
        Permits {
            ctx,
            allow: Allowances::default(),
            grants: Vec::new(),
        }
    }

    pub fn judge(&self, tool: &str, input: &Value) -> Verdict {
        judge(tool, input, &self.ctx, &self.allow)
    }

    pub fn remember(&mut self, tool: &str, input: &Value) {
        remember(tool, input, &self.ctx, &mut self.allow);
    }

    pub fn grant(&mut self, tool: &str, input: &Value) {
        if let Some(grant) = self.grant_key(tool, input) {
            self.grants.push(grant);
        }
    }

    /// True once for each grant recorded for this call.
    pub fn take_grant(&mut self, tool: &str, input: &Value) -> bool {
        let Some(key) = self.grant_key(tool, input) else {
            return false;
        };
        match self.grants.iter().position(|g| *g == key) {
            Some(at) => {
                self.grants.remove(at);
                true
            }
            None => false,
        }
    }

    pub fn clear_grants(&mut self) {
        self.grants.clear();
    }

    fn grant_key(&self, tool: &str, input: &Value) -> Option<Grant> {
        let kind = guarded(tool, input)?;
        let path = match input["path"].as_str() {
            Some(p) if !p.is_empty() => comparable(p, &self.ctx.session_dir),
            _ => PathBuf::new(),
        };
        let doc = input["docId"].as_str().unwrap_or("").to_string();
        Some((kind, path, doc))
    }
}

/// A path that can be compared with `==` and prefix tests: absolute, `.`/`..` applied (a link is
/// resolved before its `..`), symlinks of the longest existing part resolved, lower-cased.
pub fn comparable(path: &str, base: &Path) -> PathBuf {
    #[cfg(windows)]
    let form = match windows_form(path) {
        Some(form) => form,
        // UNC·장치 경로는 파일 시스템을 건드리지 않고(서버에 접속하게 된다) 글자로만 견준다.
        None => return PathBuf::from(path.replace('/', "\\").to_lowercase()),
    };
    #[cfg(windows)]
    let path = form.as_str();
    let given = Path::new(path);
    let start = if given.is_absolute() {
        PathBuf::new()
    } else {
        base.to_path_buf()
    };
    let mut current = start;
    for part in given.components() {
        match part {
            Component::CurDir => {}
            // Windows는 `..`를 링크를 풀기 전에 글자로 접는다.
            Component::ParentDir if cfg!(windows) => {
                current.pop();
            }
            Component::ParentDir => {
                let real = std::fs::canonicalize(&current).unwrap_or_else(|_| current.clone());
                current = real.parent().map(Path::to_path_buf).unwrap_or(real);
            }
            other => current.push(other.as_os_str()),
        }
    }
    let mut tail = Vec::new();
    let mut head = current.clone();
    let resolved = loop {
        if std::fs::symlink_metadata(&head).is_ok() {
            match std::fs::canonicalize(&head) {
                Ok(real) => break real,
                Err(_) => break head,
            }
        }
        match (head.file_name().map(|n| n.to_owned()), head.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                head = parent.to_path_buf();
            }
            _ => break current.clone(),
        }
    };
    let mut full = resolved;
    full.extend(tail.iter().rev());
    let text = full.to_string_lossy().to_lowercase();
    if cfg!(windows) {
        // canonicalize가 붙인 `\\?\` 머리를 뗀다(드라이브 경로만).
        if let Some(plain) = text.strip_prefix(r"\\?\") {
            if plain.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(plain);
            }
        }
    }
    PathBuf::from(text)
}

/// Windows 경로 글을 한 가지 꼴(`\` 구분자, `\\?\` 없음)로 바꾼다. 어디를 가리키는지 앱이 확인할 수
/// 없는 꼴은 None: UNC·장치·볼륨 경로, 대체 데이터 스트림(`a.txt::$DATA`), 드라이브 상대 경로(`C:a`).
/// Git Bash 꼴(`/c/Users`, `/cygdrive/c/…`)은 Claude Code가 드라이브로 읽으므로 그렇게 읽는다.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_form(path: &str) -> Option<String> {
    let posix = path.starts_with('/');
    let mut text = path.replace('/', "\\");
    let drive = |rest: &str| {
        let b = rest.as_bytes();
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
    };
    if let Some(rest) = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\??\"))
    {
        if !drive(rest) {
            return None;
        }
        text = rest.to_string();
    } else if text.starts_with(r"\\") || text.starts_with(r"\??") {
        return None;
    } else if posix {
        let rest = text.strip_prefix(r"\cygdrive").unwrap_or(&text);
        let mut parts = rest[1.min(rest.len())..].splitn(2, '\\');
        let first = parts.next().unwrap_or("");
        if first.len() == 1 && first.as_bytes()[0].is_ascii_alphabetic() {
            text = format!("{first}:\\{}", parts.next().unwrap_or(""));
        }
    }
    let b = text.as_bytes();
    let after_drive = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        if !drive(&text) {
            return None;
        }
        &text[2..]
    } else {
        &text[..]
    };
    (!after_drive.contains(':')).then_some(text)
}

/// Host of an http(s) URL: userinfo and port dropped, lower-cased. A backslash ends the authority
/// because browsers treat it as a slash.
pub fn web_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = match host.strip_prefix('[') {
        Some(inner) => inner.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// The kind of document action that needs the user's yes each time: `open`, `overwrite` or
/// `discard`. Only an exact boolean `true` counts for the destructive ones.
pub fn guarded(tool: &str, input: &Value) -> Option<&'static str> {
    if tool != format!("{MCP_PREFIX}open_documents") {
        return None;
    }
    match input["action"].as_str()? {
        "open" => Some("open"),
        "save_as" | "export" if input["overwrite"] == Value::Bool(true) => Some("overwrite"),
        "close" if input["discard"] == Value::Bool(true) => Some("discard"),
        _ => None,
    }
}

/// Whether "allow for this session" makes sense: not for overwriting or discarding.
pub fn can_remember(tool: &str, input: &Value) -> bool {
    if tool.starts_with(MCP_PREFIX) {
        return guarded(tool, input) == Some("open");
    }
    true
}

fn is_file_tool(tool: &str) -> bool {
    matches!(tool, "Read" | "Glob" | "Grep")
}

/// Every place a Read/Glob/Grep call touches, as the strings the CLI was given.
fn touched(tool: &str, input: &Value) -> Vec<String> {
    // CLI는 경로 앞뒤의 빈칸을 떼고 쓴다.
    let primary = ["file_path", "path"]
        .iter()
        .find_map(|key| input[*key].as_str().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or(".")
        .to_string();
    let mut places = vec![primary.clone()];
    let pattern = match tool {
        "Glob" => input["pattern"].as_str(),
        "Grep" => input["glob"].as_str(),
        _ => None,
    };
    // Windows에서는 `\`도 구분자다.
    let pattern = pattern.map(|p| {
        if cfg!(windows) {
            p.replace('\\', "/")
        } else {
            p.to_string()
        }
    });
    if let Some(pattern) = pattern.as_deref() {
        let drive = cfg!(windows) && pattern.contains(':');
        // `{/a,b}/*`처럼 묶음 안에서 뿌리로 나가는 꼴.
        let braced = ["{/", ",/", "{~", ",~"].iter().any(|s| pattern.contains(s));
        let escapes = pattern.starts_with('/')
            || pattern.starts_with('~')
            || pattern.contains("..")
            || drive
            || braced;
        if escapes {
            let literal: Vec<&str> = pattern
                .split('/')
                .take_while(|seg| !seg.contains(['*', '?', '[', '{']))
                .collect();
            let leading = literal.join("/");
            let rooted = pattern.starts_with('/')
                || pattern.starts_with('~')
                || (drive && !pattern.starts_with('{'));
            places.push(if braced {
                "/".to_string()
            } else if rooted {
                if leading.is_empty() {
                    "/".to_string()
                } else {
                    leading
                }
            } else if leading.is_empty() {
                "/".to_string()
            } else {
                format!("{primary}/{leading}")
            });
        }
    }
    places
}

fn inside(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

/// Decision for one touched location. `search` is Glob/Grep; `read` is the Read tool.
fn judge_place(
    place: &str,
    search: bool,
    read: bool,
    content: bool,
    ctx: &Context,
    allow: &Allowances,
) -> Verdict {
    if place.starts_with('~') {
        return Verdict::Deny("protected-path");
    }
    #[cfg(windows)]
    if windows_form(place).is_none() {
        return Verdict::Deny("protected-path");
    }
    let path = comparable(place, &ctx.session_dir);
    // 네트워크 드라이브는 canonicalize가 UNC로 풀어 준다: 막힌 폴더와 견줄 수 없다.
    if cfg!(windows) && path.to_string_lossy().starts_with(r"\\") {
        return Verdict::Deny("protected-path");
    }
    let same = |list: &[PathBuf]| {
        list.iter()
            .any(|p| comparable(&p.to_string_lossy(), &ctx.session_dir) == path)
    };
    if same(&ctx.secrets) {
        return Verdict::Deny("protected-path");
    }
    // A content search (Grep) over a folder that holds a secret file (the session folder holds
    // mcp.json) would read the secret too, so the agent must search a narrower path.
    let holds_secret = content
        && ctx
            .secrets
            .iter()
            .any(|p| inside(&comparable(&p.to_string_lossy(), &ctx.session_dir), &path));
    if holds_secret {
        return Verdict::Deny("protected-path");
    }
    let under = |list: &[PathBuf]| {
        list.iter()
            .any(|p| inside(&path, &comparable(&p.to_string_lossy(), &ctx.session_dir)))
    };
    if inside(
        &path,
        &comparable(&ctx.session_dir.to_string_lossy(), &ctx.session_dir),
    ) {
        return Verdict::Allow;
    }
    if read && under(&ctx.readable) {
        return Verdict::Allow;
    }
    let guards_inside = search
        && ctx
            .protected
            .iter()
            .any(|p| inside(&comparable(&p.to_string_lossy(), &ctx.session_dir), &path));
    if under(&ctx.protected) || guards_inside {
        return Verdict::Deny("protected-path");
    }
    if allow.read_paths.iter().any(|p| inside(&path, p)) {
        return Verdict::Allow;
    }
    Verdict::Ask
}

pub fn judge(tool: &str, input: &Value, ctx: &Context, allow: &Allowances) -> Verdict {
    if tool.starts_with(MCP_PREFIX) {
        return match guarded(tool, input) {
            None => Verdict::Allow,
            Some("open") => {
                let known = input["path"]
                    .as_str()
                    .is_some_and(|p| allow.open_paths.contains(&comparable(p, &ctx.session_dir)));
                if known {
                    Verdict::Allow
                } else {
                    Verdict::Ask
                }
            }
            Some(_) => Verdict::Ask,
        };
    }
    match tool {
        "Read" | "Glob" | "Grep" => {
            let (search, read) = (tool != "Read", tool == "Read");
            let mut result = Verdict::Allow;
            for place in touched(tool, input) {
                match judge_place(&place, search, read, tool == "Grep", ctx, allow) {
                    Verdict::Deny(reason) => return Verdict::Deny(reason),
                    Verdict::Ask => result = Verdict::Ask,
                    _ => {}
                }
            }
            result
        }
        "WebSearch" if allow.web_search => Verdict::Allow,
        "WebSearch" => Verdict::Ask,
        "WebFetch" => match input["url"].as_str().and_then(web_host) {
            Some(host) if allow.web_hosts.contains(&host) => Verdict::Allow,
            _ => Verdict::Ask,
        },
        "AskUserQuestion" => Verdict::Question,
        // The todo list only keeps notes inside the CLI.
        "TodoWrite" => Verdict::Allow,
        _ => Verdict::Deny("not-allowed"),
    }
}

/// Records the user's "allow for this session". Overwrite and discard are never remembered.
pub fn remember(tool: &str, input: &Value, ctx: &Context, allow: &mut Allowances) {
    let push = |list: &mut Vec<PathBuf>, path: PathBuf| {
        if !list.contains(&path) {
            list.push(path);
        }
    };
    if tool.starts_with(MCP_PREFIX) {
        if guarded(tool, input) == Some("open") {
            if let Some(path) = input["path"].as_str() {
                push(&mut allow.open_paths, comparable(path, &ctx.session_dir));
            }
        }
        return;
    }
    match tool {
        "WebSearch" => allow.web_search = true,
        "WebFetch" => {
            if let Some(host) = input["url"].as_str().and_then(web_host) {
                if !allow.web_hosts.contains(&host) {
                    allow.web_hosts.push(host);
                }
            }
        }
        _ if is_file_tool(tool) => {
            for place in touched(tool, input) {
                if !place.starts_with('~') {
                    push(&mut allow.read_paths, comparable(&place, &ctx.session_dir));
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const OPEN: &str = "mcp__doorwest__open_documents";

    fn ctx() -> Context {
        Context {
            session_dir: PathBuf::from("/nx/app/agent/sessions/s1"),
            protected: vec![
                PathBuf::from("/nx/home/.ssh"),
                PathBuf::from("/nx/app/agent"),
            ],
            secrets: vec![PathBuf::from("/nx/app/agent/sessions/s1/mcp.json")],
            readable: vec![PathBuf::from("/nx/readable")],
        }
    }

    fn verdict(tool: &str, input: Value) -> Verdict {
        judge(tool, &input, &ctx(), &Allowances::default())
    }

    fn denied(v: Verdict) -> bool {
        matches!(v, Verdict::Deny("protected-path"))
    }

    #[test]
    fn app_tools_pass_except_guarded_actions() {
        for tool in ["doc_write", "doc_read", "doc_create"] {
            assert_eq!(
                verdict(&format!("{MCP_PREFIX}{tool}"), json!({})),
                Verdict::Allow
            );
        }
        for input in [
            json!({ "action": "list" }),
            json!({ "action": "save" }),
            json!({ "action": "close" }),
            json!({ "action": "save_as", "overwrite": false }),
            json!({ "action": "save_as" }),
            json!({ "action": "save_as", "overwrite": "true" }),
            json!({ "action": "close", "discard": "true" }),
            json!({ "action": "unknown" }),
        ] {
            assert_eq!(verdict(OPEN, input.clone()), Verdict::Allow, "{input}");
        }
        for input in [
            json!({ "action": "open", "path": "/nx/a.hwpx" }),
            json!({ "action": "save_as", "overwrite": true }),
            json!({ "action": "export", "overwrite": true }),
            json!({ "action": "close", "discard": true }),
        ] {
            assert_eq!(verdict(OPEN, input.clone()), Verdict::Ask, "{input}");
        }
        assert_eq!(
            guarded("mcp__other__open_documents", &json!({ "action": "open" })),
            None
        );
    }

    #[test]
    fn everything_else_is_refused() {
        for tool in [
            "mcp__other__x",
            "Write",
            "Edit",
            "Bash",
            "Task",
            "NotebookEdit",
            "Nope",
        ] {
            assert_eq!(
                verdict(tool, json!({})),
                Verdict::Deny("not-allowed"),
                "{tool}"
            );
        }
        assert_eq!(verdict("TodoWrite", json!({ "todos": [] })), Verdict::Allow);
        assert_eq!(verdict("WebSearch", json!({ "query": "q" })), Verdict::Ask);
        assert_eq!(
            verdict("WebFetch", json!({ "url": "https://a.kr" })),
            Verdict::Ask
        );
        assert_eq!(verdict("WebFetch", json!({})), Verdict::Ask);
        assert_eq!(verdict("AskUserQuestion", json!({})), Verdict::Question);
    }

    #[test]
    fn reads_follow_the_threat_model() {
        let s = "/nx/app/agent/sessions/s1";
        assert_eq!(
            verdict(
                "Read",
                json!({ "file_path": format!("{s}/attachments/a.pdf") })
            ),
            Verdict::Allow
        );
        assert_eq!(
            verdict("Read", json!({ "file_path": "attachments/a.pdf" })),
            Verdict::Allow
        );
        assert_eq!(
            verdict("Read", json!({ "file_path": "/nx/docs/a.pdf" })),
            Verdict::Ask
        );
        assert_eq!(
            verdict("Read", json!({ "file_path": "/nx/readable/a.txt" })),
            Verdict::Allow
        );
        for path in [
            "/nx/home/.ssh/id_rsa",
            "/NX/Home/.SSH/id_rsa",
            "../s2/mcp.json",
            "mcp.json",
            "~/x",
            "~",
        ] {
            assert!(
                denied(verdict("Read", json!({ "file_path": path }))),
                "{path}"
            );
        }
        assert!(denied(verdict("Read", json!({ "path": "/nx/home/.ssh" }))));
    }

    #[test]
    fn searches_cannot_reach_protected_places() {
        for (tool, input) in [
            ("Glob", json!({ "pattern": "*", "path": "/nx/home" })),
            ("Glob", json!({ "pattern": "/nx/home/.ssh/*" })),
            ("Glob", json!({ "pattern": "../../**" })),
            ("Glob", json!({ "pattern": "{..,a}/*" })),
            ("Glob", json!({ "pattern": "~/**" })),
            ("Grep", json!({ "pattern": "x", "path": "/nx" })),
            (
                "Grep",
                json!({ "pattern": "x", "glob": "/nx/home/.ssh/**" }),
            ),
            ("Grep", json!({ "pattern": "x", "path": "../s2" })),
        ] {
            assert!(denied(verdict(tool, input.clone())), "{tool} {input}");
        }
        assert_eq!(
            verdict("Glob", json!({ "pattern": "**/*.pdf" })),
            Verdict::Allow
        );
        assert!(denied(verdict("Grep", json!({ "pattern": "x" }))));
        assert!(denied(verdict(
            "Grep",
            json!({ "pattern": "x", "path": "/nx/app/agent/sessions" })
        )));
        assert_eq!(
            verdict("Grep", json!({ "pattern": "x", "path": "attachments" })),
            Verdict::Allow
        );
        // The `readable` exemption is for Read only.
        assert_eq!(
            verdict("Glob", json!({ "pattern": "*", "path": "/nx/readable" })),
            Verdict::Ask
        );
        assert_eq!(
            verdict("Grep", json!({ "pattern": "x", "path": "/nx/readable" })),
            Verdict::Ask
        );
    }

    #[cfg(unix)]
    #[test]
    fn comparable_normalises() {
        let base = Path::new("/nx/app/agent/sessions/s1");
        assert_eq!(
            comparable("../s2/mcp.json", base),
            PathBuf::from("/nx/app/agent/sessions/s2/mcp.json")
        );
        assert_eq!(
            comparable("/NX/Home/.SSH/id", base),
            comparable("/nx/home/.ssh/id", base)
        );
        assert_eq!(
            comparable("./a/./b", base),
            PathBuf::from("/nx/app/agent/sessions/s1/a/b")
        );
        assert_eq!(comparable("", Path::new("/")), PathBuf::from("/"));
    }

    #[test]
    fn windows_paths_are_brought_to_one_form_or_refused() {
        for (given, want) in [
            (r"C:\a\b", Some(r"C:\a\b")),
            ("C:/a/b", Some(r"C:\a\b")),
            (r"\\?\C:\a", Some(r"C:\a")),
            (r"\??\C:\a", Some(r"C:\a")),
            ("/c/Users/x", Some(r"c:\Users\x")),
            ("/cygdrive/d/x", Some(r"d:\x")),
            ("/nx/a", Some(r"\nx\a")),
            (r"a\b", Some(r"a\b")),
            (r"\\server\share\a", None),
            ("//server/share", None),
            (r"\\localhost\c$\Users\x\.ssh", None),
            (r"\\?\UNC\server\share", None),
            (r"\\?\Volume{1}\a", None),
            (r"\\.\PhysicalDrive0", None),
            (r"C:a", None),
            (r"C:", None),
            (r"C:\s\mcp.json::$DATA", None),
            (r"mcp.json:hidden", None),
        ] {
            assert_eq!(windows_form(given).as_deref(), want, "{given}");
        }
    }

    /// 보호 폴더는 대소문자·`\\?\`·UNC·8.3 이름·정션·Git Bash 꼴·끝의 점으로 돌아가도 막힌다.
    #[cfg(windows)]
    #[test]
    fn windows_spellings_cannot_reach_protected_places() {
        use std::os::windows::process::CommandExt;
        let root = crate::store::real_path(std::env::temp_dir())
            .unwrap()
            .join(format!("dw policy {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (session, secret) = (root.join("session"), root.join("LongSecretFolder.keys"));
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(secret.join("id"), "x").unwrap();
        std::fs::write(session.join("mcp.json"), "x").unwrap();
        let cmd = |line: String| {
            let out = std::process::Command::new("cmd")
                .raw_arg(format!("/d /c {line}"))
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        // 정션은 권한 없이 만든다.
        cmd(format!(
            "mklink /J \"{}\" \"{}\"",
            session.join("link").display(),
            secret.display()
        ));
        assert!(session.join("link").join("id").exists(), "junction");
        let short = cmd(format!("for %I in (\"{}\") do @echo %~sI", secret.display()));
        let context = Context {
            session_dir: session.clone(),
            protected: vec![secret.clone()],
            secrets: vec![session.join("mcp.json")],
            readable: Vec::new(),
        };
        let judge = |tool: &str, input: Value| judge(tool, &input, &context, &Allowances::default());
        let plain = secret.join("id").to_string_lossy().into_owned();
        let (drive, rest) = plain.split_once(':').unwrap();
        for path in [
            plain.clone(),
            plain.to_uppercase(),
            plain.replace('\\', "/"),
            format!(r"\\?\{plain}"),
            format!(r"\??\{plain}"),
            format!("/{}{}", drive.to_lowercase(), rest.replace('\\', "/")),
            format!(r"{}\id", short),
            format!(r"{}.\id", secret.display()),
            format!(r"{} \id", secret.display()),
            format!("  {plain}"),
            format!(r"\\localhost\{drive}${rest}"),
            format!(r"\\127.0.0.1\{drive}${rest}"),
            format!(r"\\?\UNC\localhost\{drive}${rest}"),
            format!("{plain}::$DATA"),
            r"link\id".to_string(),
            r"..\LongSecretFolder.keys\id".to_string(),
            "mcp.json".to_string(),
            "MCP.JSON.".to_string(),
            "mcp.json::$DATA".to_string(),
        ] {
            assert!(denied(judge("Read", json!({ "file_path": path }))), "{path}");
        }
        for pattern in [
            format!(r"{}\*", secret.display()),
            format!("{}/*", secret.display().to_string().replace('\\', "/")),
            r"..\**".to_string(),
            r"\\server\share\*".to_string(),
            format!("{{{},a}}/*", secret.display()),
        ] {
            assert!(
                denied(judge("Glob", json!({ "pattern": pattern }))),
                "{pattern}"
            );
        }
        assert_eq!(judge("Read", json!({ "file_path": "a.txt" })), Verdict::Allow);
        assert_eq!(judge("Glob", json!({ "pattern": "**/*.pdf" })), Verdict::Allow);
        let outside = root.join("doc.txt").to_string_lossy().into_owned();
        assert_eq!(judge("Read", json!({ "file_path": outside })), Verdict::Ask);
        std::fs::remove_dir(session.join("link")).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_a_protected_folder_is_denied() {
        let root = std::env::temp_dir().join(format!("dw-policy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (session, secret) = (root.join("s"), root.join("secret"));
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&secret).unwrap();
        std::os::unix::fs::symlink(&secret, session.join("link")).unwrap();
        let context = Context {
            session_dir: session.clone(),
            protected: vec![secret.clone()],
            ..Context::default()
        };
        let read = |p: &str| {
            judge(
                "Read",
                &json!({ "file_path": p }),
                &context,
                &Allowances::default(),
            )
        };
        assert!(denied(read(&session.join("link/key").to_string_lossy())));
        // `link/..` leaves the target's parent, not the session folder.
        assert!(!matches!(
            read(&session.join("link/../x").to_string_lossy()),
            Verdict::Allow
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hosts_are_read_like_a_browser() {
        for (url, want) in [
            ("https://A.kr:443/x", Some("a.kr")),
            ("http://a.kr", Some("a.kr")),
            ("https://a.kr@evil.kr/y", Some("evil.kr")),
            ("https://evil.kr\\@a.kr/", Some("evil.kr")),
            ("https://a.kr?x=@b", Some("a.kr")),
            ("https://[::1]:80/", Some("::1")),
            ("file:///etc/hosts", None),
            ("ftp://a.kr", None),
            ("https:///x", None),
            ("HTTPS://a.kr", None),
        ] {
            assert_eq!(web_host(url).as_deref(), want, "{url}");
        }
    }

    #[test]
    fn session_allowances() {
        let context = ctx();
        let mut allow = Allowances::default();
        remember(
            "WebFetch",
            &json!({ "url": "https://A.kr:8443/x" }),
            &context,
            &mut allow,
        );
        remember("WebSearch", &json!({}), &context, &mut allow);
        remember(
            "Read",
            &json!({ "file_path": "/nx/docs/Dir" }),
            &context,
            &mut allow,
        );
        let check = |tool: &str, input: Value| judge(tool, &input, &context, &allow);
        assert_eq!(
            check("WebFetch", json!({ "url": "http://a.kr/other" })),
            Verdict::Allow
        );
        assert_eq!(
            check("WebFetch", json!({ "url": "https://a.kr@evil.kr/" })),
            Verdict::Ask
        );
        assert_eq!(
            check("WebFetch", json!({ "url": "https://evil.kr\\@a.kr/" })),
            Verdict::Ask
        );
        assert_eq!(
            check("WebFetch", json!({ "url": "file://a.kr/x" })),
            Verdict::Ask
        );
        assert_eq!(check("WebSearch", json!({})), Verdict::Allow);
        assert_eq!(
            check("Read", json!({ "file_path": "/nx/docs/dir/a.txt" })),
            Verdict::Allow
        );
        assert_eq!(
            check("Read", json!({ "file_path": "/nx/docs/dir2/a.txt" })),
            Verdict::Ask
        );
        assert_eq!(
            check("Read", json!({ "file_path": "/nx/docs" })),
            Verdict::Ask
        );
    }

    #[test]
    fn only_opening_is_remembered() {
        let context = ctx();
        let mut allow = Allowances::default();
        let open = json!({ "action": "open", "path": "/nx/Docs/A.hwpx" });
        let overwrite =
            json!({ "action": "save_as", "path": "/nx/docs/a.hwpx", "overwrite": true });
        let discard = json!({ "action": "close", "discard": true, "docId": "d" });
        assert!(can_remember(OPEN, &open));
        assert!(!can_remember(OPEN, &overwrite));
        assert!(!can_remember(OPEN, &discard));
        assert!(can_remember("WebFetch", &json!({})));
        for input in [&overwrite, &discard, &open] {
            remember(OPEN, input, &context, &mut allow);
        }
        let again = json!({ "action": "open", "path": "/nx/docs/a.hwpx" });
        assert_eq!(judge(OPEN, &again, &context, &allow), Verdict::Allow);
        assert_eq!(judge(OPEN, &overwrite, &context, &allow), Verdict::Ask);
        assert_eq!(judge(OPEN, &discard, &context, &allow), Verdict::Ask);
        assert_eq!(allow.open_paths.len(), 1);
    }

    #[test]
    fn grants_are_single_use_per_call() {
        let mut permits = Permits::new(ctx());
        let save =
            json!({ "action": "save_as", "path": "/nx/a.hwpx", "overwrite": true, "docId": "d1" });
        let other_doc =
            json!({ "action": "save_as", "path": "/nx/a.hwpx", "overwrite": true, "docId": "d2" });
        permits.grant(OPEN, &save);
        permits.grant(OPEN, &json!({ "action": "list" }));
        permits.grant("WebFetch", &json!({}));
        assert!(!permits.take_grant(OPEN, &other_doc));
        assert!(!permits.take_grant(OPEN, &json!({ "action": "list" })));
        assert!(permits.take_grant(OPEN, &save));
        assert!(!permits.take_grant(OPEN, &save));
        permits.grant(OPEN, &save);
        permits.clear_grants();
        assert!(!permits.take_grant(OPEN, &save));
    }
}
