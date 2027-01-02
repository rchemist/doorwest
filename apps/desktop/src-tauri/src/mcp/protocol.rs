//! MCP의 JSON-RPC 2.0 해석. HTTP와 웹뷰를 모르는 순수 층 — 도구는 `Bridge`가 돌린다.
//!
//! 상태를 두지 않는다: `initialize` 없이 온 `tools/*`(2026-07-28 무상태 클라이언트)도 받는다.

use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

use serde_json::{json, Value};

use crate::log_dw;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

/// 구판 handshake로 받는 판. 마지막이 최신.
const PROTOCOL_VERSIONS: [&str; 2] = ["2025-06-18", "2025-11-25"];

const INSTRUCTIONS: &str = "DoorWest edits the HWP/HWPX, DOCX, XLSX and PPTX documents open in the desktop app. \
Start with open_documents to get docId values (or doc_create for a new document). \
Read before you write. Call doc_guide for the workflow and the doc_edit operations.";

pub type BridgeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, BridgeError>> + Send + 'a>>;

/// 앱(웹뷰)이 답하지 못한 까닭.
#[derive(Debug, PartialEq)]
pub enum BridgeError {
    Timeout,
    Unavailable,
}

/// 도구가 건드리는 것. 문서 도구는 docId마다 한 줄로 웹뷰에서 차례로 돌아가므로, 같은 문서의 다음
/// 호출은 시간을 넘긴 호출이 끝난 뒤에야 시작한다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Read,
    /// 문서 글을 바꾼다.
    Change,
    /// 열기·저장·닫기·새 문서.
    App,
}

/// 도구가 건드리는 것과 그 줄(문서 도구는 docId). 줄이 없는 도구는 None.
pub(super) fn subject(name: &str, args: &Value) -> Option<(Kind, String)> {
    let doc = || {
        args["docId"]
            .as_str()
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
    };
    let kind = match name {
        "doc_write" | "doc_edit" | "template_fill" => Kind::Change,
        "doc_command" => {
            if args["op"] == "list_commands" {
                Kind::Read
            } else {
                Kind::Change
            }
        }
        "doc_read" | "doc_find" | "doc_info" | "doc_outline" | "doc_selection" | "doc_check"
        | "doc_render" => Kind::Read,
        "doc_create" | "open_documents" => return Some((Kind::App, String::new())),
        _ => return None,
    };
    Some((kind, doc()?))
}

impl BridgeError {
    /// 모델에게 주는 설명. 시간을 넘긴 호출은 웹뷰가 계속 돌리므로 도구 종류별로 다르게 적는다.
    fn message(&self, name: &str, args: &Value) -> &'static str {
        match self {
            BridgeError::Timeout => match subject(name, args).map(|(kind, _)| kind) {
                Some(Kind::Change) => "The app did not answer in time. The change may still be applied: it is still running or waiting in the app. Do not send the same change again. Call doc_read on the document first. It is answered only after that call has ended, and its note tells you whether the change was applied. Then pass the changeSeqAfter of that read as expectedChangeSeq.",
                Some(Kind::App) => "The app did not answer in time. The request may still be completed in the app. Do not send it again yet. Call open_documents with action \"list\" first to see which documents are open.",
                _ => "The app did not answer in time. This call changes nothing: you can try again.",
            },
            BridgeError::Unavailable => "The app window is not available.",
        }
    }
}

/// 도구를 실제로 돌리는 쪽.
pub trait Bridge: Send + Sync {
    /// 웹뷰가 알려 준 도구 정의(MCP Tool 모양).
    fn tools(&self) -> BridgeFuture<'_, Vec<Value>>;
    /// 도구 하나를 돌려 MCP CallToolResult를 받는다.
    /// `request`는 JSON-RPC 요청 id. `client`는 부른 쪽의 이름(모르면 None): 시간을 넘긴 호출의
    /// 뒤늦은 답은 부른 쪽과 문서마다 따로 적어 둔다.
    fn call<'a>(
        &'a self,
        client: Option<&'a str>,
        name: &'a str,
        args: Value,
        request: String,
    ) -> BridgeFuture<'a, Value>;
    /// 클라이언트가 그 요청을 그만 기다린다(`notifications/cancelled`).
    fn cancel(&self, _request: &str) {}
}

/// HTTP 층으로 돌려줄 답.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// 알림·클라이언트 응답: 202, 본문 없음.
    Accepted,
    /// JSON-RPC 응답.
    Json(Value),
    /// 요청 자체를 읽지 못한 JSON-RPC 오류(HTTP 400).
    Rejected(Value),
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn negotiate(params: &Value) -> &'static str {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    PROTOCOL_VERSIONS
        .into_iter()
        .find(|v| Some(*v) == asked)
        .unwrap_or(PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1])
}

pub(super) fn tool_error(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// 본문 하나를 처리한다.
pub async fn handle(body: &[u8], bridge: &dyn Bridge) -> Reply {
    let Ok(msg) = serde_json::from_slice::<Value>(body) else {
        return Reply::Rejected(error(Value::Null, PARSE_ERROR, "Parse error"));
    };
    let Some(obj) = msg.as_object() else {
        let reason = if msg.is_array() {
            "Batch requests are not supported"
        } else {
            "Invalid request"
        };
        return Reply::Rejected(error(Value::Null, INVALID_REQUEST, reason));
    };
    let id = obj.get("id").cloned();
    let method = match obj.get("method") {
        Some(Value::String(m)) => m.as_str(),
        // 서버가 보낸 요청에 대한 응답 모양(우리는 보내지 않지만 조용히 받는다).
        None if obj.contains_key("result") || obj.contains_key("error") => return Reply::Accepted,
        _ => {
            return Reply::Rejected(error(
                id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "Invalid request",
            ))
        }
    };
    // 알림(id 없음)은 응답하지 않는다.
    let Some(id) = id else {
        if method == "notifications/cancelled" {
            if let Some(request) = obj.get("params").and_then(|p| p.get("requestId")) {
                bridge.cancel(&request.to_string());
            }
        }
        return Reply::Accepted;
    };
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    Reply::Json(match method {
        "initialize" => ok(
            id,
            json!({
                "protocolVersion": negotiate(&params),
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "doorwest", "version": env!("CARGO_PKG_VERSION") },
                "instructions": INSTRUCTIONS,
            }),
        ),
        "ping" => ok(id, json!({})),
        "tools/list" => match bridge.tools().await {
            Ok(tools) => ok(id, json!({ "tools": tools })),
            Err(e) => error(id, INTERNAL_ERROR, e.message("", &Value::Null)),
        },
        "tools/call" => call_tool(id, &params, bridge).await,
        _ => error(id, METHOD_NOT_FOUND, "Method not found"),
    })
}

async fn call_tool(id: Value, params: &Value, bridge: &dyn Bridge) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return error(id, INVALID_PARAMS, "params.name must be a string");
    };
    let args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(v) if v.is_object() => v.clone(),
        Some(_) => return error(id, INVALID_PARAMS, "params.arguments must be an object"),
    };
    let tools = match bridge.tools().await {
        Ok(tools) => tools,
        // 아직 보내지 않은 호출이다: 바뀐 것이 없다.
        Err(e) => return ok(id, tool_error(e.message("", &Value::Null))),
    };
    if !tools
        .iter()
        .any(|t| t.get("name").and_then(Value::as_str) == Some(name))
    {
        return error(id, INVALID_PARAMS, "Unknown tool");
    }
    let started = Instant::now();
    let timed_out = BridgeError::Timeout.message(name, &args);
    let gone = BridgeError::Unavailable.message("", &Value::Null);
    let result = bridge
        .call(None, name, args, id.to_string())
        .await
        .unwrap_or_else(|e| {
            tool_error(if e == BridgeError::Timeout {
                timed_out
            } else {
                gone
            })
        });
    let failed = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // 도구 이름만 남긴다(위에서 목록에 있는 이름으로 확인했다). 인자·문서 글은 남기지 않는다.
    log_dw(&format!(
        "mcp_call name={name} ms={} ok={}",
        started.elapsed().as_millis(),
        !failed
    ));
    ok(id, result)
}
