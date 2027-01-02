//! 터미널: CLI를 대화형 화면 그대로 PTY에 띄우고 패널의 터미널에 잇는다.
//! 문서는 A·B 단계와 같은 MCP 서버·세션 토큰·앱 정책으로만 만진다.
//!
//! 지금 띄우는 것은 Claude Code 대화형 화면 하나다. 설정은 세션 폴더의 파일만 읽는다
//! (`--setting-sources ""`, `--strict-mcp-config`). 로그인은 A 단계와 같은 설정 폴더의 것을 쓴다.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;

use super::catalog::AgentKind;
use super::launch::{self, Language};
use super::locate::Located;
use super::policy::{self, Context, Permits, Verdict, MCP_PREFIX};
use super::protocol::summary;
use super::pty::{Event, Launch, Pty, Sink};
use super::session::PID_FILE;
use super::{env, AgentState};
use crate::log_dw;
use crate::mcp::{Gate, GateFuture, TERMINAL};

/// 앱 카드의 답을 기다리는 시간.
const GATE_WAIT: Duration = Duration::from_secs(240);
const CARD_PREFIX: &str = "term-";
/// 화면이 그리는 터미널은 xterm.js다.
const TERM: [(&str, &str); 2] = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
/// 내장 도구. 명령 실행과 파일 쓰기는 없다.
const TOOLS: &str = "Read,Glob,Grep,WebSearch,WebFetch,AskUserQuestion,TodoWrite";

type Emit = Box<dyn Fn(&str, Value) + Send + Sync>;

struct Held {
    tool: String,
    input: Value,
    reply: oneshot::Sender<bool>,
}

/// 터미널 세션의 문. CLI가 화면에서 물었는지와 상관없이 앱 정책으로 판정한다.
pub struct TermGate {
    permits: Mutex<Permits>,
    held: Mutex<BTreeMap<String, Held>>,
    next: AtomicU64,
    emit: Emit,
    pty: OnceLock<Arc<Pty>>,
}

impl TermGate {
    fn new(context: Context, emit: Emit) -> Self {
        TermGate {
            permits: Mutex::new(Permits::new(context)),
            held: Mutex::default(),
            next: AtomicU64::new(1),
            emit,
            pty: OnceLock::new(),
        }
    }

    /// `Err`: 바로 난 답, `Ok`: 사용자의 답을 기다린다.
    fn judge(&self, name: &str, args: &Value) -> Result<(String, oneshot::Receiver<bool>), bool> {
        let tool = format!("{MCP_PREFIX}{name}");
        // 프로세스가 없거나 끝난 세션의 토큰.
        if self.pty.get().is_none_or(|p| p.dead()) {
            return Err(false);
        }
        match self.permits.lock().unwrap().judge(&tool, args) {
            Verdict::Allow => return Err(true),
            Verdict::Ask => {}
            Verdict::Deny(_) | Verdict::Question => return Err(false),
        }
        let id = format!("{CARD_PREFIX}{}", self.next.fetch_add(1, Ordering::SeqCst));
        let (reply, answer) = oneshot::channel();
        let card = json!({
            "requestId": id, "tool": name, "summary": summary(&tool, args),
            "sessionScope": policy::can_remember(&tool, args),
        });
        let held = Held {
            tool,
            input: args.clone(),
            reply,
        };
        self.held.lock().unwrap().insert(id.clone(), held);
        if let Some(pty) = self.pty.get() {
            pty.change(|t| t.hold());
        }
        (self.emit)("term-permission", card);
        Ok((id, answer))
    }

    /// 카드를 닫고 상태를 되돌린다. 답했든 시간이 지났든 한 번만.
    fn close(&self, id: &str) -> Option<Held> {
        let held = self.held.lock().unwrap().remove(id)?;
        if let Some(pty) = self.pty.get() {
            pty.change(|t| t.release(Instant::now()));
        }
        Some(held)
    }

    /// 카드의 답. 이미 닫힌 요청이면 false.
    fn answer(&self, id: &str, allow: bool, session_scope: bool) -> bool {
        let Some(held) = self.close(id) else {
            return false;
        };
        if allow && session_scope {
            self.permits
                .lock()
                .unwrap()
                .remember(&held.tool, &held.input);
        }
        held.reply.send(allow).is_ok()
    }
}

/// 토큰에 붙는 문(세션이 끝나면 토큰째 닫힌다).
struct Door(Arc<TermGate>);

/// 기다리던 호출이 어떻게 끝나든(답·시간 초과·연결 끊김) 카드를 닫는다.
struct Card(Arc<TermGate>, String);

impl Drop for Card {
    fn drop(&mut self) {
        if self.0.close(&self.1).is_some() {
            (self.0.emit)("term-permission-closed", json!({ "requestId": self.1 }));
        }
    }
}

impl Gate for Door {
    fn allow(&self, name: &str, args: &Value) -> GateFuture {
        let waiting = self.0.judge(name, args);
        let gate = self.0.clone();
        Box::pin(async move {
            match waiting {
                Ok((id, answer)) => {
                    let _card = Card(gate, id);
                    matches!(tokio::time::timeout(GATE_WAIT, answer).await, Ok(Ok(true)))
                }
                Err(now) => now,
            }
        })
    }

    fn mail_name(&self) -> &'static str {
        TERMINAL
    }
}

/// `claude` 대화형 화면의 인자. 토큰과 문서 경로는 싣지 않는다.
fn args(dir: &Path) -> Vec<String> {
    let file = |name: &str| dir.join(name).to_string_lossy().into_owned();
    [
        "--restricted",
        "--setting-sources",
        "",
        "--tools",
        TOOLS,
        "--strict-mcp-config",
        "--mcp-config",
        &file(launch::MCP_FILE),
        "--settings",
        &file(launch::SETTINGS_FILE),
        "--permission-mode",
        "manual",
        "--append-system-prompt-file",
        &file(launch::SYSTEM_FILE),
    ]
    .map(String::from)
    .to_vec()
}

/// 문서 도구는 CLI가 화면에서 다시 묻지 않게 한다. 위험한 호출은 앱의 문(TermGate)이 묻는다.
fn settings(ruled: &[PathBuf], secrets: &[PathBuf]) -> Value {
    let mut settings = launch::settings(ruled, secrets, &[]);
    // 대화형 화면은 `Write(경로)` 규칙을 "맞는 일이 없다"고 줄마다 알린다. 쓰기 도구는 켜지 않고,
    // 파일 고치기는 `Edit(경로)` 규칙이 막는다.
    if let Some(deny) = settings["permissions"]["deny"].as_array_mut() {
        deny.retain(|rule| !rule.as_str().is_some_and(|r| r.starts_with("Write(")));
    }
    settings["permissions"]["allow"] = json!(["mcp__doorwest"]);
    settings
}

/// 끝난 세션의 토큰·pid 파일을 지운다. 같은 폴더를 새 터미널이 이미 쓰면 둔다.
fn discard(dir: &Path, token: &str) {
    let mcp = dir.join(launch::MCP_FILE);
    if fs::read_to_string(&mcp).is_ok_and(|body| body.contains(token)) {
        let _ = fs::remove_file(mcp);
        let _ = fs::remove_file(dir.join(PID_FILE));
    }
}

/// 앱 실행마다 제 터미널 폴더를 잡는다. 늘 첫 자리부터라 혼자 도는 앱은 같은 폴더를 써서 CLI의
/// "이 폴더를 믿습니까"에 한 번만 답하면 되고, 다른 실행이 잡고 있으면 다음 번호로 간다.
/// 잠금은 프로세스가 끝나면 풀린다.
fn claim_dir(sessions: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    fs::create_dir_all(sessions)?;
    for slot in 1..=64 {
        let name = match slot {
            1 => "terminal".to_string(),
            n => format!("terminal-{n}"),
        };
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(sessions.join(format!("{name}.lock")))?;
        if lock.try_lock().is_ok() {
            return Ok((sessions.join(name), lock));
        }
    }
    Err(std::io::ErrorKind::WouldBlock.into())
}

fn system_prompt(language: Language, doc: Option<&str>) -> String {
    let mut text = launch::system_prompt(language);
    text.push_str(
        "\n# Terminal session\n\nThis is an interactive terminal: messages carry no <doorwest_context> block. \
         Call open_documents with action \"list\" to find documents.",
    );
    // docId는 영숫자와 `-`뿐이다(그 밖의 글자가 지침에 섞이지 않게 본다).
    let plain = |d: &&str| d.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if let Some(doc) = doc.filter(plain) {
        text.push_str(&format!(
            " The document on screen when this terminal opened has docId {doc}."
        ));
    }
    text.push('\n');
    text
}

fn child_env(
    base: &[(String, String)],
    program: &Path,
    config: Option<&Path>,
) -> Vec<(String, String)> {
    let mut vars = env::child_env(base, program);
    let mut set = |name: &str, value: String| {
        vars.retain(|(k, _)| k != name);
        vars.push((name.into(), value));
    };
    for (name, value) in TERM {
        set(name, value.into());
    }
    if let Some(dir) = config {
        set("CLAUDE_CONFIG_DIR", dir.to_string_lossy().into_owned());
    }
    // GUI 앱은 LANG이 비어 있어 한글이 깨진다.
    if !base
        .iter()
        .any(|(k, v)| (k == "LANG" || k == "LC_ALL") && !v.is_empty())
    {
        set("LANG", "en_US.UTF-8".into());
    }
    vars
}

pub struct Terminal {
    pty: Arc<Pty>,
    gate: Arc<TermGate>,
}

impl Terminal {
    pub fn stop(&self) {
        self.pty.kill();
    }

    /// 앱 종료: 기다렸다가 확실히 끝낸다.
    pub fn kill_now(&self) {
        self.pty.kill();
        std::thread::sleep(Duration::from_millis(300));
        crate::proc::signal_group(self.pty.pid(), crate::proc::SIGKILL);
    }
}

pub(super) fn answer_card(
    state: &AgentState,
    id: &str,
    allow: bool,
    session: bool,
) -> Option<bool> {
    if !id.starts_with(CARD_PREFIX) {
        return None;
    }
    let terminal = state.terminal.lock().unwrap();
    Some(
        terminal
            .as_ref()
            .is_some_and(|t| t.gate.answer(id, allow, session)),
    )
}

#[allow(clippy::too_many_arguments)]
fn start(
    app: &AppHandle,
    id: u64,
    cols: u16,
    rows: u16,
    profile: Option<String>,
    doc: Option<String>,
    language: Language,
) -> Result<(), String> {
    let state = app.state::<AgentState>();
    let mut slot = state.terminal.lock().unwrap();
    if let Some(old) = slot.take() {
        old.stop();
    }
    let kind = AgentKind::Claude;
    let program = match state.locate(kind) {
        Located::Ready { path, .. } => path,
        Located::NeedsUpdate { .. } => return Err("needs-update".into()),
        Located::NotInstalled => return Err("not-installed".into()),
    };
    let config = state.profile(kind, profile.as_deref())?.map(|p| p.dir);
    let crashed = |e: std::io::Error| {
        log_dw(&format!("terminal start failed: {e}"));
        "crashed".to_string()
    };
    let dir = match state.terminal_dir.get() {
        Some((dir, _)) => dir.clone(),
        // `terminal` 잠금을 쥔 채라 두 번 잡지 않는다.
        None => {
            let claimed = claim_dir(&state.sessions()).map_err(crashed)?;
            state.terminal_dir.get_or_init(|| claimed).0.clone()
        }
    };
    fs::create_dir_all(&dir).map_err(crashed)?;
    let (judged, ruled) = state.guards();
    let secrets = vec![dir.join(launch::MCP_FILE)];
    let context = Context {
        session_dir: dir.clone(),
        protected: judged,
        secrets: secrets.clone(),
        readable: Vec::new(),
    };
    let emitter = app.clone();
    let gate = Arc::new(TermGate::new(
        context,
        Box::new(move |event, mut payload| {
            payload["id"] = id.into();
            let _ = emitter.emit_to("main", event, payload);
        }),
    ));
    let (url, token) = crate::mcp::open_session(app, Arc::new(Door(gate.clone())))
        .ok_or_else(|| "crashed".to_string())?;
    let write = || -> std::io::Result<()> {
        launch::prepare(&dir, &url, &token, language)?;
        let body = settings(&ruled, &secrets).to_string();
        launch::write_private(&dir.join(launch::SETTINGS_FILE), body.as_bytes())?;
        let system = system_prompt(language, doc.as_deref());
        launch::write_private(&dir.join(launch::SYSTEM_FILE), system.as_bytes())
    };
    write().map_err(crashed)?;
    let emitter = app.clone();
    let (ended_dir, ended_token) = (dir.clone(), token.clone());
    let sink: Sink = Arc::new(move |event| match event {
        Event::Output(bytes) => {
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            let _ = emitter.emit_to("main", "term-output", json!({ "id": id, "data": data }));
        }
        Event::State((phase, reason)) => {
            log_dw(&format!("terminal status={} reason={reason}", phase.id()));
            let payload = json!({ "id": id, "state": phase.id(), "reason": reason });
            let _ = emitter.emit_to("main", "term-status", payload);
        }
        Event::Exited(code) => {
            log_dw(&format!("terminal exited code={code:?}"));
            crate::mcp::close_session(&emitter, &ended_token);
            discard(&ended_dir, &ended_token);
        }
    });
    let vars = child_env(&env::system_env(), &program, config.as_deref());
    let launched = Pty::spawn(
        Launch {
            program: &program,
            args: &args(&dir),
            env: &vars,
            cwd: &dir,
            cols,
            rows,
        },
        sink,
    );
    let pty = launched.map_err(|e| {
        crate::mcp::close_session(app, &token);
        crashed(e)
    })?;
    let _ = fs::write(dir.join(PID_FILE), pty.pid().to_string());
    let _ = gate.pty.set(pty.clone());
    log_dw("terminal session start agent=claude");
    *slot = Some(Terminal { pty, gate });
    Ok(())
}

/// 새 터미널을 띄운다(있던 것은 끝낸다). `id`는 화면이 정해 지난 터미널의 늦은 알림을 거른다.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn term_start(
    app: AppHandle,
    id: u64,
    cols: u16,
    rows: u16,
    profile: Option<String>,
    doc_id: Option<String>,
    ui_lang: String,
) -> Result<(), String> {
    let language = Language::of("", &ui_lang);
    super::blocking(move || start(&app, id, cols, rows, profile, doc_id, language)).await
}

#[tauri::command]
pub fn term_write(state: State<'_, AgentState>, data: String) {
    if let Some(terminal) = state.terminal.lock().unwrap().as_ref() {
        terminal.pty.write(data.into_bytes());
    }
}

#[tauri::command]
pub fn term_resize(state: State<'_, AgentState>, cols: u16, rows: u16) {
    if let Some(terminal) = state.terminal.lock().unwrap().as_ref() {
        terminal.pty.resize(cols, rows);
    }
}

/// 프로세스 그룹째 끝낸다. 상태 알림은 끝난 뒤에 온다.
#[tauri::command]
pub fn term_stop(state: State<'_, AgentState>) {
    if let Some(terminal) = state.terminal.lock().unwrap().as_ref() {
        terminal.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> (Arc<TermGate>, Arc<Mutex<Vec<String>>>) {
        let cards = Arc::new(Mutex::new(Vec::new()));
        let seen = cards.clone();
        let context = Context {
            session_dir: PathBuf::from("/nx/s"),
            ..Context::default()
        };
        let gate = TermGate::new(
            context,
            Box::new(move |event, _| seen.lock().unwrap().push(event.to_string())),
        );
        (Arc::new(gate), cards)
    }

    fn live(gate: &TermGate) -> Arc<Pty> {
        let (program, args, env) = if cfg!(windows) {
            let system = std::env::var("SystemRoot").unwrap();
            let program = Path::new(&system).join(r"System32\PING.EXE");
            let args = ["-n", "30", "127.0.0.1"].map(String::from).to_vec();
            (program, args, crate::agent::env::system_env())
        } else {
            let args = ["-c", "sleep 30"].map(String::from).to_vec();
            (PathBuf::from("/bin/sh"), args, Vec::new())
        };
        let launch = Launch {
            program: &program,
            args: &args,
            env: &env,
            cwd: &std::env::temp_dir(),
            cols: 80,
            rows: 24,
        };
        let pty = Pty::spawn(launch, Arc::new(|_| {})).unwrap();
        let _ = gate.pty.set(pty.clone());
        pty
    }

    #[test]
    fn terminal_tokens_go_through_the_app_policy() {
        let (gate, cards) = gate();
        let open = json!({ "action": "open", "path": "/nx/other.hwpx" });
        assert_eq!(
            gate.judge("doc_write", &json!({})).err(),
            Some(false),
            "no process yet"
        );
        let pty = live(&gate);
        assert_eq!(gate.judge("doc_write", &json!({})).err(), Some(true));
        let discard = json!({ "action": "close", "docId": "d", "discard": true });
        let (id, mut answer) = gate.judge("open_documents", &discard).unwrap();
        assert!(id.starts_with(CARD_PREFIX));
        assert_eq!(pty.phase(), super::super::pty::Phase::Waiting);
        assert!(gate.answer(&id, false, false));
        assert_eq!(answer.try_recv(), Ok(false));
        assert_eq!(pty.phase(), super::super::pty::Phase::Running);
        // "이 세션 동안 허용"한 파일은 다시 묻지 않는다.
        let (id, mut answer) = gate.judge("open_documents", &open).unwrap();
        assert!(gate.answer(&id, true, true));
        assert_eq!(answer.try_recv(), Ok(true));
        assert_eq!(gate.judge("open_documents", &open).err(), Some(true));
        assert!(!gate.answer(&id, true, false));
        assert_eq!(cards.lock().unwrap().len(), 2);
        pty.kill();
        assert_eq!(gate.judge("doc_write", &json!({})).err(), Some(false));
    }

    #[tokio::test]
    async fn an_abandoned_call_closes_its_card() {
        let (gate, cards) = gate();
        let pty = live(&gate);
        let door = Door(gate.clone());
        let call = door.allow(
            "open_documents",
            &json!({ "action": "open", "path": "/nx/a" }),
        );
        let gone = tokio::time::timeout(Duration::from_millis(20), call).await;
        assert!(gone.is_err());
        assert_eq!(
            *cards.lock().unwrap(),
            ["term-permission", "term-permission-closed"]
        );
        assert!(gate.held.lock().unwrap().is_empty());
        pty.kill();
    }

    #[test]
    fn each_running_app_gets_its_own_terminal_folder() {
        let sessions = std::env::temp_dir().join(format!("dw-slot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&sessions);
        let first = claim_dir(&sessions).unwrap();
        let second = claim_dir(&sessions).unwrap();
        assert_eq!(first.0, sessions.join("terminal"));
        assert_eq!(second.0, sessions.join("terminal-2"));
        // 끝난 실행의 자리는 다시 쓴다. 나란히 도는 다른 시험이 막 띄운 프로세스는 exec 전까지 잠금을 물려받아
        // 쥐고 있으므로 잠깐 기다려 본다.
        drop(first);
        let reused = (0..100).any(|_| {
            let free = claim_dir(&sessions).unwrap().0 == sessions.join("terminal");
            if !free {
                std::thread::sleep(Duration::from_millis(20));
            }
            free
        });
        assert!(reused);
        fs::remove_dir_all(sessions).unwrap();
    }

    #[test]
    fn a_late_exit_leaves_the_next_sessions_token() {
        let dir = std::env::temp_dir().join(format!("dw-term-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        launch::prepare(
            &dir,
            "http://127.0.0.1:1/mcp",
            "new-token",
            Language::English,
        )
        .unwrap();
        discard(&dir, "old-token");
        assert!(dir.join(launch::MCP_FILE).exists());
        discard(&dir, "new-token");
        assert!(!dir.join(launch::MCP_FILE).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn launch_keeps_keys_out_and_only_the_app_server_in() {
        let list = args(Path::new("/a b/s"));
        let joined = list.join("\u{1}");
        for flag in ["--restricted", "--strict-mcp-config"] {
            assert!(list.iter().any(|a| a == flag), "{flag}");
        }
        assert!(!joined.contains("dangerously") && !joined.contains("Bash"));
        assert!(!list.iter().any(|a| a == "-p"), "interactive screen");
        let allow = settings(&[PathBuf::from("/h/.ssh")], &[PathBuf::from("/s/mcp.json")]);
        assert!(!allow.to_string().contains("Write("));
        assert!(allow.to_string().contains("Edit(//h/.ssh/**)"));
        assert_eq!(allow["permissions"]["allow"], json!(["mcp__doorwest"]));
        assert!(allow["permissions"]["deny"]
            .to_string()
            .contains("mcp.json"));
        let base = [
            ("ANTHROPIC_API_KEY".to_string(), "k".to_string()),
            ("OPENAI_API_KEY".to_string(), "k".to_string()),
            ("PATH".to_string(), "/bin".to_string()),
        ];
        let vars = child_env(&base, Path::new("/opt/bin/claude"), Some(Path::new("/p")));
        let has = |k: &str| vars.iter().any(|(name, _)| name == k);
        assert!(!has("ANTHROPIC_API_KEY") && !has("OPENAI_API_KEY"));
        assert!(has("TERM") && has("LANG") && has("CLAUDE_CONFIG_DIR"));
        assert!(system_prompt(Language::English, Some("a1")).contains("docId a1."));
        assert!(!system_prompt(Language::English, Some("x\ny")).contains("docId x"));
    }
}
