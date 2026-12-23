//! 내장 MCP 서버.
//!
//! 127.0.0.1 임의 포트 + 실행마다 새 토큰. 주소와 토큰은 `<app_data_dir>/mcp/endpoint.json`
//! (0600)에만 적는다 — 로그·명령줄·환경 변수에 싣지 않는다. 도구 실행은 웹뷰가 한다.

mod bridge;
mod external;
pub(crate) mod http;
mod mail;
pub(crate) mod protocol;
pub mod register;
pub mod relay;

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

use bridge::WebviewBridge;
pub(crate) use external::Desk;
pub(crate) use mail::Mailbox;
pub(crate) use mail::{Letter, ASSISTANT, DRAFTER, REVIEWER, TERMINAL};

use crate::log_dw;

/// 바깥 에이전트의 위험한 호출에 사용자의 답을 기다리는 시간(중계기 제한 600초보다 짧게).
const EXTERNAL_WAIT: Duration = Duration::from_secs(240);

/// 문이 막은 호출의 답.
fn refused() -> Value {
    let text = "The user did not allow this action. Do not try it another way.";
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

pub type GateFuture = Pin<Box<dyn Future<Output = bool> + Send>>;

/// 역할이 막은 호출의 답.
fn forbidden() -> Value {
    let text = "Your role is read-only. Report what you found with mail_send instead.";
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// 앱이 띄운 에이전트의 도구 호출을 돌리기 전에 묻는 곳. CLI가 물었는지와 상관없이 거친다.
pub trait Gate: Send + Sync {
    fn allow(&self, name: &str, args: &Value) -> GateFuture;
    /// 사용자에게 묻지 않고 그 세션의 역할로 막는 호출인가.
    fn forbids(&self, _name: &str, _args: &Value) -> bool {
        false
    }
    /// 도구 결과마다 덧붙일 한 줄. 영어 결과가 이어지는 자리에서 모델에게 사용자 언어를 다시 알린다.
    fn note(&self) -> Option<&'static str> {
        None
    }
    /// 우편함에서 이 세션의 이름.
    fn mail_name(&self) -> &'static str {
        ASSISTANT
    }
}

/// 결과에 `note`를 붙인다. 모델이 structuredContent만 보는 클라이언트가 있어 두 곳에 싣고,
/// 글은 앞에 둔다(마지막 줄은 변경 번호다).
fn annotate(result: &mut Value, note: &str) {
    if let Some(content) = result["content"].as_array_mut() {
        content.insert(0, json!({ "type": "text", "text": format!("{note}\n") }));
    }
    if let Some(data) = result["structuredContent"].as_object_mut() {
        data.insert("note".into(), note.into());
    }
}

/// 세션 토큰 → 그 세션의 문.
#[derive(Default, Clone)]
pub struct Sessions(Arc<Mutex<HashMap<String, Arc<dyn Gate>>>>);

impl Sessions {
    pub fn open(&self, gate: Arc<dyn Gate>) -> Option<String> {
        let token = new_token().ok()?;
        self.0.lock().unwrap().insert(token.clone(), gate);
        Some(token)
    }

    pub fn close(&self, token: &str) {
        self.0.lock().unwrap().remove(token);
    }

    pub(crate) fn all(&self) -> Vec<(String, Arc<dyn Gate>)> {
        let held = self.0.lock().unwrap();
        held.iter().map(|(t, g)| (t.clone(), g.clone())).collect()
    }
}

pub struct McpState {
    bridge: Arc<WebviewBridge>,
    endpoint: PathBuf,
    url: String,
    sessions: Sessions,
    desk: Arc<Desk>,
    mail: Arc<Mailbox>,
}

/// 앱이 띄우는 에이전트 세션의 (MCP 주소, 토큰).
pub fn open_session(app: &AppHandle, gate: Arc<dyn Gate>) -> Option<(String, String)> {
    let state = app.try_state::<McpState>()?;
    Some((state.url.clone(), state.sessions.open(gate)?))
}

pub fn close_session(app: &AppHandle, token: &str) {
    if let Some(state) = app.try_state::<McpState>() {
        state.sessions.close(token);
    }
}

/// 앱 setup에서 부른다. 실패해도 편집기는 뜬다(호출부가 로그만 남긴다).
pub fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let token = new_token().map_err(|e| e.to_string())?;

    let emitter = app.clone();
    let bridge = Arc::new(WebviewBridge::new(Box::new(move |payload| {
        emitter.get_webview_window("main").is_some()
            && emitter.emit_to("main", "mcp-call", payload).is_ok()
    })));

    let endpoint = app.path().app_data_dir()?.join("mcp").join("endpoint.json");
    // 죽은 앱이 남긴 파일은 없는 것으로 친다(릴레이가 이 파일을 본다).
    relay::clear_dead(&endpoint);
    write_endpoint(&endpoint, port, &token)?;
    let sessions = Sessions::default();
    let asker = app.clone();
    let desk = Arc::new(Desk::new(
        Box::new(move |event, payload| {
            let shown = asker.get_webview_window("main").is_some()
                && asker.emit_to("main", event, payload).is_ok();
            // 묻는 창이 뜰 때만, 보고 있지 않을 때만 앞으로 가져온다(묻는 창 하나에 한 번).
            if shown && event == "mcp-permission" {
                bring_to_front(&asker);
            }
            shown
        }),
        EXTERNAL_WAIT,
    ));
    let emitter = app.clone();
    let mail = Arc::new(Mailbox::new(
        app.path().app_data_dir()?.join("mail"),
        Box::new(move |doc| {
            let _ = emitter.emit_to("main", "mail-changed", json!({ "docId": doc }));
        }),
    ));
    app.manage(McpState {
        bridge: bridge.clone(),
        endpoint,
        url: format!("http://127.0.0.1:{port}/mcp"),
        sessions: sessions.clone(),
        desk: desk.clone(),
        mail: mail.clone(),
    });

    let token: Arc<str> = token.into();
    tauri::async_runtime::spawn(async move {
        match tokio::net::TcpListener::from_std(listener) {
            Ok(listener) => http::serve(listener, token, bridge, sessions, desk, mail).await,
            Err(e) => log_dw(&format!("mcp listen failed: {e}")),
        }
    });
    log_dw(&format!("mcp listening port={port}"));
    Ok(())
}

/// 사용자가 앞에서 보고 있지 않은가(초점이 없거나 최소화·숨김 상태).
fn away(focused: bool, minimized: bool, visible: bool) -> bool {
    !focused || minimized || !visible
}

/// 묻는 창을 앞으로: 앱을 드러내고(감춰 두었다면) 최소화를 풀고 초점을 준 다음, 독 아이콘을 튀게
/// 한다. 이미 보고 있으면 아무것도 하지 않는다 — 일에 계속 끼어들지 않게.
fn bring_to_front(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let state = match (
        window.is_focused(),
        window.is_minimized(),
        window.is_visible(),
    ) {
        (Ok(focused), Ok(minimized), Ok(visible)) => (focused, minimized, visible),
        // 창 상태를 모르면 묻는 창을 놓치는 쪽보다 앞으로 가져오는 쪽을 택한다.
        _ => (false, false, true),
    };
    if !away(state.0, state.1, state.2) {
        return;
    }
    log_dw("mcp external call: bringing the window to the front");
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if state.1 {
        let _ = window.unminimize();
    }
    if !state.2 {
        let _ = window.show();
    }
    if let Err(e) = window.set_focus() {
        log_dw(&format!(
            "mcp external call: could not focus the window: {e}"
        ));
    }
    // 앱이 초점을 받으면 튀는 것은 멈춘다.
    if let Err(e) = window.request_user_attention(Some(tauri::UserAttentionType::Critical)) {
        log_dw(&format!(
            "mcp external call: could not ask for attention: {e}"
        ));
    }
}

/// 앱 종료 때 endpoint.json을 지운다. 뒤에 뜬 다른 실행이 덮어쓴 파일은 둔다.
pub fn stop(app: &AppHandle) {
    let Some(state) = app.try_state::<McpState>() else {
        return;
    };
    let ours = fs::read(&state.endpoint)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .is_some_and(|v| v["pid"].as_u64() == Some(u64::from(std::process::id())));
    if ours {
        let _ = fs::remove_file(&state.endpoint);
    }
}

fn new_token() -> Result<String, getrandom::Error> {
    let mut raw = [0u8; 24];
    getrandom::fill(&mut raw)?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

/// 0600 임시 파일을 만들어 갈아끼운다(남이 읽을 수 있는 순간이 없게).
fn write_endpoint(path: &Path, port: u16, token: &str) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".endpoint.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let body = json!({
        "url": format!("http://127.0.0.1:{port}/mcp"),
        "token": token,
        "pid": std::process::id(),
    });
    options.open(&tmp)?.write_all(body.to_string().as_bytes())?;
    fs::rename(&tmp, path)
}

/// 패널에 보일 문서 하나의 우편함.
#[tauri::command]
pub fn mail_thread(state: State<'_, McpState>, doc_id: String) -> Vec<Letter> {
    state.mail.thread(&doc_id)
}

/// 탭이 가리키는 파일을 알린다: 우편함은 파일을 따라간다.
#[tauri::command]
pub fn mail_bind(state: State<'_, McpState>, doc_id: String, path: String) {
    state.mail.bind(&doc_id, &path);
}

/// 웹뷰가 `mcp-call`을 듣기 시작했다.
#[tauri::command]
pub fn mcp_ready(state: State<'_, McpState>, tools: Vec<Value>) {
    log_dw(&format!("mcp ready tools={}", tools.len()));
    state.bridge.ready(tools);
}

#[tauri::command]
pub fn mcp_reply(state: State<'_, McpState>, call_id: u64, result: Value) -> bool {
    state.bridge.reply(call_id, result)
}

/// 바깥 에이전트 권한 카드의 답. 이미 닫힌 요청이면 false.
#[tauri::command]
pub fn mcp_permission_answer(
    state: State<'_, McpState>,
    request_id: String,
    allow: bool,
    session_scope: bool,
) -> bool {
    state.desk.answer(&request_id, allow, session_scope)
}

/// `save_as` 자리에 이미 파일이 있으면 정규화 경로를 준다(웹뷰에는 파일 접근이 없다).
/// 말없이 덮거나 다른 탭이 연 파일에 쓰지 않게 한다.
#[tauri::command]
pub fn mcp_existing_path(path: String) -> Option<String> {
    let path = Path::new(&path);
    path.symlink_metadata().ok()?;
    let real = crate::store::real_path(path).unwrap_or_else(|_| path.to_path_buf());
    Some(real.to_string_lossy().into_owned())
}

/// "다른 AI 앱에 연결" 창의 줄들.
#[tauri::command]
pub async fn mcp_agents_status() -> Result<Vec<register::AgentStatus>, register::Failure> {
    let env = register::Env::system().ok_or(register::Failure::Unreadable)?;
    Ok(register::Agent::ALL
        .into_iter()
        .map(|agent| register::status(&env, agent))
        .collect())
}

#[tauri::command]
pub async fn mcp_agent_connect(id: String) -> Result<(), register::Failure> {
    change_agent(&id, register::connect)
}

#[tauri::command]
pub async fn mcp_agent_disconnect(id: String) -> Result<(), register::Failure> {
    change_agent(&id, register::disconnect)
}

fn change_agent(
    id: &str,
    change: fn(&register::Env, register::Agent) -> Result<(), register::Failure>,
) -> Result<(), register::Failure> {
    let agent = register::Agent::from_id(id).ok_or(register::Failure::UnknownAgent)?;
    let env = register::Env::system().ok_or(register::Failure::Unreadable)?;
    let result = change(&env, agent);
    log_dw(&format!("mcp register agent={id} result={result:?}"));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_the_user_is_looking_at_is_left_alone() {
        assert!(!away(true, false, true));
        assert!(away(false, false, true), "another app is in front");
        assert!(away(false, true, false), "minimized");
        assert!(away(false, false, false), "hidden");
        assert!(away(true, true, false), "minimized");
    }

    #[test]
    fn a_note_goes_ahead_of_the_change_numbers_and_into_structured_content() {
        let mut result = json!({
            "content": [{ "type": "text", "text": "done\n{\"changeSeqAfter\":1}" }],
            "structuredContent": { "ok": true },
        });
        annotate(&mut result, "note");
        assert_eq!(result["content"][0]["text"], "note\n");
        assert_eq!(result["content"][1]["text"], "done\n{\"changeSeqAfter\":1}");
        assert_eq!(result["structuredContent"]["note"], "note");
    }

    #[test]
    fn token_is_48_hex_and_fresh() {
        let a = new_token().unwrap();
        assert_eq!(a.len(), 48);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, new_token().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn endpoint_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("dw-mcp-{}", std::process::id()));
        let path = dir.join("endpoint.json");
        write_endpoint(&path, 1234, "t").unwrap();
        write_endpoint(&path, 1235, "u").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let v: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(v["url"], "http://127.0.0.1:1235/mcp");
        fs::remove_dir_all(dir).unwrap();
    }
}
