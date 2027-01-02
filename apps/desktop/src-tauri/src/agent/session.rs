//! One agent CLI process: spawn, line-by-line output, effects, watchdog, shutdown, and the gate
//! for MCP calls that reach the app with this session's token.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::backend::Backend;
use super::catalog::AgentKind;
use super::launch::{self, Language};
use super::policy::{self, Verdict, MCP_PREFIX};
use super::protocol::{classify_exit, scrub, summary, Effect};
use crate::proc::{self, signal_group};
use crate::mcp::{Gate, GateFuture, ASSISTANT, DRAFTER, REVIEWER};

/// File in the session folder holding the child's pid.
pub(super) const PID_FILE: &str = "pid";

/// How much of the child's stderr is kept (in memory only).
const STDERR_TAIL: usize = 4000;
/// How long a call that the CLI did not ask about waits for the user. Shorter than the MCP call
/// limit (`launch`), so the app answers first.
const HOLD_LIMIT: Duration = Duration::from_secs(240);
/// Pause between SIGTERM and SIGKILL of the process group.
const TERM_GRACE: Duration = Duration::from_secs(2);

/// Watchdog durations; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Timing {
    pub tick: Duration,
    pub idle: Duration,
    pub handshake: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            tick: Duration::from_secs(20),
            idle: Duration::from_secs(30 * 60),
            handshake: Duration::from_secs(90),
        }
    }
}

/// The flow role a session may be given; any other name means no role.
pub fn role(name: Option<&str>) -> Option<&'static str> {
    match name {
        Some(n) if n == DRAFTER => Some(DRAFTER),
        Some(n) if n == REVIEWER => Some(REVIEWER),
        _ => None,
    }
}

pub trait Host: Send + Sync + 'static {
    fn emit(&self, event: Value);
    fn record(&self, _session: &Session, _snapshot: Snapshot) {}
    /// The session is over. `resume` names the folder and conversation to continue later.
    fn ended(&self, session: &Session, resume: Option<(PathBuf, String)>, next_message: u64);
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub session_id: String,
    pub transcript: Option<PathBuf>,
    pub documents: Vec<String>,
    pub working: bool,
}

pub struct Spawn<'a> {
    pub program: &'a Path,
    pub env: Vec<(String, String)>,
    pub dir: PathBuf,
    pub agent: AgentKind,
    pub args: Vec<String>,
    pub resumed: bool,
    pub protocol: Box<dyn Backend>,
    /// (protected folders, secret files) written into settings.json.
    pub rules: (Vec<PathBuf>, Vec<PathBuf>),
    pub mcp_token: String,
}

/// A call waiting for the user's yes at the app's own endpoint.
struct Held {
    tool: String,
    input: Value,
    reply: oneshot::Sender<bool>,
}

pub struct Session {
    pub dir: PathBuf,
    pub agent: AgentKind,
    pub protocol: Mutex<Box<dyn Backend>>,
    pub mcp_token: String,
    host: Arc<dyn Host>,
    pgid: i32,
    stdin: Mutex<Option<ChildStdin>>,
    rules: (Vec<PathBuf>, Vec<PathBuf>),
    resumed: bool,
    started: Instant,
    dead: AtomicBool,
    ended: AtomicBool,
    last_output: Mutex<Instant>,
    documents: Mutex<Vec<String>>,
    recorded: Mutex<Option<Snapshot>>,
    held: Mutex<HashMap<String, Held>>,
    next_card: AtomicU64,
    stderr: Mutex<Vec<u8>>,
}

/// Appends `chunk` to `tail`, keeping only the last `limit` bytes.
fn push_tail(tail: &mut Vec<u8>, chunk: &[u8], limit: usize) {
    tail.extend_from_slice(chunk);
    if tail.len() > limit {
        tail.drain(..tail.len() - limit);
    }
}

impl Session {
    pub fn start(spawn: Spawn<'_>, host: Arc<dyn Host>) -> io::Result<Arc<Session>> {
        Self::start_with(spawn, host, Timing::default())
    }

    pub(super) fn start_with(
        spawn: Spawn<'_>,
        host: Arc<dyn Host>,
        timing: Timing,
    ) -> io::Result<Arc<Session>> {
        let mut command = Command::new(spawn.program);
        command
            .args(&spawn.args)
            .current_dir(&spawn.dir)
            .env_clear()
            .envs(spawn.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = proc::own_group(&mut command).spawn()?;
        let pid = child.id();
        proc::track(pid as i32);
        let _ = std::fs::write(spawn.dir.join(PID_FILE), pid.to_string());
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let session = Arc::new(Session {
            dir: spawn.dir,
            agent: spawn.agent,
            protocol: Mutex::new(spawn.protocol),
            mcp_token: spawn.mcp_token,
            host,
            pgid: pid as i32,
            stdin: Mutex::new(stdin),
            rules: spawn.rules,
            resumed: spawn.resumed,
            started: Instant::now(),
            dead: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            last_output: Mutex::new(Instant::now()),
            documents: Mutex::new(Vec::new()),
            recorded: Mutex::new(None),
            held: Mutex::new(HashMap::new()),
            next_card: AtomicU64::new(1),
            stderr: Mutex::new(Vec::new()),
        });
        session.run(|backend| ((), backend.start()));

        let errors = stderr.map(|mut pipe| {
            let owner = session.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 2048];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    push_tail(&mut owner.stderr.lock().unwrap(), &chunk[..n], STDERR_TAIL);
                }
            })
        });
        let reader = session.clone();
        std::thread::spawn(move || {
            if let Some(out) = stdout {
                let mut lines = BufReader::new(out);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match lines.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let text = String::from_utf8_lossy(&buf);
                            reader.on_line(text.trim_end_matches(['\r', '\n']));
                        }
                    }
                }
            }
            let success = child.wait().is_ok_and(|status| status.success());
            if let Some(errors) = errors {
                let _ = errors.join();
            }
            reader.exited(success);
        });
        let watched = Arc::downgrade(&session);
        std::thread::spawn(move || watch(watched, timing));
        Ok(session)
    }

    pub fn dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    /// Marks the session as active now (the user did something).
    pub fn touch(&self) {
        *self.last_output.lock().unwrap() = Instant::now();
    }

    /// Runs `job` on the backend and performs the effects it returns, in order, under the same lock.
    pub fn run<R>(&self, job: impl FnOnce(&mut dyn Backend) -> (R, Vec<Effect>)) -> R {
        let mut guard = self.protocol.lock().unwrap();
        let (result, effects) = job(&mut **guard);
        self.apply(&mut **guard, effects);
        result
    }

    /// Remembers documents the user has open, for the saved record.
    pub fn add_documents(&self, paths: &[String]) {
        let mut documents = self.documents.lock().unwrap();
        for path in paths {
            if !documents.contains(path) {
                documents.push(path.clone());
            }
        }
    }

    fn on_line(&self, line: &str) {
        self.touch();
        let mut guard = self.protocol.lock().unwrap();
        let effects = guard.on_line(line);
        self.apply(&mut **guard, effects);
    }

    fn apply(&self, backend: &mut dyn Backend, effects: Vec<Effect>) {
        let mut turn_done = false;
        for effect in effects {
            if self.dead() {
                break;
            }
            match effect {
                Effect::Emit(event) => {
                    turn_done |= event["type"] == "result";
                    self.host.emit(event);
                }
                Effect::Write(line) => self.write_line(&line),
                Effect::Settings(open) => self.write_settings(&open),
                Effect::Kill { forget } => {
                    self.end(&*backend, if forget { "failed" } else { "stopped" }, forget)
                }
            }
        }
        if turn_done {
            backend.permits().clear_grants();
            self.close_held();
        }
        self.record(&*backend);
    }

    fn write_line(&self, line: &Value) {
        let mut stdin = self.stdin.lock().unwrap();
        let Some(pipe) = stdin.as_mut() else { return };
        let mut bytes = line.to_string().into_bytes();
        bytes.push(b'\n');
        if pipe.write_all(&bytes).and_then(|_| pipe.flush()).is_err() {
            crate::log_dw("agent stdin write failed");
        }
    }

    fn write_settings(&self, open: &[String]) {
        let docs: Vec<PathBuf> = open.iter().map(PathBuf::from).collect();
        let body = launch::settings(&self.rules.0, &self.rules.1, &docs).to_string();
        if launch::write_private(&self.dir.join(launch::SETTINGS_FILE), body.as_bytes()).is_err() {
            crate::log_dw("agent settings write failed");
        }
    }

    fn record(&self, backend: &dyn Backend) {
        if !backend.verified() || self.dead() {
            return;
        }
        let Some(id) = backend.session_id() else {
            return;
        };
        let snapshot = Snapshot {
            session_id: id.to_string(),
            transcript: backend.transcript().map(PathBuf::from),
            documents: self.documents.lock().unwrap().clone(),
            working: backend.busy(),
        };
        {
            let mut last = self.recorded.lock().unwrap();
            if last.as_ref() == Some(&snapshot) {
                return;
            }
            *last = Some(snapshot.clone());
        }
        self.host.record(self, snapshot);
    }

    /// Ends the session once: stops the process group, then reports. `forget` keeps the
    /// conversation from being resumed.
    pub fn end(&self, backend: &dyn Backend, reason: &str, forget: bool) {
        if self.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        self.dead.store(true, Ordering::SeqCst);
        self.stdin.lock().unwrap().take();
        signal_group(self.pgid, proc::SIGTERM);
        let pgid = self.pgid;
        std::thread::spawn(move || {
            std::thread::sleep(TERM_GRACE);
            signal_group(pgid, proc::SIGKILL);
        });
        self.finish(backend, reason, forget);
    }

    fn finish(&self, backend: &dyn Backend, reason: &str, forget: bool) {
        self.close_held();
        self.remove_private_files();
        let resume = match backend.session_id() {
            Some(id) if !forget => Some((self.dir.clone(), id.to_string())),
            _ => None,
        };
        self.host
            .emit(json!({ "type": "status", "state": "ended", "reason": reason }));
        self.host.ended(self, resume, backend.next_message_id());
    }

    fn remove_private_files(&self) {
        let _ = std::fs::remove_file(self.dir.join(launch::MCP_FILE));
        let _ = std::fs::remove_file(self.dir.join(PID_FILE));
    }

    /// The process ended by itself (stdout closed).
    fn exited(&self, success: bool) {
        // Leftover children of the dead leader go with it.
        signal_group(self.pgid, proc::SIGKILL);
        if self.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        self.dead.store(true, Ordering::SeqCst);
        self.stdin.lock().unwrap().take();
        let stderr = String::from_utf8_lossy(&self.stderr.lock().unwrap()).into_owned();
        let guard = self.protocol.lock().unwrap();
        let mut forget = false;
        if self.resumed && !guard.verified() {
            self.host.emit(json!({ "type": "resume", "ok": false }));
            forget = true;
        }
        if guard.busy() || !success {
            let kind = classify_exit(&stderr);
            let message = if kind == "signed-out" {
                String::new()
            } else {
                scrub(&stderr)
            };
            self.host
                .emit(json!({ "type": "error", "kind": kind, "message": message }));
        }
        self.finish(&**guard, "exited", forget);
    }

    /// The app is quitting: stop the process group now and drop the token files.
    pub fn kill_now(&self) {
        self.ended.store(true, Ordering::SeqCst);
        self.dead.store(true, Ordering::SeqCst);
        self.stdin.lock().unwrap().take();
        signal_group(self.pgid, proc::SIGTERM);
        std::thread::sleep(Duration::from_millis(300));
        signal_group(self.pgid, proc::SIGKILL);
        self.remove_private_files();
    }

    /// The user's answer to a card the app itself raised. False when it is not open any more.
    pub fn answer_held(&self, id: &str, allow: bool, session_scope: bool) -> bool {
        let Some(held) = self.held.lock().unwrap().remove(id) else {
            return false;
        };
        if allow && session_scope {
            self.protocol
                .lock()
                .unwrap()
                .permits()
                .remember(&held.tool, &held.input);
        }
        let _ = held.reply.send(allow);
        true
    }

    /// Refuses every waiting call and closes its card.
    pub fn close_held(&self) {
        let all: Vec<(String, Held)> = self.held.lock().unwrap().drain().collect();
        for (id, held) in all {
            let _ = held.reply.send(false);
            self.host
                .emit(json!({ "type": "request_closed", "requestId": id }));
        }
    }
}

/// Ends a session that has been quiet too long, or a non-Claude one whose handshake never came.
fn watch(session: Weak<Session>, timing: Timing) {
    loop {
        std::thread::sleep(timing.tick);
        let Some(session) = session.upgrade() else {
            return;
        };
        if session.dead() {
            return;
        }
        let guard = session.protocol.lock().unwrap();
        if !session.agent.is_claude()
            && !guard.verified()
            && session.started.elapsed() >= timing.handshake
        {
            session
                .host
                .emit(json!({ "type": "error", "kind": "failed", "message": "" }));
            session.end(&**guard, "failed", true);
            return;
        }
        let quiet = session.last_output.lock().unwrap().elapsed();
        if quiet >= timing.idle && !guard.busy() {
            session.end(&**guard, "idle", false);
            return;
        }
    }
}

/// Tools a reviewing session may call: reads, checks, mail and its own task notes.
const REVIEWER_TOOLS: [&str; 12] = [
    "doc_info",
    "doc_outline",
    "doc_read",
    "doc_find",
    "doc_selection",
    "doc_check",
    "doc_render",
    "doc_guide",
    "mail_send",
    "mail_check",
    "mail_reply",
    "task_update",
];

fn reviewer_may(name: &str, args: &Value) -> bool {
    REVIEWER_TOOLS.contains(&name)
        || (name == "open_documents" && matches!(args["action"].as_str(), Some("list" | "open")))
}

/// The door of one session at the app's MCP endpoint.
#[derive(Default)]
pub struct SessionGate(
    pub OnceLock<Weak<Session>>,
    pub Language,
    pub Option<&'static str>,
);

enum Decision {
    Yes,
    No,
    Wait {
        session: Arc<Session>,
        id: String,
        answer: oneshot::Receiver<bool>,
    },
}

impl SessionGate {
    fn decide(&self, name: &str, args: &Value) -> Decision {
        if self.2 == Some(REVIEWER) && !reviewer_may(name, args) {
            return Decision::No;
        }
        let Some(session) = self.0.get().and_then(Weak::upgrade).filter(|s| !s.dead()) else {
            return Decision::No;
        };
        let tool = format!("{MCP_PREFIX}{name}");
        let mut backend = session.protocol.lock().unwrap();
        let permits = backend.permits();
        match permits.judge(&tool, args) {
            Verdict::Allow => Decision::Yes,
            Verdict::Ask if permits.take_grant(&tool, args) => Decision::Yes,
            Verdict::Ask => {
                // The CLI did not ask (another client, or an auto-allowing setting): the app does.
                let id = format!("app-{}", session.next_card.fetch_add(1, Ordering::SeqCst));
                let (reply, answer) = oneshot::channel();
                let card = json!({
                    "type": "permission_request", "requestId": id, "tool": name,
                    "summary": summary(&tool, args),
                    "sessionScope": policy::can_remember(&tool, args),
                });
                session.held.lock().unwrap().insert(
                    id.clone(),
                    Held {
                        tool,
                        input: args.clone(),
                        reply,
                    },
                );
                session.host.emit(card);
                drop(backend);
                Decision::Wait {
                    session,
                    id,
                    answer,
                }
            }
            Verdict::Deny(_) | Verdict::Question => Decision::No,
        }
    }
}

impl Gate for SessionGate {
    fn allow(&self, name: &str, args: &Value) -> GateFuture {
        let decision = self.decide(name, args);
        Box::pin(async move {
            match decision {
                Decision::Yes => true,
                Decision::No => false,
                Decision::Wait {
                    session,
                    id,
                    answer,
                } => {
                    let yes =
                        matches!(tokio::time::timeout(HOLD_LIMIT, answer).await, Ok(Ok(true)));
                    // Still open means nobody answered in time: close the card.
                    if session.held.lock().unwrap().remove(&id).is_some() {
                        session
                            .host
                            .emit(json!({ "type": "request_closed", "requestId": id }));
                    }
                    yes
                }
            }
        })
    }

    fn forbids(&self, name: &str, args: &Value) -> bool {
        self.2 == Some(REVIEWER) && !reviewer_may(name, args)
    }

    fn note(&self) -> Option<&'static str> {
        self.1.reminder()
    }

    fn mail_name(&self) -> &'static str {
        self.2.unwrap_or(ASSISTANT)
    }
}

/// Parent pid of a process, from `ps`.
#[cfg(unix)]
fn parent_of(pid: i32) -> Option<i32> {
    let out = Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// Working directory of a process, asked of the OS.
#[cfg(unix)]
fn cwd_of(pid: i32) -> Option<PathBuf> {
    if let Ok(link) = std::fs::read_link(format!("/proc/{pid}/cwd")) {
        return Some(link);
    }
    let out = Command::new("lsof")
        .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix('n').map(PathBuf::from))
}

fn same_place(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// At app start: removes session folders of earlier runs. A CLI still running there whose parent is
/// init (its app is gone) is killed with its group; one that belongs to another running window is
/// left alone with its folder. `keep` is never removed.
pub fn clean_leftovers(sessions: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(sessions) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let pid = std::fs::read_to_string(dir.join(PID_FILE))
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok())
            .filter(|pid| *pid > 1);
        // 묶음은 앱과 함께 끝나므로(proc.rs) 살아 있으면 다른 실행의 것이다.
        #[cfg(windows)]
        if pid.is_some_and(|pid| proc::alive(pid as u32)) {
            continue;
        }
        #[cfg(unix)]
        if let Some(pid) = pid {
            if cwd_of(pid).is_some_and(|cwd| same_place(&cwd, &dir)) {
                match parent_of(pid) {
                    Some(1) => signal_group(pid, proc::SIGKILL),
                    _ => continue,
                }
            }
        }
        if keep.is_some_and(|k| same_place(k, &dir)) {
            continue;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::agent::policy::Context;
    use crate::agent::protocol::Protocol;

    struct Quiet;

    impl Host for Quiet {
        fn emit(&self, _: Value) {}
        fn record(&self, _: &Session, _: Snapshot) {}
        fn ended(&self, _: &Session, _: Option<(PathBuf, String)>, _: u64) {}
    }

    /// 중지하면 CLI가 띄운 손자까지 남지 않고, 토큰·pid 파일이 지워진다.
    #[test]
    fn ending_leaves_no_child_process() {
        let dir = std::env::temp_dir().join(format!("dw session {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(launch::MCP_FILE), "token").unwrap();
        let script = "$p = Start-Process ping -ArgumentList '-n 60 127.0.0.1' -NoNewWindow \
                      -PassThru; Set-Content grandchild $p.Id; Start-Sleep 60";
        let system = std::env::var("SystemRoot").unwrap();
        let program = Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let session = Session::start(
            Spawn {
                program: &program,
                env: crate::agent::env::system_env(),
                dir: dir.clone(),
                agent: AgentKind::Claude,
                args: vec!["-NoProfile".into(), "-Command".into(), script.into()],
                resumed: false,
                protocol: Box::new(Protocol::new(Context {
                    session_dir: dir.clone(),
                    ..Context::default()
                })),
                rules: (Vec::new(), Vec::new()),
                mcp_token: "tok".into(),
            },
            Arc::new(Quiet),
        )
        .unwrap();
        let read = |name: &str| {
            std::fs::read_to_string(dir.join(name))
                .ok()
                .and_then(|t| t.trim().parse::<u32>().ok())
        };
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let limit = Instant::now() + Duration::from_secs(30);
            while !done() {
                assert!(Instant::now() < limit, "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait("grandchild", &|| read("grandchild").is_some());
        let (grandchild, leader) = (read("grandchild").unwrap(), read(PID_FILE).unwrap());
        assert!(proc::alive(grandchild) && proc::alive(leader));
        {
            let guard = session.protocol.lock().unwrap();
            session.end(&**guard, "stopped", true);
        }
        wait("group gone", &|| !proc::alive(grandchild) && !proc::alive(leader));
        assert!(!dir.join(launch::MCP_FILE).exists() && !dir.join(PID_FILE).exists());
        wait("folder", &|| std::fs::remove_dir_all(&dir).is_ok());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent::policy::Context;
    use crate::agent::protocol::{Message, Protocol};
    use std::sync::mpsc::{channel, Receiver, Sender};

    const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s-1","tools":["Read"],"mcp_servers":[{"name":"doorwest","status":"connected"}]}"#;

    struct Spy {
        events: Mutex<Sender<Value>>,
        ended: Mutex<Vec<(Option<(PathBuf, String)>, u64)>>,
        records: Mutex<Vec<Snapshot>>,
    }

    impl Host for Spy {
        fn emit(&self, event: Value) {
            let _ = self.events.lock().unwrap().send(event);
        }
        fn record(&self, _: &Session, snapshot: Snapshot) {
            self.records.lock().unwrap().push(snapshot);
        }
        fn ended(&self, _: &Session, resume: Option<(PathBuf, String)>, next: u64) {
            self.ended.lock().unwrap().push((resume, next));
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn spy() -> (Arc<Spy>, Receiver<Value>) {
        let (sender, events) = channel();
        let host = Spy {
            events: Mutex::new(sender),
            ended: Mutex::default(),
            records: Mutex::default(),
        };
        (Arc::new(host), events)
    }

    fn start(
        dir: &Path,
        script: &str,
        agent: AgentKind,
        resumed: bool,
        host: &Arc<Spy>,
        timing: Timing,
    ) -> Arc<Session> {
        let context = Context {
            session_dir: dir.to_path_buf(),
            ..Context::default()
        };
        Session::start_with(
            Spawn {
                program: Path::new("/bin/sh"),
                env: vec![("PATH".into(), "/usr/bin:/bin".into())],
                dir: dir.to_path_buf(),
                agent,
                args: vec!["-c".into(), script.into()],
                resumed,
                protocol: Box::new(Protocol::new(context)),
                rules: (vec![PathBuf::from("/nx/protected")], Vec::new()),
                mcp_token: "tok".into(),
            },
            host.clone(),
            timing,
        )
        .unwrap()
    }

    fn quick() -> Timing {
        Timing {
            tick: Duration::from_millis(40),
            idle: Duration::from_secs(600),
            handshake: Duration::from_secs(600),
        }
    }

    fn until(events: &Receiver<Value>, kind: &str) -> Value {
        loop {
            let event = events
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("no {kind}"));
            if event["type"] == kind {
                return event;
            }
        }
    }

    fn alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }

    fn wait_until(what: &str, check: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < limit, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn ending_stops_the_whole_group_once_and_removes_the_token_files() {
        let dir = temp("end");
        std::fs::write(dir.join(launch::MCP_FILE), "token").unwrap();
        let (host, _events) = spy();
        let script = format!("echo '{INIT}'; sleep 60 & echo $! > grandchild; wait");
        let session = start(&dir, &script, AgentKind::Claude, false, &host, quick());
        wait_until("init", || session.protocol.lock().unwrap().verified());
        wait_until("grandchild", || dir.join("grandchild").exists());
        let grandchild: i32 = std::fs::read_to_string(dir.join("grandchild"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let pgid = std::fs::read_to_string(dir.join(PID_FILE))
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        assert!(alive(grandchild));
        for _ in 0..2 {
            let guard = session.protocol.lock().unwrap();
            session.end(&**guard, "stopped", false);
        }
        wait_until("group gone", || !alive(grandchild));
        assert!(!dir.join(launch::MCP_FILE).exists() && !dir.join(PID_FILE).exists());
        wait_until("pgid gone", || unsafe { libc::kill(-pgid, 0) } != 0);
        let ended = host.ended.lock().unwrap();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].0, Some((dir.clone(), "s-1".to_string())));
        assert!(session.dead());
        drop(ended);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn forgetting_drops_the_resume_info() {
        let dir = temp("forget");
        let (host, events) = spy();
        let script = format!("echo '{INIT}'; sleep 60");
        let session = start(&dir, &script, AgentKind::Claude, false, &host, quick());
        wait_until("init", || session.protocol.lock().unwrap().verified());
        let guard = session.protocol.lock().unwrap();
        session.end(&**guard, "stopped", true);
        drop(guard);
        let status = until(&events, "status");
        assert_eq!(
            (status["state"].as_str(), status["reason"].as_str()),
            (Some("ended"), Some("stopped"))
        );
        assert_eq!(host.ended.lock().unwrap()[0].0, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failing_exit_is_classified_and_scrubbed() {
        let dir = temp("exit");
        let (host, events) = spy();
        let script = format!("echo '{INIT}'; echo 'boom for me@x.kr' >&2; exit 3");
        let session = start(&dir, &script, AgentKind::Claude, false, &host, quick());
        let error = until(&events, "error");
        assert_eq!(error["kind"], "crashed");
        assert_eq!(error["message"], "boom for [account]");
        wait_until("ended", || host.ended.lock().unwrap().len() == 1);
        assert_eq!(until(&events, "status")["reason"], "exited");
        assert!(session.dead());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_clean_exit_of_an_idle_session_reports_no_error() {
        let dir = temp("clean");
        let (host, events) = spy();
        start(
            &dir,
            &format!("echo '{INIT}'"),
            AgentKind::Claude,
            false,
            &host,
            quick(),
        );
        let first = events.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(first["type"], "status");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_resumed_session_that_never_started_is_forgotten() {
        let dir = temp("resume");
        let (host, events) = spy();
        start(&dir, "exit 0", AgentKind::Claude, true, &host, quick());
        assert_eq!(until(&events, "resume")["ok"], false);
        wait_until("ended", || host.ended.lock().unwrap().len() == 1);
        assert_eq!(host.ended.lock().unwrap()[0].0, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stderr_keeps_only_its_tail() {
        let mut tail = Vec::new();
        push_tail(&mut tail, &[b'a'; 3000], STDERR_TAIL);
        push_tail(&mut tail, &[b'b'; 3000], STDERR_TAIL);
        assert_eq!(tail.len(), STDERR_TAIL);
        assert_eq!(tail[0], b'a');
        assert_eq!(*tail.last().unwrap(), b'b');
        assert_eq!(tail.iter().filter(|b| **b == b'b').count(), 3000);
    }

    #[test]
    fn settings_are_written_before_the_first_line_reaches_the_cli() {
        let dir = temp("order");
        let (host, events) = spy();
        let script = format!(
            "echo '{INIT}'; read first; cat settings.json > seen; echo '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false}}'; sleep 60"
        );
        let session = start(&dir, &script, AgentKind::Claude, false, &host, quick());
        wait_until("init", || session.protocol.lock().unwrap().verified());
        session.add_documents(&["/nx/a.hwpx".into(), "/nx/a.hwpx".into()]);
        session.run(|p| {
            let message = Message {
                text: "go".into(),
                open_paths: vec!["/nx/a.hwpx".into()],
                ..Message::default()
            };
            let (_, _, effects) = p.send(message);
            ((), effects)
        });
        until(&events, "result");
        let seen = std::fs::read_to_string(dir.join("seen")).unwrap();
        assert!(
            seen.contains("Edit(//nx/a.hwpx)") && seen.contains("Read(//nx/protected)"),
            "{seen}"
        );
        wait_until("recorded", || !host.records.lock().unwrap().is_empty());
        session.kill_now();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identical_snapshots_are_recorded_once() {
        let dir = temp("record");
        let (host, events) = spy();
        let script = format!("echo '{INIT}'; sleep 60");
        let session = start(&dir, &script, AgentKind::Claude, false, &host, quick());
        wait_until("init", || session.protocol.lock().unwrap().verified());
        for _ in 0..3 {
            session.run(|_| ((), Vec::new()));
        }
        session.add_documents(&["/nx/b.hwpx".into()]);
        session.run(|_| ((), Vec::new()));
        let records = host.records.lock().unwrap();
        assert_eq!(records.len(), 2, "{records:?}");
        assert_eq!(records[1].documents, ["/nx/b.hwpx"]);
        assert_eq!(records[0].session_id, "s-1");
        drop(records);
        session.kill_now();
        drop(events);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_quiet_idle_session_is_ended() {
        let dir = temp("idle");
        let (host, events) = spy();
        let timing = Timing {
            tick: Duration::from_millis(30),
            idle: Duration::from_millis(200),
            handshake: Duration::from_secs(600),
        };
        let script = format!("echo '{INIT}'; sleep 60");
        start(&dir, &script, AgentKind::Claude, false, &host, timing);
        let status = until(&events, "status");
        assert_eq!(status["reason"], "idle");
        assert!(host.ended.lock().unwrap()[0].0.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_non_claude_agent_that_never_answers_the_handshake_fails() {
        let dir = temp("handshake");
        let (host, events) = spy();
        let timing = Timing {
            tick: Duration::from_millis(30),
            idle: Duration::from_secs(600),
            handshake: Duration::from_millis(150),
        };
        start(&dir, "sleep 60", AgentKind::Agy, false, &host, timing);
        let error = until(&events, "error");
        assert_eq!(
            (error["kind"].as_str(), error["message"].as_str()),
            (Some("failed"), Some(""))
        );
        assert_eq!(until(&events, "status")["reason"], "failed");
        assert_eq!(host.ended.lock().unwrap()[0].0, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reviewer_may_only_read_and_mail() {
        for (name, args, want) in [
            ("doc_read", json!({}), true),
            ("doc_guide", json!({}), true),
            ("mail_send", json!({}), true),
            ("task_update", json!({}), true),
            ("open_documents", json!({ "action": "list" }), true),
            ("open_documents", json!({ "action": "open" }), true),
            ("open_documents", json!({ "action": "save" }), false),
            (
                "open_documents",
                json!({ "action": "save_as", "overwrite": true }),
                false,
            ),
            ("open_documents", json!({ "action": "close" }), false),
            ("open_documents", json!({}), false),
            ("doc_write", json!({}), false),
            ("doc_edit", json!({}), false),
            ("template_fill", json!({}), false),
            ("doc_create", json!({}), false),
            ("a_new_tool", json!({}), false),
        ] {
            assert_eq!(reviewer_may(name, &args), want, "{name} {args}");
            let gate = SessionGate(OnceLock::new(), Language::English, Some(REVIEWER));
            assert_eq!(gate.forbids(name, &args), !want, "{name}");
        }
    }

    #[test]
    fn roles_and_mail_names() {
        assert_eq!(role(Some("drafter")), Some(DRAFTER));
        assert_eq!(role(Some("reviewer")), Some(REVIEWER));
        for other in [
            None,
            Some(""),
            Some("admin"),
            Some("Reviewer"),
            Some("assistant"),
        ] {
            assert_eq!(role(other), None);
        }
        assert_eq!(SessionGate::default().mail_name(), ASSISTANT);
        assert_eq!(
            SessionGate(OnceLock::new(), Language::Korean, Some(DRAFTER)).mail_name(),
            DRAFTER
        );
        assert!(SessionGate(OnceLock::new(), Language::Korean, None)
            .note()
            .is_some());
        assert!(SessionGate::default().note().is_none());
    }

    #[tokio::test]
    async fn without_a_live_session_every_call_is_refused() {
        let gate = SessionGate::default();
        assert!(!gate.allow("doc_read", &json!({})).await);
        let dir = temp("gate");
        let (host, _events) = spy();
        let session = start(&dir, "sleep 60", AgentKind::Claude, false, &host, quick());
        let gate = SessionGate::default();
        gate.0.set(Arc::downgrade(&session)).unwrap();
        // An unguarded app call passes; an unknown server cannot even be named.
        assert!(gate.allow("doc_read", &json!({})).await);
        session.kill_now();
        assert!(!gate.allow("doc_read", &json!({})).await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_ungranted_guarded_call_is_held_for_the_user() {
        let dir = temp("held");
        let (host, events) = spy();
        let session = start(&dir, "sleep 60", AgentKind::Claude, false, &host, quick());
        let gate = Arc::new(SessionGate::default());
        gate.0.set(Arc::downgrade(&session)).unwrap();
        let overwrite =
            json!({ "action": "save_as", "path": "/nx/a.hwpx", "overwrite": true, "docId": "d" });

        let waiting = tokio::spawn({
            let (gate, args) = (gate.clone(), overwrite.clone());
            async move { gate.allow("open_documents", &args).await }
        });
        let card = tokio::task::spawn_blocking(move || until(&events, "permission_request"))
            .await
            .unwrap();
        assert_eq!(card["summary"]["action"], "overwrite");
        assert_eq!(card["sessionScope"], false);
        let id = card["requestId"].as_str().unwrap().to_string();
        assert!(id.starts_with("app-"));
        assert!(session.answer_held(&id, true, false));
        assert!(!session.answer_held(&id, true, false));
        assert!(waiting.await.unwrap());

        // A grant from the CLI's own question lets one identical call through, once.
        session
            .protocol
            .lock()
            .unwrap()
            .permits()
            .grant("mcp__doorwest__open_documents", &overwrite);
        assert!(gate.allow("open_documents", &overwrite).await);
        let again = tokio::spawn({
            let (gate, args) = (gate.clone(), overwrite.clone());
            async move { gate.allow("open_documents", &args).await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        session.close_held();
        assert!(!again.await.unwrap());
        session.kill_now();
        let _ = std::fs::remove_dir_all(dir);
    }

    fn orphan_in(dir: &Path) -> i32 {
        // A group leader whose parent exits at once, so init adopts it.
        let code = "import os,sys\nif os.fork()==0:\n os.setpgid(0,0)\n os.chdir(sys.argv[1])\n open('child','w').write(str(os.getpid()))\n os.execvp('sleep',['sleep','60'])\n";
        let status = Command::new("python3")
            .args(["-c", code])
            .arg(dir)
            .status()
            .unwrap();
        assert!(status.success());
        wait_until("child file", || {
            std::fs::read_to_string(dir.join("child")).is_ok_and(|t| !t.is_empty())
        });
        std::fs::read_to_string(dir.join("child"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    #[test]
    fn leftovers_are_cleaned_but_never_the_kept_one_nor_a_live_window() {
        let root = temp("leftovers");
        let make = |name: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        };
        let dead = make("dead");
        std::fs::write(dead.join(PID_FILE), "999999").unwrap();
        let garbled = make("garbled");
        std::fs::write(garbled.join(PID_FILE), "not a pid").unwrap();
        let init = make("init");
        std::fs::write(init.join(PID_FILE), "1").unwrap();
        let none = make("none");
        let keep = make("keep");
        std::fs::write(keep.join(PID_FILE), "999999").unwrap();
        let orphan = make("orphan");
        let orphan_pid = orphan_in(&orphan);
        std::fs::write(orphan.join(PID_FILE), orphan_pid.to_string()).unwrap();
        let other = make("other-window");
        let sibling = Command::new("sleep").arg("60").current_dir(&other).spawn();
        let mut sibling = sibling.unwrap();
        std::fs::write(other.join(PID_FILE), sibling.id().to_string()).unwrap();

        clean_leftovers(&root, Some(&keep));

        for gone in [&dead, &garbled, &init, &none, &orphan] {
            assert!(!gone.exists(), "{}", gone.display());
        }
        assert!(keep.exists());
        assert!(other.exists());
        wait_until("orphan killed", || !alive(orphan_pid));
        assert!(sibling.try_wait().unwrap().is_none());
        let _ = sibling.kill();
        let _ = sibling.wait();
        let _ = std::fs::remove_dir_all(root);
    }
}
