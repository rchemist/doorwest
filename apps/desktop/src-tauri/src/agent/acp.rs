//! ACP(Agent Client Protocol v1, stdio JSON-RPC) 선로: `agy acp`·`muse acp`.
// 출처: stablyai/orca src/main/acp/launch/acp-mcp-server.ts, acp-instructions.ts,
// requests/(permission·elicitation) (MIT).

use std::path::Path;

use serde_json::{json, Value};

use super::catalog::AgentKind;
use super::policy::MCP_PREFIX;
use super::protocol::{Effect, Message};
use super::rpc::{self, Ask, Reply, Rpc, Sent};

const SERVER: &str = "doorwest";

pub fn initialize() -> Value {
    json!({
        "protocolVersion": 1,
        // 파일·터미널은 주지 않는다. 문서는 MCP로만 다룬다.
        "clientCapabilities": {
            "fs": { "readTextFile": false, "writeTextFile": false },
            "terminal": false,
            "elicitation": { "form": {} },
        },
        "clientInfo": { "name": "doorwest", "title": "DoorWest", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn new_session(rpc: &Rpc) -> Value {
    let mut params = json!({
        "cwd": rpc.setup.cwd,
        "mcpServers": [{
            "type": "http",
            "name": SERVER,
            "url": rpc.setup.url,
            "headers": [{ "name": "Authorization", "value": format!("Bearer {}", rpc.setup.token) }],
        }],
    });
    if rpc.setup.kind == AgentKind::Agy {
        params["_meta"] = json!({ "antigravity": { "systemPrompt": { "append": rpc::instructions(rpc.setup.language) } } });
    }
    if let Some(target) = &rpc.setup.target {
        params["_meta"] = json!({ "doorwest": {
            "target": target, "system": crate::local::system(rpc.setup.language),
        }});
    }
    params
}

/// 잇지 못해 새 대화로 시작한다.
fn start_over(rpc: &mut Rpc) -> Effect {
    rpc.preamble = rpc.setup.kind == AgentKind::Muse;
    rpc::resumed(false)
}

/// 묻지 않고 실행하는 모드로 시작하는 에이전트가 있어 늘 "묻는" 모드로 바꾼다.
fn asking_mode(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Muse => "promptUnmatched",
        _ => "default",
    }
}

pub fn prompt(rpc: &mut Rpc, message: &Message) -> Effect {
    let mut blocks = Vec::new();
    if std::mem::take(&mut rpc.preamble) {
        blocks.push(json!({ "type": "text", "text": rpc::instructions(rpc.setup.language) }));
    }
    blocks.push(json!({ "type": "text", "text": rpc::context_line(message) }));
    blocks.push(json!({ "type": "text", "text": message.text }));
    for name in &message.attachments {
        let path = Path::new(&rpc.setup.cwd).join(name);
        blocks.push(json!({
            "type": "resource_link",
            "uri": format!("file://{}", encode_path(&path.to_string_lossy())),
            "name": name,
        }));
    }
    let params = json!({ "sessionId": rpc.session_id, "prompt": blocks });
    rpc.call(Sent::Turn, "session/prompt", params)
}

fn encode_path(path: &str) -> String {
    path.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn cancel(rpc: &mut Rpc) -> Vec<Effect> {
    vec![Effect::Write(rpc::notification(
        "session/cancel",
        json!({ "sessionId": rpc.session_id }),
    ))]
}

pub fn on_response(rpc: &mut Rpc, what: Sent, result: Result<&Value, &Value>) -> Vec<Effect> {
    match (what, result) {
        (Sent::Initialize, Ok(result)) => {
            if result["agentCapabilities"]["mcpCapabilities"]["http"] != true {
                return rpc.fatal(
                    "needs-update",
                    "the agent cannot connect to an HTTP MCP server",
                );
            }
            let can_load = result["agentCapabilities"]["loadSession"] == true;
            let mut params = new_session(rpc);
            match rpc.setup.resume.clone() {
                Some(id) if can_load => {
                    params["sessionId"] = id.into();
                    rpc.loading = true;
                    vec![rpc.call(Sent::Resume, "session/load", params)]
                }
                earlier => {
                    let mut out: Vec<Effect> =
                        earlier.map(|_| start_over(rpc)).into_iter().collect();
                    out.push(rpc.call(Sent::Session, "session/new", params));
                    out
                }
            }
        }
        (Sent::Resume, Ok(result)) => {
            rpc.loading = false;
            let id = rpc.setup.resume.clone().unwrap_or_default();
            // load의 답에는 모드 목록이 없을 수 있다. 그때는 set_mode가 실패하면 끝난다.
            let mode = asking_mode(rpc.setup.kind);
            let lacks = result["modes"]["availableModes"]
                .as_array()
                .is_some_and(|m| !m.iter().any(|m| m["id"] == mode));
            if lacks {
                return rpc.fatal("unsafe-tools", "the agent has no mode that asks first");
            }
            rpc.session_id = Some(id.clone());
            let params = json!({ "sessionId": id, "modeId": mode });
            vec![
                rpc::resumed(true),
                rpc.call(Sent::Mode, "session/set_mode", params),
            ]
        }
        (Sent::Resume, Err(_)) => {
            rpc.loading = false;
            let params = new_session(rpc);
            vec![
                start_over(rpc),
                rpc.call(Sent::Session, "session/new", params),
            ]
        }
        (Sent::Session, Ok(result)) => {
            let Some(id) = result["sessionId"].as_str() else {
                return rpc.fatal("failed", "no session id");
            };
            let mode = asking_mode(rpc.setup.kind);
            let has_mode = result["modes"]["availableModes"]
                .as_array()
                .is_some_and(|m| m.iter().any(|m| m["id"] == mode));
            if !has_mode {
                return rpc.fatal("unsafe-tools", "the agent has no mode that asks first");
            }
            rpc.session_id = Some(id.to_string());
            let params = json!({ "sessionId": id, "modeId": mode });
            vec![rpc.call(Sent::Mode, "session/set_mode", params)]
        }
        (Sent::Mode, Ok(_)) => {
            let id = rpc.session_id.clone().unwrap_or_default();
            rpc.session_ready(&id)
        }
        (Sent::Turn, Ok(result)) => {
            if !result["usage"].is_null() {
                rpc.usage = result["usage"].clone();
            }
            match result["stopReason"].as_str() {
                Some("cancelled") => {
                    rpc.interrupted = true;
                    rpc.turn_done(None)
                }
                Some("refusal") => rpc.turn_done(Some(("failed", "refusal".into()))),
                _ => rpc.turn_done(None),
            }
        }
        (Sent::Turn, Err(error)) => rpc.turn_done(Some(rpc::error_kind(error))),
        (Sent::Interrupt, _) => Vec::new(),
        (_, Err(error)) => {
            let (kind, message) = rpc::error_kind(error);
            rpc.fatal(kind, &message)
        }
    }
}

/// 앱 MCP 도구 이름(`mcp__doorwest__x`)과 인자. 에이전트마다 알리는 모양이 다르다.
fn mcp_call(call: &Value) -> Option<(String, Value)> {
    let raw = &call["rawInput"];
    // agy: rawInput = {ServerName, ToolName, Arguments}
    if let (Some(server), Some(tool)) = (raw["ServerName"].as_str(), raw["ToolName"].as_str()) {
        let name = if server == SERVER {
            format!("{MCP_PREFIX}{tool}")
        } else {
            format!("mcp__{server}__{tool}")
        };
        return Some((name, raw["Arguments"].clone()));
    }
    for key in ["name", "title"] {
        let text = call[key].as_str().unwrap_or_default();
        for prefix in [MCP_PREFIX, "doorwest__", "doorwest.", "doorwest/"] {
            if let Some((_, rest)) = text.split_once(prefix) {
                let tool: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !tool.is_empty() {
                    return Some((format!("{MCP_PREFIX}{tool}"), raw.clone()));
                }
            }
        }
    }
    None
}

/// 정책에 넣을 도구와 인자. 모르는 종류는 정책이 거부하는 이름으로 남긴다.
fn tool_of(call: &Value) -> (String, Value) {
    if let Some(found) = mcp_call(call) {
        return found;
    }
    let raw = &call["rawInput"];
    let first = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| raw[*k].as_str())
            .or_else(|| call["locations"][0]["path"].as_str())
    };
    match call["kind"].as_str() {
        Some("read") => (
            "Read".into(),
            json!({ "file_path": first(&["Path", "path", "file_path", "AbsolutePath"]) }),
        ),
        Some("search") => (
            "Grep".into(),
            json!({ "path": first(&["Path", "path", "SearchPath", "DirectoryPath"]) }),
        ),
        Some("fetch") => (
            "WebFetch".into(),
            json!({ "url": raw["Url"].as_str().or_else(|| raw["url"].as_str()) }),
        ),
        _ => {
            let title = call["title"].as_str().or_else(|| call["name"].as_str());
            (title.unwrap_or("tool").to_string(), raw.clone())
        }
    }
}

pub fn on_request(rpc: &mut Rpc, id: &Value, method: &str, params: &Value) -> Vec<Effect> {
    match method {
        "session/request_permission" => {
            let call = &params["toolCall"];
            let (tool, input) = tool_of(call);
            let option = |kind: &str| {
                params["options"]
                    .as_array()?
                    .iter()
                    .find(|o| o["kind"] == kind)?["optionId"]
                    .as_str()
                    .map(str::to_string)
            };
            rpc.permission(Ask {
                rpc_id: id.clone(),
                tool,
                input,
                tool_call: call["toolCallId"].as_str().unwrap_or_default().to_string(),
                reply: Reply::Permission {
                    allow: option("allow_once"),
                    reject: option("reject_once"),
                },
            })
        }
        "elicitation/create" if params["mode"].as_str().unwrap_or("form") == "form" => {
            let (questions, fields) = rpc::form(
                params["message"].as_str().unwrap_or_default(),
                &params["requestedSchema"],
            );
            rpc.question(
                Ask {
                    rpc_id: id.clone(),
                    tool: "AskUserQuestion".into(),
                    input: Value::Null,
                    tool_call: String::new(),
                    reply: Reply::Form(fields),
                },
                questions,
            )
        }
        "elicitation/create" => vec![rpc::respond(id, json!({ "action": "decline" }))],
        _ => vec![rpc::unsupported(id)],
    }
}

/// agy가 자기 MCP 도구 설명 파일을 읽는 것은 단계에 보이지 않는다.
fn hidden(call: &Value) -> bool {
    call["locations"][0]["path"]
        .as_str()
        .is_some_and(|p| p.contains("/antigravity-cli/mcp/"))
}

pub fn on_notification(rpc: &mut Rpc, method: &str, params: &Value) -> Vec<Effect> {
    if method != "session/update" || rpc.loading {
        return Vec::new();
    }
    let update = &params["update"];
    match update["sessionUpdate"].as_str().unwrap_or_default() {
        "agent_message_chunk" => {
            rpc.text_delta(update["content"]["text"].as_str().unwrap_or_default())
        }
        kind @ ("tool_call" | "tool_call_update") => {
            let Some(id) = update["toolCallId"].as_str() else {
                return Vec::new();
            };
            if hidden(update) {
                return Vec::new();
            }
            let mut out = Vec::new();
            // 이름 없는 갱신으로는 새 단계를 만들지 않는다.
            if kind == "tool_call" {
                let (name, input) = tool_of(update);
                out.extend(rpc.tool_start(id, &name, &input));
            }
            let state = update["status"].as_str().unwrap_or_default();
            if state == "completed" || state == "failed" {
                let result = if update["rawOutput"].is_null() {
                    &update["content"]
                } else {
                    &update["rawOutput"]
                };
                out.extend(rpc.tool_end(id, state == "completed", result));
            }
            out
        }
        "usage_update" => {
            rpc.usage = json!({ "used": update["used"], "size": update["size"] });
            Vec::new()
        }
        _ => Vec::new(),
    }
}
