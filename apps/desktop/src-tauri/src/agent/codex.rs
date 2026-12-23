//! Codex `app-server`(stdio JSON-RPC) 선로. `codex-acp` 어댑터 대신 CLI에 든 것을 쓴다.
// 출처: stablyai/orca src/main/codex/app-server/ (MIT) — 연결 순서(initialize → initialized →
// thread/start → turn/start). 메시지 모양은 codex 0.177.4의 `app-server generate-json-schema`와
// 실측으로 확인했다.

use std::path::Path;

use serde_json::{json, Value};

use super::policy::MCP_PREFIX;
use super::protocol::{Effect, Message};
use super::rpc::{self, Ask, Reply, Rpc, Sent};

/// 사용자 설정의 `doorwest`(다른 AI 앱에 연결)와 겹치면 두 설정이 섞여 시작하지 못한다.
pub const SERVER: &str = "doorwest_app";
/// 첨부 글을 그대로 싣는 상한. 명령을 끈 세션은 파일을 읽지 못한다.
const INLINE_LIMIT: u64 = 200_000;

pub fn initialize() -> Value {
    json!({
        "clientInfo": { "name": "doorwest", "title": "DoorWest", "version": env!("CARGO_PKG_VERSION") },
        "capabilities": { "experimentalApi": true },
    })
}

fn new_thread(rpc: &Rpc) -> Value {
    let mut config = serde_json::Map::new();
    config.insert(
        format!("mcp_servers.{SERVER}"),
        json!({
            "url": rpc.setup.url,
            "http_headers": { "Authorization": format!("Bearer {}", rpc.setup.token) },
            "tool_timeout_sec": 310,
        }),
    );
    // 웹 검색은 서버에서 묻지 않고 돌아 끈다.
    config.insert("web_search".into(), "disabled".into());
    json!({
        "cwd": rpc.setup.cwd,
        "approvalPolicy": "on-request",
        "sandbox": "read-only",
        "developerInstructions": rpc::instructions(rpc.setup.language),
        "config": config,
    })
}

fn attachment(cwd: &str, name: &str) -> Value {
    let path = Path::new(cwd).join(name);
    let lower = name.to_lowercase();
    if [".png", ".jpg", ".jpeg", ".gif", ".webp"]
        .iter()
        .any(|e| lower.ends_with(e))
    {
        return json!({ "type": "localImage", "path": path });
    }
    let small = std::fs::metadata(&path).is_ok_and(|m| m.len() <= INLINE_LIMIT);
    let text = small.then(|| std::fs::read_to_string(&path).ok()).flatten();
    let body = match text {
        Some(text) => format!("Attached: {name}\n<document_content>\n{text}\n</document_content>"),
        None => format!(
            "Attached: {name} at {} (you cannot read it directly; open HWP, HWPX, DOCX, XLSX and PPTX with \
             open_documents, and tell the user if it is another format)",
            path.display()
        ),
    };
    json!({ "type": "text", "text": body })
}

pub fn prompt(rpc: &mut Rpc, message: &Message) -> Effect {
    let mut input = vec![
        json!({ "type": "text", "text": rpc::context_line(message) }),
        json!({ "type": "text", "text": message.text }),
    ];
    input.extend(
        message
            .attachments
            .iter()
            .map(|name| attachment(&rpc.setup.cwd, name)),
    );
    let params = json!({ "threadId": rpc.session_id, "input": input });
    rpc.call(Sent::Turn, "turn/start", params)
}

pub fn cancel(rpc: &mut Rpc) -> Vec<Effect> {
    match rpc.turn_id.clone() {
        Some(turn) => {
            let params = json!({ "threadId": rpc.session_id, "turnId": turn });
            vec![rpc.call(Sent::Interrupt, "turn/interrupt", params)]
        }
        // turn/start의 답이 오면 그때 멈춘다.
        None => Vec::new(),
    }
}

pub fn on_response(rpc: &mut Rpc, what: Sent, result: Result<&Value, &Value>) -> Vec<Effect> {
    match (what, result) {
        (Sent::Initialize, Ok(_)) => {
            let mut params = new_thread(rpc);
            let call = match rpc.setup.resume.clone() {
                Some(id) => {
                    params["threadId"] = id.into();
                    params["excludeTurns"] = true.into();
                    rpc.call(Sent::Resume, "thread/resume", params)
                }
                None => rpc.call(Sent::Session, "thread/start", params),
            };
            vec![
                Effect::Write(rpc::notification("initialized", json!({}))),
                call,
            ]
        }
        (Sent::Resume, Ok(result)) => {
            let mut out = vec![rpc::resumed(true)];
            out.extend(on_response(rpc, Sent::Session, Ok(result)));
            out
        }
        (Sent::Resume, Err(_)) => {
            let params = new_thread(rpc);
            vec![
                rpc::resumed(false),
                rpc.call(Sent::Session, "thread/start", params),
            ]
        }
        (Sent::Session, Ok(result)) => match result["thread"]["id"].as_str() {
            Some(id) => {
                rpc.transcript = result["thread"]["path"].as_str().map(str::to_string);
                rpc.session_ready(id)
            }
            None => rpc.fatal("failed", "no thread id"),
        },
        (Sent::Turn, Ok(result)) => {
            rpc.turn_id = result["turn"]["id"].as_str().map(str::to_string);
            if rpc.interrupted {
                cancel(rpc)
            } else {
                Vec::new()
            }
        }
        (Sent::Turn, Err(error)) => rpc.turn_done(Some(rpc::error_kind(error))),
        (Sent::Interrupt | Sent::Mode, _) => Vec::new(),
        (_, Err(error)) => {
            let (kind, message) = rpc::error_kind(error);
            rpc.fatal(kind, &message)
        }
    }
}

fn mcp_name(server: &str, tool: &str) -> String {
    if server == SERVER {
        format!("{MCP_PREFIX}{tool}")
    } else {
        format!("mcp__{server}__{tool}")
    }
}

pub fn on_request(rpc: &mut Rpc, id: &Value, method: &str, params: &Value) -> Vec<Effect> {
    let ask = |tool: String, input: Value, reply: Reply| Ask {
        rpc_id: id.clone(),
        tool,
        input,
        tool_call: params["itemId"].as_str().unwrap_or_default().to_string(),
        reply,
    };
    match method {
        "mcpServer/elicitation/request" => {
            let server = params["serverName"].as_str().unwrap_or_default();
            let meta = &params["_meta"];
            if meta["codex_approval_kind"] == "mcp_tool_call" {
                let tool = meta["tool_name"].as_str().unwrap_or_default();
                let input = meta["tool_params"].clone();
                return rpc.permission(ask(mcp_name(server, tool), input, Reply::Approval));
            }
            if server != SERVER || params["mode"] != "form" {
                return vec![rpc::respond(id, json!({ "action": "decline" }))];
            }
            let (questions, fields) = rpc::form(
                params["message"].as_str().unwrap_or_default(),
                &params["requestedSchema"],
            );
            rpc.question(
                ask("AskUserQuestion".into(), Value::Null, Reply::Form(fields)),
                questions,
            )
        }
        "item/tool/requestUserInput" => {
            let mut ids = Vec::new();
            let mut questions = Vec::new();
            for q in params["questions"].as_array().into_iter().flatten() {
                let (Some(key), Some(text)) = (q["id"].as_str(), q["question"].as_str()) else {
                    continue;
                };
                let options = q["options"].as_array().cloned().unwrap_or_default();
                ids.push((text.to_string(), key.to_string()));
                questions.push(json!({ "question": text, "options": options }));
            }
            rpc.question(
                ask("AskUserQuestion".into(), Value::Null, Reply::UserInput(ids)),
                questions,
            )
        }
        // 명령·파일 고치기·권한 넓히기는 이 앱에서 하지 않는다.
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            vec![rpc::respond(id, json!({ "decision": "decline" }))]
        }
        "item/permissions/requestApproval" => {
            vec![rpc::respond(
                id,
                json!({ "permissions": {}, "scope": "turn" }),
            )]
        }
        _ => vec![rpc::unsupported(id)],
    }
}

/// `account/rateLimits/updated`의 창(5시간·7일). 리셋 시각은 epoch ms.
fn rate_limits(snapshot: &Value) -> Vec<Value> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let window = &snapshot[*key];
            let name = match window["windowDurationMins"].as_u64()? {
                300 => "five_hour",
                10_080 => "seven_day",
                _ => return None,
            };
            Some(json!({
                "type": "rate_limit",
                "window": name,
                "utilization": (window["usedPercent"].as_f64()? / 100.0).clamp(0.0, 1.0),
                "resetsAt": window["resetsAt"].as_u64()? * 1000,
            }))
        })
        .collect()
}

fn turn_error(error: &Value) -> (&'static str, String) {
    let message = error["message"].as_str().unwrap_or_default().to_string();
    let kind = match error["codexErrorInfo"].as_str() {
        Some("unauthorized") => "signed-out",
        Some("usageLimitExceeded" | "rateLimitExceeded") => "rate-limit",
        Some("serverOverloaded") => "overloaded",
        _ => "failed",
    };
    (kind, message)
}

fn on_item(rpc: &mut Rpc, item: &Value, done: bool) -> Vec<Effect> {
    let id = item["id"].as_str().unwrap_or_default();
    match item["type"].as_str().unwrap_or_default() {
        "agentMessage" if done => rpc.text_done(item["text"].as_str()),
        "mcpToolCall" => {
            let name = mcp_name(
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default(),
            );
            let mut out = rpc.tool_start(id, &name, &item["arguments"]);
            if done {
                let ok = item["status"] == "completed" && item["error"].is_null();
                out.extend(rpc.tool_end(id, ok, &item["result"]));
            }
            out
        }
        _ => Vec::new(),
    }
}

pub fn on_notification(rpc: &mut Rpc, method: &str, params: &Value) -> Vec<Effect> {
    match method {
        "item/agentMessage/delta" => rpc.text_delta(params["delta"].as_str().unwrap_or_default()),
        "item/started" => on_item(rpc, &params["item"], false),
        "item/completed" => on_item(rpc, &params["item"], true),
        "thread/tokenUsage/updated" => {
            rpc.usage = params["tokenUsage"]["last"].clone();
            Vec::new()
        }
        "account/rateLimits/updated" => rate_limits(&params["rateLimits"])
            .into_iter()
            .map(Effect::Emit)
            .collect(),
        "turn/completed" => {
            let turn = &params["turn"];
            match turn["status"].as_str() {
                Some("failed") => rpc.turn_done(Some(turn_error(&turn["error"]))),
                Some("interrupted") => {
                    rpc.interrupted = true;
                    rpc.turn_done(None)
                }
                _ => rpc.turn_done(None),
            }
        }
        _ => Vec::new(),
    }
}
