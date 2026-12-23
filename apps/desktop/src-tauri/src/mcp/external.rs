//! 앱 전역 토큰(endpoint.json)으로 온 바깥 에이전트의 위험한 호출을 앱 카드로 묻는다.
//! 대상은 앱이 띄운 세션과 같다(`policy::guarded`). 보통 편집은 그대로 지나간다.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::oneshot;

use super::protocol::{Bridge, BridgeFuture};
use crate::agent::policy::{comparable, guarded, MCP_PREFIX};
use crate::agent::protocol::summary;
use crate::log_dw;

/// 화면으로 보내는 길(이벤트 이름, 본문). 창이 없으면 false.
type Emit = Box<dyn Fn(&str, Value) -> bool + Send + Sync>;

/// 클라이언트가 스스로 밝힌 이름의 상한(카드 한 줄).
const MAX_NAME: usize = 60;
const SESSION_PREFIX: &str = "dw1-";

/// "이번 세션 동안 허용" 하나: 클라이언트, 동작, 대상(파일 또는 docId).
type Allowance = (String, &'static str, String);

struct Pending {
    /// (클라이언트, JSON-RPC 요청 id): 취소 알림이 가리키는 것.
    call: (Option<String>, String),
    /// 이름 없는 클라이언트는 서로 가릴 수 없어 기억하지 않는다.
    allowance: Option<Allowance>,
    reply: oneshot::Sender<bool>,
}

pub struct Desk {
    emit: Emit,
    wait: Duration,
    next: AtomicU64,
    pending: Mutex<BTreeMap<String, Pending>>,
    /// 메모리에만 둔다(앱을 다시 켜면 사라진다).
    allowed: Mutex<HashSet<Allowance>>,
}

impl Desk {
    pub fn new(emit: Emit, wait: Duration) -> Self {
        Desk {
            emit,
            wait,
            next: AtomicU64::new(0),
            pending: Mutex::default(),
            allowed: Mutex::default(),
        }
    }

    /// 돌려도 되는가. 위험한 호출이면 사용자의 답을 기다리고, 시간이 지나면 거절이다.
    async fn allow(&self, client: Option<&str>, request: &str, name: &str, args: &Value) -> bool {
        let tool = format!("{MCP_PREFIX}{name}");
        let Some(action) = guarded(&tool, args) else {
            return true;
        };
        let field = |key: &str| args[key].as_str().unwrap_or_default();
        let target = if action == "discard" {
            field("docId").to_string()
        } else {
            comparable(field("path"), Path::new("/"))
                .to_string_lossy()
                .into_owned()
        };
        let allowance = client.map(|c| (c.to_string(), action, target));
        if let Some(found) = &allowance {
            if self.allowed.lock().unwrap().contains(found) {
                return true;
            }
        }
        let id = format!("ext-{}", self.next.fetch_add(1, Ordering::SeqCst));
        let (reply, answer) = oneshot::channel();
        let card = json!({
            "requestId": id, "client": client, "tool": name,
            "summary": summary(&tool, args),
            "sessionScope": allowance.is_some(),
        });
        let pending = Pending {
            call: (client.map(str::to_string), request.to_string()),
            allowance,
            reply,
        };
        self.pending.lock().unwrap().insert(id.clone(), pending);
        // 시간 초과·연결 끊김(이 future가 버려짐) 어느 쪽이든 카드를 닫는다.
        let _open = Open { desk: self, id };
        log_dw("mcp external call held for the user");
        if !(self.emit)("mcp-permission", card) {
            return false;
        }
        matches!(tokio::time::timeout(self.wait, answer).await, Ok(Ok(true)))
    }

    /// 카드의 답. 이미 닫힌 요청이면 false.
    pub fn answer(&self, id: &str, allow: bool, session_scope: bool) -> bool {
        let Some(pending) = self.pending.lock().unwrap().remove(id) else {
            return false;
        };
        if allow && session_scope {
            self.allowed.lock().unwrap().extend(pending.allowance);
        }
        pending.reply.send(allow).is_ok()
    }

    /// 클라이언트가 그 요청을 거뒀다: 나중에 허용해도 돌지 않게 거절로 닫는다.
    fn cancel(&self, client: Option<&str>, request: &str) {
        let found: Vec<String> = self
            .pending
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.call.0.as_deref() == client && p.call.1 == request)
            .map(|(id, _)| id.clone())
            .collect();
        for id in found {
            self.close(&id);
        }
    }

    fn close(&self, id: &str) {
        // 보내는 쪽을 버리면 기다리던 호출은 거절로 끝난다.
        if self.pending.lock().unwrap().remove(id).is_some() {
            (self.emit)("mcp-permission-closed", json!({ "requestId": id }));
        }
    }
}

struct Open<'a> {
    desk: &'a Desk,
    id: String,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.desk.close(&self.id);
    }
}

/// 앱 전역 토큰으로 온 요청 하나: 도구를 돌리기 전에 `Desk`를 거친다.
pub struct Outside<'a> {
    pub inner: &'a dyn Bridge,
    pub desk: Arc<Desk>,
    pub client: Option<String>,
}

impl Bridge for Outside<'_> {
    fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
        self.inner.tools()
    }
    fn call<'a>(
        &'a self,
        _client: Option<&'a str>,
        name: &'a str,
        args: Value,
        request: String,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async move {
            // 이름은 이 쪽이 정한 것(요청에 적힌 이름이나 세션)만 믿는다.
            let client = self.client.as_deref();
            if !self.desk.allow(client, &request, name, &args).await {
                return Ok(super::refused());
            }
            self.inner.call(client, name, args, request).await
        })
    }
    fn cancel(&self, request: &str) {
        self.desk.cancel(self.client.as_deref(), request);
        self.inner.cancel(request)
    }
}

/// 화면에 실을 수 있는 이름: 제어·방향 바꿈 문자를 빼고 자른다.
fn clean(name: &str) -> Option<String> {
    let kept: String = name
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
        .collect();
    let cut: String = kept.trim().chars().take(MAX_NAME).collect();
    (!cut.is_empty()).then_some(cut)
}

/// 메시지에 적힌 클라이언트 이름: `initialize`의 `clientInfo`, 무상태판은 `_meta`.
pub fn declared_name(message: &Value) -> Option<String> {
    let params = &message["params"];
    let info = if message["method"] == "initialize" {
        &params["clientInfo"]
    } else {
        &params["_meta"]["io.modelcontextprotocol/clientInfo"]
    };
    info["name"].as_str().and_then(clean)
}

/// 이름을 `Mcp-Session-Id`에 담는다. 클라이언트가 그대로 되돌려 보내므로 서버에 상태가 없다.
pub fn session_id(name: &str) -> String {
    let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
    format!("{SESSION_PREFIX}{hex}")
}

pub fn name_from_session_id(id: &str) -> Option<String> {
    let hex = id.strip_prefix(SESSION_PREFIX)?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    clean(std::str::from_utf8(&bytes?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_round_trips_through_the_session_header() {
        for name in ["claude-code", "한 글 클라이언트"] {
            assert_eq!(
                name_from_session_id(&session_id(name)).as_deref(),
                Some(name)
            );
        }
        for bad in ["claude-code", "dw1-", "dw1-6", "dw1-zz", "dw1-ff"] {
            assert_eq!(name_from_session_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn declared_name_is_read_and_cleaned() {
        let init = json!({ "method": "initialize",
            "params": { "clientInfo": { "name": " co\u{202e}dex\n " } } });
        assert_eq!(declared_name(&init).as_deref(), Some("codex"));
        let stateless = json!({ "method": "tools/call", "params": { "_meta": {
            "io.modelcontextprotocol/clientInfo": { "name": "agy" } } } });
        assert_eq!(declared_name(&stateless).as_deref(), Some("agy"));
        assert_eq!(declared_name(&json!({ "method": "ping" })), None);
        let long = json!({ "method": "initialize",
            "params": { "clientInfo": { "name": "a".repeat(200) } } });
        assert_eq!(declared_name(&long).map(|n| n.len()), Some(MAX_NAME));
    }
}
