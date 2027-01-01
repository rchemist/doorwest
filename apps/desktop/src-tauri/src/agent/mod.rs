//! 에이전트 층: 사용자가 설치·로그인한 수정 없는 CLI를 띄우고
//! (`claude` stream-json, `codex app-server`, `agy acp`, `muse acp`), 화면에는 `agent-event`로 알린다. 지금은 창 하나에 세션
//! 하나(프로필은 뒤 단계). 고지: apps/desktop/NOTICE-agent.md.

mod acp;
mod agy_login;
mod attach;
mod backend;
mod catalog;
mod codex;
pub(crate) mod env;
mod isolate;
mod journal;
mod launch;
pub(crate) mod locate;
pub(crate) mod policy;
mod profiles;
pub(crate) mod protocol;
mod pty;
mod record;
mod rpc;
// 가짜 CLI가 셸 스크립트다.
#[cfg(all(test, unix))]
mod rpc_tests;
mod session;
pub mod term;
mod trust;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::log_dw;
use backend::Backend;
use catalog::AgentKind;
pub(crate) use launch::write_private;
pub(crate) use launch::Language;
use locate::Located;
use profiles::Profile;
use protocol::{Message, Protocol};
use rpc::{Rpc, Setup};
use session::{Host, Session, SessionGate, Snapshot, Spawn};

/// 검토 역할의 문. MCP 층의 시험이 진짜 판정을 쓴다.
#[cfg(test)]
pub(crate) fn reviewer_gate() -> Arc<dyn crate::mcp::Gate> {
    let role = session::role(Some(crate::mcp::REVIEWER));
    Arc::new(SessionGate(Default::default(), Language::English, role))
}

#[derive(Default)]
struct Inner {
    session: Option<Arc<Session>>,
    /// 도는 세션의 프로필 id.
    profile: Option<String>,
    /// 도는 세션의 흐름 역할.
    role: Option<&'static str>,
    next_message: u64,
}

pub struct AgentState {
    app_data: PathBuf,
    home: PathBuf,
    inner: Arc<Mutex<Inner>>,
    /// 세션 띄우기를 한 번에 하나만.
    starting: Mutex<()>,
    /// 터미널 세션(하나).
    terminal: Mutex<Option<term::Terminal>>,
    /// 이 실행이 잡은 터미널 폴더와 그 잠금.
    terminal_dir: OnceLock<(PathBuf, fs::File)>,
}

struct TauriHost {
    app: AppHandle,
    inner: Arc<Mutex<Inner>>,
    /// `<app_data>/agent`
    root: PathBuf,
    profile: Option<String>,
    /// Claude의 설정 폴더(기록 파일 자리). 다른 에이전트는 없다.
    claude_config: Option<PathBuf>,
    /// 흐름 역할의 대화는 다음에 잇지 않으므로 기록하지 않는다.
    keep_record: bool,
    /// 아직 끝나지 않은 답 글(journal.rs).
    pending: Mutex<String>,
}

impl TauriHost {
    fn is_current(&self, session: &Session) -> bool {
        let inner = self.inner.lock().unwrap();
        inner
            .session
            .as_ref()
            .is_some_and(|s| std::ptr::eq(Arc::as_ptr(s), session))
    }
}

impl Host for TauriHost {
    fn emit(&self, event: Value) {
        if self.keep_record {
            journal::observe(&self.root, &mut self.pending.lock().unwrap(), &event);
        }
        if let Err(e) = self.app.emit_to("main", "agent-event", event) {
            log_dw(&format!("agent emit failed: {e}"));
        }
    }

    fn record(&self, session: &Session, snapshot: Snapshot) {
        if !self.keep_record {
            return;
        }
        let now = record::now();
        let kind = session.agent;
        let started = record::load(&self.root)
            .filter(|r| r.session_id == snapshot.session_id)
            .map_or(now, |r| r.started);
        let transcript = match &self.claude_config {
            Some(config) => Some(record::claude_transcript(
                config,
                &session.dir,
                &snapshot.session_id,
            )),
            None => snapshot.transcript,
        };
        let state = if snapshot.working { "working" } else { "idle" };
        let record = record::Record {
            agent: kind.id().into(),
            profile: self.profile.clone(),
            session_id: snapshot.session_id,
            transcript,
            work_dir: session.dir.clone(),
            documents: snapshot.documents,
            state: state.into(),
            started,
            updated: now,
            ended: None,
        };
        if let Err(e) = record::save(&self.root, &record) {
            log_dw(&format!("agent record write failed: {e}"));
        }
    }

    fn ended(&self, session: &Session, resume: Option<(PathBuf, String)>, next_message: u64) {
        crate::mcp::close_session(&self.app, &session.mcp_token);
        if !self.is_current(session) {
            return;
        }
        record::close(&self.root, self.keep_record, resume.is_some());
        let mut inner = self.inner.lock().unwrap();
        inner.session = None;
        inner.next_message = next_message;
    }
}

/// 앱 setup에서 부른다.
pub fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let state = AgentState {
        app_data: app.path().app_data_dir()?,
        home: app.path().home_dir()?,
        inner: Arc::new(Mutex::new(Inner::default())),
        starting: Mutex::new(()),
        terminal: Mutex::default(),
        terminal_dir: OnceLock::new(),
    };
    let sessions = state.sessions();
    let keep = record::load(&state.root()).map(|r| r.work_dir);
    std::thread::spawn(move || session::clean_leftovers(&sessions, keep.as_deref()));
    app.manage(state);
    Ok(())
}

/// 앱 종료.
pub fn stop(app: &AppHandle) {
    let Some(state) = app.try_state::<AgentState>() else {
        return;
    };
    let session = state.inner.lock().unwrap().session.take();
    if let Some(session) = session {
        session.kill_now();
    }
    let terminal = state.terminal.lock().unwrap().take();
    if let Some(terminal) = terminal {
        terminal.kill_now();
    }
}

/// 홈 화면이 "대화도 함께 열기"를 보일지 가르는 정보: 이 문서가 열려 있던 이어 갈 수 있는 대화.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSession {
    pub agent: String,
    pub profile: Option<String>,
    /// epoch 초
    pub updated: u64,
    pub last_request: Option<String>,
}

/// 마지막 사용자 글(홈 카드에 한 줄로 보인다).
fn last_request(entries: &[Value]) -> Option<String> {
    let text = entries
        .iter()
        .rev()
        .find(|e| e.get("k").and_then(Value::as_str) == Some("user"))?
        .get("text")?
        .as_str()?
        .trim();
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    Some(if line.chars().count() > 80 {
        format!("{}…", line.chars().take(80).collect::<String>())
    } else {
        line
    })
}

/// 지난 대화 기록(`session.json`)이 이 문서를 열어 두고 한 대화이고 이을 수 있으면 그 요약.
pub fn home_session(app: &AppHandle, path: &str) -> Option<HomeSession> {
    let root = app.state::<AgentState>().root();
    let rec = record::load(&root)?;
    if rec.session_id.is_empty() || !rec.documents.iter().any(|d| d == path) {
        return None;
    }
    Some(HomeSession {
        agent: rec.agent,
        profile: rec.profile,
        updated: rec.updated,
        last_request: last_request(&journal::load(&root)),
    })
}

impl AgentState {
    fn root(&self) -> PathBuf {
        self.app_data.join("agent")
    }

    fn sessions(&self) -> PathBuf {
        self.root().join("sessions")
    }

    fn current(&self) -> Option<Arc<Session>> {
        let inner = self.inner.lock().unwrap();
        inner.session.clone().filter(|s| !s.dead())
    }

    /// `<app_data>/agent/settings.json`의 `claudePath`·`codexPath` 등(없거나 비면 자동으로 찾는다).
    fn user_path(&self, kind: AgentKind) -> Option<String> {
        let bytes = fs::read(self.root().join("settings.json")).ok()?;
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        value[format!("{}Path", kind.command())]
            .as_str()
            .map(str::to_string)
    }

    /// 고른 모델 서버. 서버가 꺼졌거나 모델이 없으면 띄우기 전에 그 종류를 낸다.
    fn local_target(&self, id: Option<&str>) -> Result<Value, String> {
        let server = id
            .and_then(|id| crate::local::servers::find(&self.app_data, id))
            .ok_or("local-none")?;
        let target = crate::local::servers::target(&server)?;
        tauri::async_runtime::block_on(crate::local::find::alive(&target))?;
        serde_json::to_value(target).map_err(|_| "crashed".into())
    }

    fn locate(&self, kind: AgentKind) -> Located {
        if kind == AgentKind::Local {
            // 앱 자신이 에이전트다.
            return match std::env::current_exe() {
                Ok(path) => Located::Ready {
                    path,
                    version: env!("CARGO_PKG_VERSION").into(),
                },
                Err(_) => Located::NotInstalled,
            };
        }
        let path = self.user_path(kind);
        locate::locate(kind, path.as_deref(), &env::system_env(), &self.home)
    }

    /// 도는 세션을 끝낸다. `keep_chat`이면 사용자의 대화는 다음에 이어 간다. 흐름의 차례는
    /// 언제나 버리고, 사용자 대화의 기록은 건드리지 않는다.
    fn retire(&self, session: &Session, keep_chat: bool) {
        let chat = self.inner.lock().unwrap().role.is_none();
        let park = chat && keep_chat;
        {
            let protocol = session.protocol.lock().unwrap();
            session.end(protocol.as_ref(), "stopped", !park);
        }
        if chat && !park {
            record::clear(&self.root());
        }
    }

    /// 읽지 못하는 자리. 앱 판정(policy)은 앱 자료 폴더 전체를 막되 작업 폴더만 예외로 두고,
    /// CLI 규칙(settings.json)은 예외를 적을 수 없어 작업 폴더를 품지 않는 하위만 적는다.
    fn guards(&self) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut shared: Vec<PathBuf> = [
            ".ssh",
            ".aws",
            ".gnupg",
            ".claude",
            ".claude.json",
            ".codex",
        ]
        .map(|p| self.home.join(p))
        .to_vec();
        if cfg!(windows) {
            // 자격 증명 관리자·DPAPI 열쇠와 다른 AI 앱의 설정.
            shared.extend(
                [
                    "AppData/Roaming/Microsoft/Credentials",
                    "AppData/Local/Microsoft/Credentials",
                    "AppData/Roaming/Microsoft/Protect",
                    "AppData/Roaming/Microsoft/Crypto",
                ]
                .map(|p| locate::join_slashed(&self.home, p)),
            );
        } else {
            shared.push(self.home.join("Library/Keychains"));
            shared.push("/Library/Keychains".into());
        }
        if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
            shared.push(dir.into());
        }
        // 프로필 폴더에는 그 계정의 로그인이 있다.
        shared.extend(profiles::list(&self.root()).into_iter().map(|p| p.dir));
        let mut judged = shared.clone();
        judged.push(self.app_data.clone());
        let mut ruled = shared;
        ruled.extend(["desktop", "mcp", "glm", "local"].map(|d| self.app_data.join(d)));
        (judged, ruled)
    }

    /// 도는 세션을 돌려주거나 새로 띄운다. 오류는 화면이 아는 종류 이름.
    fn profile(&self, kind: AgentKind, id: Option<&str>) -> Result<Option<Profile>, String> {
        // 로컬 LLM의 id는 계정이 아니라 더해 둔 모델이다.
        let Some(id) = id.filter(|_| kind != AgentKind::Local) else {
            return Ok(None);
        };
        let found = profiles::find(&self.root(), kind, id);
        found.map(Some).ok_or_else(|| "no-profile".into())
    }

    fn ensure(
        &self,
        app: &AppHandle,
        kind: AgentKind,
        profile_id: Option<&str>,
        language: Language,
        role: Option<&'static str>,
    ) -> Result<Arc<Session>, String> {
        let _one = self.starting.lock().unwrap();
        if let Some(session) = self.current() {
            let same = {
                let inner = self.inner.lock().unwrap();
                inner.profile.as_deref() == profile_id && inner.role == role
            };
            if session.agent == kind && same {
                return Ok(session);
            }
            // 에이전트나 계정을 바꾸면 새 대화다. 흐름을 시작할 때는 사용자 대화를 남겨 둔다.
            self.retire(&session, role.is_some());
        }
        let profile = self.profile(kind, profile_id)?;
        let profile_dir = profile.as_ref().map(|p| p.dir.clone());
        let claude_config = match kind {
            AgentKind::Claude => Some(
                profile_dir
                    .clone()
                    .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
                    .unwrap_or_else(|| self.home.join(".claude")),
            ),
            AgentKind::Glm => Some(self.app_data.join("glm").join("claude")),
            _ => None,
        };
        let host = Arc::new(TauriHost {
            app: app.clone(),
            inner: self.inner.clone(),
            root: self.root(),
            profile: profile_id.map(str::to_string),
            claude_config,
            keep_record: role.is_none(),
            pending: Mutex::default(),
        });
        host.emit(serde_json::json!({ "type": "status", "state": "starting" }));
        let target = match kind {
            AgentKind::Local => Some(self.local_target(profile_id)?),
            _ => None,
        };
        let program = match self.locate(kind) {
            Located::Ready { path, .. } => path,
            Located::NeedsUpdate { .. } => return Err("needs-update".into()),
            Located::NotInstalled => return Err("not-installed".into()),
        };
        let crashed = |e: std::io::Error| {
            log_dw(&format!("agent start failed: {e}"));
            "crashed".to_string()
        };
        // 세션마다 따로 토큰을 준다: 이 토큰으로 오는 문서 동작은 앱 정책이 한 번 더 판정한다.
        let gate = Arc::new(SessionGate(Default::default(), language, role));
        let (url, token) = crate::mcp::open_session(app, gate.clone()).ok_or_else(|| {
            log_dw("agent start failed: no mcp server");
            "crashed".to_string()
        })?;
        let mcp_token = token.clone();
        let next_message = self.inner.lock().unwrap().next_message;
        let earlier = record::load(&self.root())
            .filter(|r| role.is_none() && r.resumable(kind.id(), profile_id));
        // Claude는 기록 파일이 없으면 `--resume`이 실패하므로 새 대화로 시작하고 알린다.
        let lost = kind.is_claude()
            && earlier
                .as_ref()
                .is_some_and(|r| r.transcript.as_ref().is_some_and(|t| !t.exists()));
        if lost {
            record::clear(&self.root());
            host.emit(serde_json::json!({ "type": "resume", "ok": false }));
        }
        let resume = earlier.filter(|_| !lost);
        // 이어 가지 않는 대화는 지난 말도 남기지 않는다.
        if resume.is_none() && role.is_none() {
            journal::clear(&self.root());
        }
        let dir = match &resume {
            Some(earlier) => earlier.work_dir.clone(),
            None => self
                .sessions()
                .join(uuid().map_err(|_| "crashed".to_string())?),
        };
        let (judged, ruled) = self.guards();
        let mut context = policy::Context {
            session_dir: dir.clone(),
            protected: judged,
            secrets: Vec::new(),
            readable: Vec::new(),
        };
        // 키가 없으면 여기서 `no-key`로 끝난다.
        let glm = match kind {
            AgentKind::Glm => Some(tauri::async_runtime::block_on(crate::glm::session(app))?),
            _ => None,
        };
        let mut isolated_env: Vec<(&str, PathBuf)> = Vec::new();
        let (args, mut protocol, rules): (_, Box<dyn Backend>, _) = if kind.is_claude() {
            launch::prepare(&dir, &url, &token, language).map_err(crashed)?;
            context.secrets = vec![dir.join(launch::MCP_FILE)];
            let secrets = context.secrets.clone();
            let body = launch::settings(&ruled, &secrets, &[]).to_string();
            launch::write_private(&dir.join(launch::SETTINGS_FILE), body.as_bytes())
                .map_err(crashed)?;
            let args = launch::args(&dir, resume.as_ref().map(|r| r.session_id.as_str()));
            (args, Box::new(Protocol::new(context)), (ruled, secrets))
        } else {
            fs::create_dir_all(&dir).map_err(crashed)?;
            let codex_home = profile_dir
                .clone()
                .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
                .unwrap_or_else(|| self.home.join(".codex"));
            let cwd = crate::store::real_path(&dir).map_err(crashed)?;
            let setup = Setup {
                kind,
                cwd: cwd.to_string_lossy().into_owned(),
                url,
                token,
                language,
                resume: resume.as_ref().map(|r| r.session_id.clone()),
                target,
            };
            // agy는 계정(프로필)마다 앱이 만든 `--gemini-dir`을 쓴다.
            let agy_home = profile_dir
                .clone()
                .unwrap_or_else(|| self.root().join("agy"));
            match kind {
                AgentKind::Agy => {
                    isolate::agy(&agy_home).map_err(crashed)?;
                    // 사용자 agy의 로그인 파일을 이 폴더에 사본으로 둔다(시작마다 새로 맞춘다).
                    let copied = agy_login::copy_login(
                        &agy_login::app_data(&agy_home),
                        &self.home,
                        &env::system_env().into_iter().collect(),
                    );
                    if copied == agy_login::Copied::Pending {
                        return Err("crashed".into());
                    }
                    context.readable = vec![agy_home.join("antigravity-cli").join("mcp")];
                }
                AgentKind::Muse => {
                    let user = self.home.join(".config");
                    let shared = profile_dir.is_none().then_some(user.as_path());
                    let config = profile_dir
                        .clone()
                        .unwrap_or_else(|| self.root().join("muse"));
                    isolate::muse(&config, shared).map_err(crashed)?;
                    isolated_env.push(("XDG_CONFIG_HOME", config));
                }
                _ => {}
            }
            let args = catalog::args(kind, &codex_home, &agy_home);
            (
                args,
                Box::new(Rpc::new(setup, context)),
                (Vec::new(), Vec::new()),
            )
        };
        protocol.number_from(next_message.max(1));
        let mut child_env = env::child_env(&env::system_env(), &program);
        if let Some(glm) = &glm {
            env::with_glm(
                &mut child_env,
                &glm.base_url,
                &glm.session_token,
                &glm.config_dir,
            );
        }
        // muse는 위에서 프로필 폴더를 이미 넣었다.
        if let (Some(name), Some(dir)) = (kind.profile_variable(), profile_dir) {
            if kind != AgentKind::Muse {
                isolated_env.push((name, dir));
            }
        }
        for (name, value) in isolated_env {
            child_env.retain(|(k, _)| k != name);
            child_env.push((name.into(), value.to_string_lossy().into_owned()));
        }
        let session = Session::start(
            Spawn {
                program: &program,
                env: child_env,
                dir,
                agent: kind,
                args,
                resumed: resume.is_some(),
                protocol,
                rules,
                mcp_token,
            },
            host.clone(),
        )
        .map_err(crashed)?;
        let _ = gate.0.set(Arc::downgrade(&session));
        let resumed = resume.is_some();
        // 다른 에이전트는 이었는지를 선로가 알린다(acp.rs·codex.rs).
        if resumed && kind.is_claude() {
            host.emit(serde_json::json!({ "type": "resume", "ok": true }));
        }
        log_dw(&format!(
            "agent session start agent={} resume={resumed}",
            kind.id()
        ));
        {
            let mut inner = self.inner.lock().unwrap();
            inner.session = Some(session.clone());
            inner.profile = profile_id.map(str::to_string);
            inner.role = role;
        }
        host.emit(serde_json::json!({ "type": "status", "state": "ready" }));
        Ok(session)
    }
}

pub(crate) fn uuid() -> Result<String, getrandom::Error> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

// ── 명령 ───────────────────────────────────────
#[derive(Serialize)]
pub struct Status {
    /// not-installed · needs-update · no-key(GLM) · local-*(로컬 LLM) · ready
    state: &'static str,
    version: Option<String>,
    working: bool,
}

fn status_of(state: &AgentState, kind: AgentKind) -> Status {
    let (name, version) = match state.locate(kind) {
        Located::NotInstalled => ("not-installed", None),
        Located::NeedsUpdate { version, .. } => ("needs-update", Some(version)),
        Located::Ready { version, .. } => ("ready", Some(version)),
    };
    let working = state
        .current()
        .is_some_and(|s| s.protocol.lock().unwrap().busy());
    Status {
        state: name,
        version,
        working,
    }
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|_| "crashed".to_string())?
}

#[tauri::command]
pub async fn agent_status(
    app: AppHandle,
    agent: Option<String>,
    profile: Option<String>,
) -> Result<Status, String> {
    let kind = AgentKind::parse(agent.as_deref());
    blocking(move || {
        let mut status = status_of(&app.state::<AgentState>(), kind);
        let ready = kind == AgentKind::Glm && status.state == "ready";
        if ready && !tauri::async_runtime::block_on(crate::glm::has_keys(&app)) {
            status.state = "no-key";
        }
        if kind == AgentKind::Local {
            let found = app.state::<AgentState>().local_target(profile.as_deref());
            if let Err(problem) = found {
                status.state = match problem.as_str() {
                    "local-none" => "local-none",
                    "local-no-model" => "local-no-model",
                    "local-no-tools" => "local-no-tools",
                    "local-denied" => "local-denied",
                    "local-remote" => "local-remote",
                    "local-key" => "local-key",
                    _ => "local-off",
                };
            }
        }
        Ok(status)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    message_id: u64,
    queued: bool,
}

#[tauri::command]
pub async fn agent_send(
    app: AppHandle,
    text: String,
    active_doc_id: Option<String>,
    active_doc_name: Option<String>,
    open_paths: Vec<String>,
    attachments: Vec<String>,
    agent: Option<String>,
    profile: Option<String>,
    ui_lang: String,
    role: Option<String>,
    task: Option<String>,
) -> Result<Sent, String> {
    let kind = AgentKind::parse(agent.as_deref());
    blocking(move || {
        let role = session::role(role.as_deref());
        // 흐름의 말은 앱이 영어로 지어 보낸다: 언어는 사용자가 적은 일에서 고른다.
        let spoken = match role {
            Some(_) => task.as_deref().unwrap_or_default(),
            None => &text,
        };
        let language = Language::of(spoken, &ui_lang);
        let session =
            app.state::<AgentState>()
                .ensure(&app, kind, profile.as_deref(), language, role)?;
        session.touch();
        session.add_documents(&open_paths);
        let attachments = attachments
            .iter()
            .map(|path| attach::copy_into(&session.dir, Path::new(path)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|problem| format!("attach-{problem}"))?;
        if role.is_none() {
            journal::user(&app.state::<AgentState>().root(), &text);
        }
        let message = Message {
            attachments,
            text,
            doc_id: active_doc_id,
            doc_name: active_doc_name,
            open_paths,
        };
        let (message_id, queued) = session.run(|p| {
            let (id, queued, effects) = p.send(message);
            ((id, queued), effects)
        });
        Ok(Sent { message_id, queued })
    })
    .await
}

/// 첨부하려는 파일 하나. `problem`이 있으면 첨부하지 못한다(`not-found`·`too-large`).
#[derive(Serialize)]
pub struct Picked {
    path: String,
    name: String,
    size: u64,
    problem: Option<&'static str>,
}

fn picked(path: PathBuf) -> Picked {
    let (name, size, problem) = match attach::inspect(&path) {
        Ok((name, size)) => (name, size, None),
        Err(problem) => (
            path.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            0,
            Some(problem),
        ),
    };
    Picked {
        path: path.to_string_lossy().into_owned(),
        name,
        size,
        problem,
    }
}

/// 첨부 파일 고르기 창.
#[tauri::command]
pub async fn agent_attach_pick(app: AppHandle) -> Result<Vec<Picked>, String> {
    blocking(move || {
        let files = app
            .dialog()
            .file()
            .blocking_pick_files()
            .unwrap_or_default();
        Ok(files
            .into_iter()
            .filter_map(|f| f.into_path().ok())
            .map(picked)
            .collect())
    })
    .await
}

/// 패널에 끌어 놓은 파일.
#[tauri::command]
pub async fn agent_attach_inspect(paths: Vec<String>) -> Result<Vec<Picked>, String> {
    blocking(move || Ok(paths.into_iter().map(|p| picked(p.into())).collect())).await
}

#[tauri::command]
pub async fn agent_interrupt(state: State<'_, AgentState>) -> Result<(), String> {
    if let Some(session) = state.current() {
        session.close_held();
        session.run(|p| ((), p.interrupt()));
    }
    Ok(())
}

/// 권한·질문 카드의 답. 이미 닫힌 요청이면 false.
#[tauri::command]
pub async fn agent_answer(
    state: State<'_, AgentState>,
    request_id: String,
    allow: bool,
    scope: Option<String>,
    updated_input: Option<Value>,
) -> Result<bool, String> {
    let session_scope = scope.as_deref() == Some("session");
    if let Some(known) = term::answer_card(&state, &request_id, allow, session_scope) {
        return Ok(known);
    }
    let Some(session) = state.current() else {
        return Ok(false);
    };
    session.touch();
    if request_id.starts_with("app-") {
        return Ok(session.answer_held(&request_id, allow, session_scope));
    }
    Ok(session.run(|p| p.answer(&request_id, allow, session_scope, updated_input.as_ref())))
}

/// 도는 세션을 끝낸다. `keep_chat`(흐름의 앞뒤)이 아니면 대화를 잊는다(새 대화).
#[tauri::command]
pub async fn agent_stop(state: State<'_, AgentState>, keep_chat: bool) -> Result<(), String> {
    if let Some(session) = state.current() {
        state.retire(&session, keep_chat);
    }
    if !keep_chat {
        record::clear(&state.root());
    }
    Ok(())
}

/// 로그인하라고 Terminal 창에서 CLI를 연다. 앱은 토큰을 읽지도 옮기지도 않는다.
#[tauri::command]
pub async fn agent_open_terminal(
    app: AppHandle,
    agent: Option<String>,
    profile: Option<String>,
) -> Result<(), String> {
    let kind = AgentKind::parse(agent.as_deref());
    blocking(move || {
        let state = app.state::<AgentState>();
        let program = match state.locate(kind) {
            Located::Ready { path, .. } | Located::NeedsUpdate { path, .. } => path,
            Located::NotInstalled => return Err("not-installed".into()),
        };
        let chosen = state.profile(kind, profile.as_deref())?.map(|p| p.dir);
        // 프로필이 없으면 앱이 물려받은 값(앱이 띄우는 세션과 같은 계정).
        let variable = kind.profile_variable().and_then(|name| {
            let dir = chosen.or_else(|| std::env::var_os(name).map(PathBuf::from))?;
            Some((name, dir))
        });
        open_login(&state.root(), &program, kind.login_args(), variable)
            .map_err(|_| "crashed".to_string())
    })
    .await
}

/// 새 콘솔 창에서 CLI를 띄운다. `start`를 거치는 까닭: 바로 띄우면 앱의 표준 입출력(GUI 앱에는 없거나
/// 파일로 돌려져 있다)을 물려받아 새 창에서 대화할 수 없다.
#[cfg(windows)]
fn open_login(
    _root: &Path,
    program: &Path,
    args: &[&str],
    variable: Option<(&str, PathBuf)>,
) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    // 따옴표 안에서도 `%이름%`은 펼쳐진다.
    let program = program.to_string_lossy();
    if program.contains(['"', '%']) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let status = std::process::Command::new("cmd.exe")
        .raw_arg(format!(
            "/d /c start \"DoorWest\" \"{program}\" {}",
            args.join(" ")
        ))
        .envs(variable)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::ErrorKind::Other.into())
    }
}

#[cfg(unix)]
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(unix)]
fn open_login(
    root: &Path,
    program: &Path,
    args: &[&str],
    variable: Option<(&str, PathBuf)>,
) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut script = String::from("#!/bin/sh\n");
    if let Some((name, dir)) = variable {
        script.push_str(&format!("export {name}={}\n", quote(&dir)));
    }
    script.push_str(&format!("exec {}", quote(program)));
    for arg in args {
        script.push_str(&format!(" {arg}"));
    }
    script.push('\n');
    let file = root.join("login.command");
    fs::create_dir_all(root)?;
    launch::write_private(&file, script.as_bytes())?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(&file)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::ErrorKind::Other.into())
    }
}

/// 이어 갈 수 있는 지난 대화의 말들. 다른 에이전트·프로필의 기록이나 없는 기록이면 빈 목록.
#[tauri::command]
pub async fn agent_journal(
    state: State<'_, AgentState>,
    agent: Option<String>,
    profile: Option<String>,
) -> Result<Vec<Value>, String> {
    let kind = AgentKind::parse(agent.as_deref());
    let root = state.root();
    let ok = record::load(&root).is_some_and(|r| r.resumable(kind.id(), profile.as_deref()));
    Ok(if ok { journal::load(&root) } else { Vec::new() })
}

#[tauri::command]
pub async fn agent_profiles(state: State<'_, AgentState>) -> Result<Vec<Profile>, String> {
    Ok(profiles::list(&state.root()))
}

#[tauri::command]
pub async fn agent_profile_add(
    state: State<'_, AgentState>,
    name: String,
    agent: String,
    folder: String,
) -> Result<Profile, String> {
    let id = uuid().map_err(|_| "io".to_string())?;
    Ok(profiles::add(
        &state.root(),
        &state.home,
        &id,
        &name,
        &agent,
        &folder,
    )?)
}

#[tauri::command]
pub async fn agent_profile_remove(state: State<'_, AgentState>, id: String) -> Result<(), String> {
    profiles::remove(&state.root(), &id).map_err(|_| "io".into())
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustInfo {
    state: trust::State,
    folder: String,
}

impl AgentState {
    /// 터미널 창 세션 폴더들의 위 폴더와, 신뢰를 적을 Claude Code 설정 파일들.
    fn trust_target(&self) -> (PathBuf, Vec<PathBuf>) {
        let folder = self.sessions();
        let folder = crate::store::real_path(&folder).unwrap_or(folder);
        let dirs: Vec<PathBuf> = profiles::list(&self.root())
            .into_iter()
            .filter(|p| p.agent == AgentKind::Claude.id())
            .map(|p| p.dir)
            .collect();
        let env_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        (
            folder,
            trust::config_files(&self.home, env_dir.as_deref(), &dirs),
        )
    }
}

/// 터미널 창의 Claude Code가 세션 폴더를 이미 믿는지.
#[tauri::command]
pub async fn agent_trust_status(state: State<'_, AgentState>) -> Result<TrustInfo, String> {
    let (folder, files) = state.trust_target();
    let home = state.home.clone();
    blocking(move || {
        Ok(TrustInfo {
            state: trust::status(&files, &folder, &home),
            folder: folder.to_string_lossy().into_owned(),
        })
    })
    .await
}

/// 사용자가 버튼을 눌렀을 때만 부른다. 오류는 화면이 아는 종류: `no-config` · `unreadable` · `io`.
#[tauri::command]
pub async fn agent_trust_set(state: State<'_, AgentState>) -> Result<(), String> {
    let (folder, files) = state.trust_target();
    blocking(move || trust::trust(&files, &folder).map_err(String::from)).await
}

#[cfg(test)]
mod home_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_last_user_line_is_shown_on_one_line_and_clipped() {
        let entries = vec![
            json!({"k": "user", "text": "첫 요청"}),
            json!({"k": "text", "text": "답"}),
            json!({"k": "user", "text": "  일정표\n열 너비를   맞춰 줘 "}),
            json!({"k": "tool", "name": "x", "text": "y", "ok": true, "denied": false}),
        ];
        assert_eq!(
            last_request(&entries).as_deref(),
            Some("일정표 열 너비를 맞춰 줘")
        );
        let long = json!({"k": "user", "text": "가".repeat(120)});
        let clipped = last_request(&[long]).unwrap();
        assert_eq!(clipped.chars().count(), 81);
        assert!(clipped.ends_with('…'));
        assert_eq!(last_request(&[]), None);
        assert_eq!(last_request(&[json!({"k": "text", "text": "답만"})]), None);
    }
}
