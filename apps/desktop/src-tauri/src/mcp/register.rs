//! "다른 AI 앱에 연결": 에이전트 설정 파일의 `doorwest` MCP 항목과 사용 스킬.
//!
//! 남의 파일이므로 우리 항목만 고치고, 같은 이름을 다른 프로그램이 쓰면 덮지 않는다
//! (occupied). 읽을 수 없거나 모호하면 쓰지 않는다.
//!
//! 설정 자리:
//! - Claude Code: `~/.claude.json`(`CLAUDE_CONFIG_DIR`이면 그 안) `mcpServers`
//! - Codex: `$CODEX_HOME|~/.codex`/`config.toml` `[mcp_servers.<이름>]`
//! - Antigravity(agy): `~/.gemini/config/mcp_config.json` `mcpServers`
// 출처: stablyai/orca src/main/mcp-servers/agent-configs/agent-mcp-config-locations.ts (MIT)
//!
//! 스킬 자리: Claude `~/.claude/skills`, Codex `~/.agents/skills`, agy `~/.gemini/config/skills`.
// 출처: stablyai/orca src/shared/skills/installation/skill-install-providers.ts (MIT)

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};

use super::relay::STDIO_FLAG;
use crate::agent::env::system_env;
use crate::agent::locate::{file_names, join_slashed, search_dirs};

const NAME: &str = "doorwest";
const SKILL: &str = include_str!("../../resources/skills/doorwest/SKILL.md");
/// 이 표시가 있는 SKILL.md만 우리 것으로 보고 고치거나 지운다.
const SKILL_MARKER: &str = "<!-- doorwest-skill:";

#[derive(Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
    Agy,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Agy];

    pub fn from_id(id: &str) -> Option<Agent> {
        Agent::ALL.into_iter().find(|a| a.id() == id)
    }

    fn id(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Agy => "agy",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Agy => "Antigravity",
        }
    }
}

/// 사용자의 환경(시험에서는 임시 HOME).
pub struct Env {
    pub home: PathBuf,
    pub claude_config_dir: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    /// CLI를 찾을 폴더.
    pub bin_dirs: Vec<PathBuf>,
    /// 설정에 적을 우리 실행 파일.
    pub exe: PathBuf,
}

impl Env {
    pub fn system() -> Option<Env> {
        let var = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        // Windows의 GUI 앱과 MCP 클라이언트에는 HOME이 없다.
        let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
        Some(Env {
            claude_config_dir: var("CLAUDE_CONFIG_DIR"),
            codex_home: var("CODEX_HOME"),
            bin_dirs: bin_dirs(&home),
            exe: std::env::current_exe().ok()?,
            home,
        })
    }

    fn config_file(&self, agent: Agent) -> PathBuf {
        match agent {
            Agent::Claude => self
                .claude_config_dir
                .as_ref()
                .unwrap_or(&self.home)
                .join(".claude.json"),
            Agent::Codex => self.codex_dir().join("config.toml"),
            Agent::Agy => join_slashed(&self.home, ".gemini/config/mcp_config.json"),
        }
    }

    fn codex_dir(&self) -> PathBuf {
        self.codex_home
            .clone()
            .unwrap_or_else(|| self.home.join(".codex"))
    }

    fn claude_dir(&self) -> PathBuf {
        self.claude_config_dir
            .clone()
            .unwrap_or_else(|| self.home.join(".claude"))
    }

    fn skill_file(&self, agent: Agent) -> PathBuf {
        match agent {
            Agent::Claude => self.claude_dir().join("skills"),
            Agent::Codex => join_slashed(&self.home, ".agents/skills"),
            Agent::Agy => join_slashed(&self.home, ".gemini/config/skills"),
        }
        .join(NAME)
        .join("SKILL.md")
    }

    fn installed(&self, agent: Agent) -> bool {
        let (dirs, cli) = match agent {
            Agent::Claude => (vec![self.claude_dir()], "claude"),
            Agent::Codex => (vec![self.codex_dir()], "codex"),
            // ~/.gemini만으로는 Gemini CLI와 가르지 못한다.
            Agent::Agy => (
                vec![
                    join_slashed(&self.home, ".gemini/antigravity-cli"),
                    join_slashed(&self.home, ".gemini/antigravity"),
                ],
                "agy",
            ),
        };
        self.config_file(agent).is_file() && agent != Agent::Agy
            || dirs.iter().any(|d| d.is_dir())
            || self
                .bin_dirs
                .iter()
                .any(|d| file_names(cli).iter().any(|name| d.join(name).is_file()))
    }
}

/// GUI 앱의 PATH에는 없는 설치 자리를 더한다.
fn bin_dirs(home: &Path) -> Vec<PathBuf> {
    if cfg!(windows) {
        return search_dirs(&system_env(), home);
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.extend(
        [
            ".local/bin",
            ".npm-global/bin",
            ".volta/bin",
            ".bun/bin",
            ".asdf/shims",
            ".local/share/mise/shims",
        ]
        .map(|d| home.join(d)),
    );
    if let Ok(versions) = fs::read_dir(home.join(".nvm/versions/node")) {
        dirs.extend(versions.flatten().map(|v| v.path().join("bin")));
    }
    dirs
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    NotInstalled,
    Available,
    Connected,
    Outdated,
    Occupied,
    /// 설정 파일을 읽을 수 없다. 건드리지 않는다.
    Unreadable,
}

#[derive(Debug, Serialize)]
pub struct AgentStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub status: State,
    pub config: String,
}

/// 화면이 문구를 고르는 코드.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Failure {
    UnknownAgent,
    Occupied,
    /// 읽지 못했거나 안전하게 고칠 수 없는 모양.
    Unreadable,
    /// 읽고 쓰는 사이에 다른 프로그램이 바꿨다.
    Changed,
    Write,
    /// DMG에서 바로 실행 중이라 실행 파일 자리가 곧 사라진다.
    Translocated,
    /// 연결은 했지만 스킬 자리에 다른 파일이 있거나 쓰지 못했다.
    Skill,
}

/// 설정 파일에 든 `doorwest` 항목이 어떤 것인가.
#[derive(PartialEq)]
enum Entry {
    Absent,
    Current,
    Stale,
    Foreign,
}

fn classify(env: &Env, command: Option<&str>, args: Option<Vec<&str>>) -> Entry {
    let ours = command.is_some_and(|c| {
        Path::new(c)
            .file_name()
            .zip(env.exe.file_name())
            .is_some_and(|(a, b)| same_file_text(a, b))
    }) && args.is_some_and(|a| a == [STDIO_FLAG]);
    match ours {
        false => Entry::Foreign,
        true if command.is_some_and(|c| same_file_text(c.as_ref(), env.exe.as_os_str())) => {
            Entry::Current
        }
        true => Entry::Stale,
    }
}

/// 같은 파일 이름·경로인가. Windows는 대소문자를 가리지 않는다.
fn same_file_text(a: &OsStr, b: &OsStr) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

// ── 파일 ───────────────────────────────────────
/// 없으면 None. 읽지 못하면 오류(없는 셈 치고 덮지 않는다).
fn read(path: &Path) -> Result<Option<String>, Failure> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Failure::Unreadable),
    }
}

/// 원자적으로 갈아끼운다. 처음 고치기 전에 `<파일>.doorwest-backup`을 한 번 남긴다.
/// 링크면 가리키는 파일을 고치고, 권한은 그대로(새 파일은 0600).
fn write(path: &Path, before: Option<&str>, after: &str) -> Result<(), Failure> {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = real.parent().ok_or(Failure::Write)?;
    fs::create_dir_all(dir).map_err(|_| Failure::Write)?;
    let file_name = real.file_name().ok_or(Failure::Write)?.to_string_lossy();
    if before.is_some() {
        let backup = dir.join(format!("{file_name}.doorwest-backup"));
        if !backup.exists() {
            fs::copy(&real, &backup).map_err(|_| Failure::Write)?;
        }
    }
    let tmp = dir.join(format!(".{file_name}.doorwest-{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        if let Ok(meta) = fs::metadata(&real) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(after.as_bytes())?;
        file.sync_all()
    })()
    .map_err(|_| Failure::Write)
    .and_then(|()| {
        if read(path)?.as_deref() != before {
            return Err(Failure::Changed);
        }
        fs::rename(&tmp, &real).map_err(|_| Failure::Write)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

// ── JSON(Claude·agy) ──────────────────────────
/// 최상위 객체. 빈 파일은 빈 객체로 본다(agy가 0바이트 파일을 만든다).
fn json_root(text: Option<&str>) -> Result<Map<String, Value>, Failure> {
    match text.map(str::trim) {
        None | Some("") => Ok(Map::new()),
        Some(text) => match serde_json::from_str(text) {
            Ok(Value::Object(root)) => Ok(root),
            _ => Err(Failure::Unreadable),
        },
    }
}

fn json_entry(env: &Env, root: &Map<String, Value>) -> Result<Entry, Failure> {
    let Some(servers) = root.get("mcpServers") else {
        return Ok(Entry::Absent);
    };
    let servers = servers.as_object().ok_or(Failure::Unreadable)?;
    let Some(entry) = servers.get(NAME) else {
        return Ok(Entry::Absent);
    };
    if entry.get("url").is_some() {
        return Ok(Entry::Foreign);
    }
    let args = entry["args"]
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect());
    Ok(classify(env, entry["command"].as_str(), args))
}

/// `mcpServers.doorwest`만 넣거나(Some) 뺀(None) 새 글.
fn json_edit(agent: Agent, before: Option<&str>, command: Option<&str>) -> Result<String, Failure> {
    let mut root = json_root(before)?;
    let servers = root
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or(Failure::Unreadable)?;
    match command {
        Some(command) => {
            // 사용자가 우리 항목에 더한 키(env 등)는 남긴다.
            let entry = servers
                .entry(NAME)
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or(Failure::Unreadable)?;
            if agent == Agent::Claude {
                entry.insert("type".into(), json!("stdio"));
            }
            entry.insert("command".into(), json!(command));
            entry.insert("args".into(), json!([STDIO_FLAG]));
        }
        None => {
            servers.shift_remove(NAME);
        }
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|_| Failure::Write)?;
    if before.is_none_or(|b| b.ends_with('\n') || b.is_empty()) {
        text.push('\n');
    }
    Ok(text)
}

// ── TOML(Codex) ───────────────────────────────
fn toml_root(text: &str) -> Result<toml::Table, Failure> {
    toml::from_str(text).map_err(|_| Failure::Unreadable)
}

fn toml_entry(env: &Env, root: &toml::Table) -> Result<Entry, Failure> {
    let Some(servers) = root.get("mcp_servers") else {
        return Ok(Entry::Absent);
    };
    let servers = servers.as_table().ok_or(Failure::Unreadable)?;
    let Some(entry) = servers.get(NAME) else {
        return Ok(Entry::Absent);
    };
    if entry.get("url").is_some() {
        return Ok(Entry::Foreign);
    }
    let args = entry
        .get("args")
        .and_then(toml::Value::as_array)
        .and_then(|a| a.iter().map(toml::Value::as_str).collect());
    Ok(classify(
        env,
        entry.get("command").and_then(toml::Value::as_str),
        args,
    ))
}

/// 표 머리 줄이면 (배열 표가 아닐 때의) 키 경로.
fn header(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    if !line.starts_with('[') || line.starts_with("[[") {
        return None;
    }
    // 머리 한 줄만 따로 읽으면 따옴표·공백·주석을 파서가 풀어 준다.
    let mut table: toml::Table = toml::from_str(line).ok()?;
    let mut path = Vec::new();
    while let Some((key, value)) = table.into_iter().next() {
        path.push(key);
        match value {
            toml::Value::Table(inner) => table = inner,
            _ => return None,
        }
    }
    Some(path)
}

/// `[mcp_servers.doorwest]`(과 하위 표)가 차지하는 줄 구간. 끝의 빈 줄·주석은 다음 표의 것.
fn toml_blocks(lines: &[&str]) -> Vec<(bool, usize, usize)> {
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            let l = lines[i].trim();
            header(l).is_some() || (l.starts_with("[[") && l.contains("]]"))
        })
        .collect();
    starts
        .iter()
        .enumerate()
        .filter_map(|(n, &start)| {
            let path = header(lines[start])?;
            if path.len() < 2 || path[0] != "mcp_servers" || path[1] != NAME {
                return None;
            }
            let mut end = starts.get(n + 1).copied().unwrap_or(lines.len());
            while end > start + 1 {
                let l = lines[end - 1].trim();
                if !l.is_empty() && !l.starts_with('#') {
                    break;
                }
                end -= 1;
            }
            Some((path.len() == 2, start, end))
        })
        .collect()
}

/// 우리 표의 글 구간만 넣거나 고치거나(Some) 뺀(None) 새 글.
fn toml_edit(before: &str, command: Option<&str>) -> Result<String, Failure> {
    let original = toml_root(before)?;
    let present = original
        .get("mcp_servers")
        .and_then(|s| s.get(NAME))
        .is_some();
    let lines: Vec<&str> = before.split_inclusive('\n').collect();
    let blocks = toml_blocks(&lines);
    let newline = if before.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let quoted = command.map(|c| toml::Value::String(c.to_string()).to_string());

    let after = match (&quoted, present) {
        (Some(command), false) => {
            let mut text = before.to_string();
            if !text.is_empty() {
                if !text.ends_with('\n') {
                    text.push_str(newline);
                }
                text.push_str(newline);
            }
            text.push_str(&format!(
                "[mcp_servers.{NAME}]{newline}command = {command}{newline}args = [\"{STDIO_FLAG}\"]{newline}"
            ));
            text
        }
        (Some(command), true) => {
            // 우리 항목의 자리만 옮긴 것이므로 command 줄 하나만 바꾼다.
            let &(_, start, end) = blocks
                .iter()
                .find(|(main, ..)| *main)
                .ok_or(Failure::Unreadable)?;
            let at = (start + 1..end)
                .find(|&i| {
                    lines[i]
                        .split_once('=')
                        .is_some_and(|(key, _)| key.trim() == "command")
                })
                .ok_or(Failure::Unreadable)?;
            let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            out[at] = format!("command = {command}{newline}");
            out.concat()
        }
        (None, false) => before.to_string(),
        // inline 표·점 키로 적힌 항목은 구간이 없어 고치지 않는다.
        (None, true) if blocks.is_empty() => return Err(Failure::Unreadable),
        (None, true) => {
            let mut out: Vec<&str> = Vec::new();
            for (i, line) in lines.iter().enumerate() {
                if blocks
                    .iter()
                    .any(|&(_, start, end)| (start..end).contains(&i))
                {
                    continue;
                }
                // 구간을 뺀 자리에 빈 줄이 겹치지 않게.
                if line.trim().is_empty() && out.last().is_none_or(|l| l.trim().is_empty()) {
                    continue;
                }
                out.push(line);
            }
            while out.last().is_some_and(|l| l.trim().is_empty()) {
                out.pop();
            }
            out.concat()
        }
    };

    // 우리 항목 밖은 뜻이 하나도 바뀌지 않았고, 우리 항목은 바라던 모양이어야 쓴다.
    let changed = toml_root(&after)?;
    let others = |root: &toml::Table| {
        let mut root = root.clone();
        if let Some(servers) = root.get_mut("mcp_servers").and_then(|s| s.as_table_mut()) {
            servers.remove(NAME);
            if servers.is_empty() {
                root.remove("mcp_servers");
            }
        }
        root
    };
    let written = changed
        .get("mcp_servers")
        .and_then(|s| s.get(NAME))
        .map(|e| e.get("command").and_then(toml::Value::as_str));
    if others(&original) != others(&changed) || written != command.map(Some) {
        return Err(Failure::Unreadable);
    }
    Ok(after)
}

// ── 상태·연결·끊기 ────────────────────────────
fn entry_of(env: &Env, agent: Agent, text: Option<&str>) -> Result<Entry, Failure> {
    match agent {
        Agent::Codex => toml_entry(env, &toml_root(text.unwrap_or(""))?),
        _ => json_entry(env, &json_root(text)?),
    }
}

pub fn status(env: &Env, agent: Agent) -> AgentStatus {
    let path = env.config_file(agent);
    let entry = read(&path).and_then(|text| entry_of(env, agent, text.as_deref()));
    let status = match entry {
        Ok(Entry::Current) => State::Connected,
        Ok(Entry::Stale) => State::Outdated,
        Ok(Entry::Foreign) => State::Occupied,
        _ if !env.installed(agent) => State::NotInstalled,
        Ok(Entry::Absent) => State::Available,
        Err(_) => State::Unreadable,
    };
    AgentStatus {
        id: agent.id(),
        name: agent.name(),
        status,
        config: path.display().to_string(),
    }
}

fn set_entry(env: &Env, agent: Agent, command: Option<&str>) -> Result<(), Failure> {
    let path = env.config_file(agent);
    let before = read(&path)?;
    match entry_of(env, agent, before.as_deref())? {
        Entry::Foreign if command.is_some() => return Err(Failure::Occupied),
        // 남의 항목은 끊기에서도 그대로 둔다.
        Entry::Foreign | Entry::Absent if command.is_none() => return Ok(()),
        Entry::Current if command.is_some() => return Ok(()),
        _ => {}
    }
    let after = match agent {
        Agent::Codex => toml_edit(before.as_deref().unwrap_or(""), command)?,
        _ => json_edit(agent, before.as_deref(), command)?,
    };
    write(&path, before.as_deref(), &after)
}

/// 우리 표시가 있는 파일인가. 없는 자리는 None.
fn skill_is_ours(path: &Path) -> Option<bool> {
    let meta = path.symlink_metadata().ok()?;
    Some(meta.is_file() && fs::read_to_string(path).is_ok_and(|text| text.contains(SKILL_MARKER)))
}

fn install_skill(env: &Env, agent: Agent) -> Result<(), Failure> {
    let path = env.skill_file(agent);
    if skill_is_ours(&path) == Some(false) {
        return Err(Failure::Skill);
    }
    let dir = path.parent().ok_or(Failure::Skill)?;
    fs::create_dir_all(dir)
        .and_then(|()| fs::write(&path, SKILL))
        .map_err(|_| Failure::Skill)
}

fn remove_skill(env: &Env, agent: Agent) -> Result<(), Failure> {
    let path = env.skill_file(agent);
    if skill_is_ours(&path) != Some(true) {
        return Ok(());
    }
    fs::remove_file(&path).map_err(|_| Failure::Skill)?;
    // 사용자가 더한 파일이 있으면 폴더는 남는다.
    if let Some(dir) = path.parent() {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}

pub fn connect(env: &Env, agent: Agent) -> Result<(), Failure> {
    let command = env.exe.to_str().ok_or(Failure::Write)?;
    if command.contains("/AppTranslocation/") {
        return Err(Failure::Translocated);
    }
    set_entry(env, agent, Some(command))?;
    install_skill(env, agent)
}

pub fn disconnect(env: &Env, agent: Agent) -> Result<(), Failure> {
    // 남의 `doorwest` 항목이 있는 에이전트에서는 아무것도 지우지 않는다.
    if status(env, agent).status == State::Occupied {
        return Err(Failure::Occupied);
    }
    set_entry(env, agent, None)?;
    remove_skill(env, agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/Applications/DoorWest.app/Contents/MacOS/doorwest-desktop";

    struct Temp(Env);

    impl Temp {
        fn new(name: &str) -> Temp {
            let home = std::env::temp_dir().join(format!("dw-reg-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(&home).unwrap();
            Temp(Env {
                home,
                claude_config_dir: None,
                codex_home: None,
                bin_dirs: Vec::new(),
                exe: PathBuf::from(EXE),
            })
        }

        fn put(&self, agent: Agent, text: &str) {
            let path = self.0.config_file(agent);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn get(&self, agent: Agent) -> String {
            fs::read_to_string(self.0.config_file(agent)).unwrap()
        }

        fn state(&self, agent: Agent) -> State {
            status(&self.0, agent).status
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.home);
        }
    }

    const CLAUDE: &str = "{\n  \"zeta\": 1,\n  \"cost\": 0.30000000000000004,\n  \"mcpServers\": {\n    \"other\": {\n      \"command\": \"x\"\n    }\n  },\n  \"alpha\": \"한글\"\n}";

    #[test]
    fn json_connect_and_disconnect_keep_the_rest() {
        for agent in [Agent::Claude, Agent::Agy] {
            let t = Temp::new(&format!("json-{}", agent.id()));
            t.put(agent, CLAUDE);
            connect(&t.0, agent).unwrap();
            assert_eq!(t.state(agent), State::Connected);
            let v: Value = serde_json::from_str(&t.get(agent)).unwrap();
            assert_eq!(v["mcpServers"]["doorwest"]["command"], EXE);
            assert_eq!(v["mcpServers"]["doorwest"]["args"], json!(["--mcp-stdio"]));
            assert_eq!(
                v["mcpServers"]["doorwest"]["type"].as_str(),
                (agent == Agent::Claude).then_some("stdio")
            );
            let backup = t.0.config_file(agent).to_string_lossy().into_owned() + ".doorwest-backup";
            assert_eq!(fs::read_to_string(&backup).unwrap(), CLAUDE);
            assert!(t.0.skill_file(agent).is_file());
            disconnect(&t.0, agent).unwrap();
            assert_eq!(t.get(agent), CLAUDE);
            assert!(!t.0.skill_file(agent).exists());
            // 백업은 첫 변경 전의 것 하나.
            assert_eq!(fs::read_to_string(&backup).unwrap(), CLAUDE);
        }
    }

    #[test]
    fn empty_or_missing_json_is_created() {
        let t = Temp::new("empty");
        t.put(Agent::Agy, "");
        connect(&t.0, Agent::Agy).unwrap();
        assert_eq!(t.state(Agent::Agy), State::Connected);
        connect(&t.0, Agent::Claude).unwrap();
        assert_eq!(t.state(Agent::Claude), State::Connected);
    }

    const CODEX: &str = "model = \"m\" # keep\n\n[mcp_servers.other]\ncommand = \"x\"\n\n# about projects\n[projects.\"/a b\"]\ntrust_level = \"trusted\"\n";

    #[test]
    fn toml_connect_and_disconnect_keep_the_rest() {
        let t = Temp::new("toml");
        t.put(Agent::Codex, CODEX);
        connect(&t.0, Agent::Codex).unwrap();
        assert_eq!(t.state(Agent::Codex), State::Connected);
        let text = t.get(Agent::Codex);
        assert!(text.starts_with(CODEX), "{text}");
        assert!(text.ends_with(&format!(
            "[mcp_servers.doorwest]\ncommand = \"{EXE}\"\nargs = [\"--mcp-stdio\"]\n"
        )));
        assert!(t.0.home.join(".agents/skills/doorwest/SKILL.md").is_file());
        disconnect(&t.0, Agent::Codex).unwrap();
        assert_eq!(t.get(Agent::Codex), CODEX);
    }

    #[test]
    fn toml_outdated_changes_only_the_command_and_disconnect_takes_subtables() {
        let t = Temp::new("toml-old");
        let old = "[mcp_servers.doorwest]\ncommand = \"/old/doorwest-desktop\"\nargs = [\"--mcp-stdio\"]\nstartup_timeout_sec = 60\n\n[mcp_servers.doorwest.env]\nA = \"1\"\n\n# next\n[profiles.p]\nmodel = \"m\"\n";
        t.put(Agent::Codex, old);
        assert_eq!(t.state(Agent::Codex), State::Outdated);
        connect(&t.0, Agent::Codex).unwrap();
        assert_eq!(
            t.get(Agent::Codex),
            old.replace("/old/doorwest-desktop", EXE)
        );
        disconnect(&t.0, Agent::Codex).unwrap();
        assert_eq!(t.get(Agent::Codex), "# next\n[profiles.p]\nmodel = \"m\"\n");
    }

    #[test]
    fn json_outdated_keeps_extra_keys() {
        let t = Temp::new("json-old");
        t.put(
            Agent::Claude,
            r#"{"mcpServers":{"doorwest":{"command":"/old/doorwest-desktop","args":["--mcp-stdio"],"env":{"A":"1"}}}}"#,
        );
        assert_eq!(t.state(Agent::Claude), State::Outdated);
        connect(&t.0, Agent::Claude).unwrap();
        let v: Value = serde_json::from_str(&t.get(Agent::Claude)).unwrap();
        assert_eq!(v["mcpServers"]["doorwest"]["env"]["A"], "1");
        assert_eq!(v["mcpServers"]["doorwest"]["command"], EXE);
    }

    #[test]
    fn occupied_is_never_touched() {
        let t = Temp::new("occupied");
        let cases = [
            (
                Agent::Claude,
                r#"{"mcpServers":{"doorwest":{"command":"node","args":["x.js"]}}}"#,
            ),
            (
                Agent::Agy,
                r#"{"mcpServers":{"doorwest":{"serverUrl":"http://x"}}}"#,
            ),
            (Agent::Codex, "[mcp_servers.doorwest]\nurl = \"http://x\"\n"),
        ];
        for (agent, text) in cases {
            t.put(agent, text);
            assert_eq!(t.state(agent), State::Occupied);
            assert_eq!(connect(&t.0, agent), Err(Failure::Occupied));
            assert_eq!(disconnect(&t.0, agent), Err(Failure::Occupied));
            assert_eq!(t.get(agent), text);
            assert!(!t.0.skill_file(agent).exists());
        }
    }

    #[test]
    fn broken_or_ambiguous_files_are_refused() {
        let t = Temp::new("broken");
        for (agent, text) in [(Agent::Claude, "{ \"a\": "), (Agent::Codex, "a = [")] {
            t.put(agent, text);
            fs::create_dir_all(t.0.claude_dir()).unwrap();
            assert_eq!(t.state(agent), State::Unreadable);
            assert_eq!(connect(&t.0, agent), Err(Failure::Unreadable));
            assert_eq!(t.get(agent), text);
        }
        // 우리 것이지만 inline 표라 글 구간을 가를 수 없다.
        let inline = "[mcp_servers]\ndoorwest = { command = \"/old/doorwest-desktop\", args = [\"--mcp-stdio\"] }\n";
        t.put(Agent::Codex, inline);
        assert_eq!(connect(&t.0, Agent::Codex), Err(Failure::Unreadable));
        assert_eq!(disconnect(&t.0, Agent::Codex), Err(Failure::Unreadable));
        assert_eq!(t.get(Agent::Codex), inline);
    }

    #[test]
    fn foreign_skill_is_kept() {
        let t = Temp::new("skill");
        let path = t.0.skill_file(Agent::Claude);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "mine").unwrap();
        assert_eq!(connect(&t.0, Agent::Claude), Err(Failure::Skill));
        assert_eq!(t.state(Agent::Claude), State::Connected);
        disconnect(&t.0, Agent::Claude).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "mine");
        assert!(SKILL.contains(SKILL_MARKER) && SKILL.starts_with("---\nname: doorwest\n"));
    }

    #[test]
    fn installed_is_by_folder_or_cli_and_homes_move() {
        let mut t = Temp::new("detect");
        for agent in Agent::ALL {
            assert_eq!(t.state(agent), State::NotInstalled);
        }
        let bin = t.0.home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(&file_names("agy")[0]), "").unwrap();
        t.0.bin_dirs.push(bin);
        assert_eq!(t.state(Agent::Agy), State::Available);
        t.0.codex_home = Some(t.0.home.join("codex-home"));
        fs::create_dir_all(t.0.home.join("codex-home")).unwrap();
        assert_eq!(t.state(Agent::Codex), State::Available);
        connect(&t.0, Agent::Codex).unwrap();
        assert!(t.0.home.join("codex-home/config.toml").is_file());
    }

    #[test]
    fn translocated_app_is_refused() {
        let mut t = Temp::new("transloc");
        t.0.exe =
            PathBuf::from("/private/var/folders/x/AppTranslocation/y/d/A.app/Contents/MacOS/a");
        assert_eq!(connect(&t.0, Agent::Claude), Err(Failure::Translocated));
    }
}
