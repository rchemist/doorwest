//! `--local-agent`: 앱이 자기 실행 파일로 띄우는 에이전트. stdio로 ACP를 말하고(agent/acp.rs가 받는
//! 만큼만), 모델 서버와 앱의 MCP 사이에서 도구를 돌린다. 문서 동작의 허락은 앱의 문(session.rs의
//! `SessionGate`)이 묻는다 — 이 프로세스는 파일을 쓰지 않는다(대화 기록 하나만 작업 폴더에 둔다).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};

use super::chat::{self, Call, Fail, Target};

/// 한 요청에서 모델을 부르는 횟수의 끝. 도는 모델을 멈춘다.
const MAX_STEPS: usize = 80;
/// 같은 호출을 되풀이하면 알려 주는 횟수와 멈추는 횟수.
const REPEAT_HINT: usize = 2;
const REPEAT_STOP: usize = 5;
/// 한 답의 길이(토큰).
const MAX_OUTPUT: u64 = 12_288;
/// 첨부한 글 파일을 싣는 길이(글자).
const MAX_ATTACHED: usize = 60_000;
/// 앱이 쓰기를 기다리는 시간(300초)보다 길게.
const TOOL_WAIT: Duration = Duration::from_secs(330);
const HISTORY: &str = "conversation.json";
const ASK: &str = "ask_user";
const CALCULATE: &str = "calculate";
const REMOVED: &str =
    "[This earlier result was removed to save space. Call the tool again if you need it.]";

fn write(message: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}").and_then(|()| out.flush());
}

fn update(session: &str, update: Value) {
    write(json!({
        "jsonrpc": "2.0", "method": "session/update",
        "params": { "sessionId": session, "update": update },
    }));
}

/// 앱에 물은 질문의 답을 기다리는 칸.
type Waiting = Rc<RefCell<HashMap<u64, oneshot::Sender<Value>>>>;

pub struct Mcp {
    http: reqwest::Client,
    url: String,
    auth: String,
}

impl Mcp {
    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let answer = self
            .http
            .post(&self.url)
            .header("authorization", &self.auth)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string())
            .send()
            .await
            .map_err(|_| "The app did not answer.")?;
        let bytes = answer
            .bytes()
            .await
            .map_err(|_| "The app did not answer.")?;
        let mut value: Value =
            serde_json::from_slice(&bytes).map_err(|_| "The app gave an unreadable answer.")?;
        match value["error"]["message"].as_str() {
            Some(message) => Err(message.to_string()),
            None => Ok(value["result"].take()),
        }
    }
}

/// 모델에 주는 도구 목록(OpenAI function 모양).
pub fn tools_for(listed: &[Value], mail: bool, vision: bool) -> Vec<Value> {
    let mut out: Vec<Value> = listed
        .iter()
        .filter(|t| {
            let name = t["name"].as_str().unwrap_or_default();
            let mailing = name.starts_with("mail_") || name == "task_update";
            // 그림을 못 보는 모델에게 쪽 그림은 쓸모가 없다.
            (mail || !mailing) && (vision || name != "doc_render")
        })
        .map(|t| {
            json!({ "type": "function", "function": {
                "name": t["name"], "description": t["description"], "parameters": t["inputSchema"],
            }})
        })
        .collect();
    out.push(json!({ "type": "function", "function": {
        "name": ASK,
        "description": "Ask the user for facts that no open document gives (a date, a name, a choice). Put all questions in one call. The answers come back as text.",
        "parameters": {
            "type": "object",
            "properties": { "questions": {
                "type": "array", "minItems": 1, "maxItems": 4,
                "items": {
                    "type": "object",
                    "properties": {
                        "question": { "type": "string", "description": "One question in the user's language." },
                        "options": { "type": "array", "items": { "type": "string" }, "description": "Optional suggested answers. The user can always type another one." },
                    },
                    "required": ["question"],
                },
            }},
            "required": ["questions"],
        },
    }}));
    out.push(json!({ "type": "function", "function": {
        "name": CALCULATE,
        "description": "Work out sums, differences, percentages and ratios exactly. Use it for every number that is not written in a document. Example: [\"(4200-3880)/3880*100\", \"4200/4120*100\"].",
        "parameters": {
            "type": "object",
            "properties": { "expressions": {
                "type": "array", "minItems": 1, "maxItems": 40,
                "items": { "type": "string", "description": "Numbers with + - * / and parentheses." },
            }},
            "required": ["expressions"],
        },
    }}));
    out
}

/// 질문을 ACP elicitation form으로.
fn question_form(args: &Value) -> Option<Value> {
    let mut fields = serde_json::Map::new();
    for (n, q) in args["questions"].as_array()?.iter().take(4).enumerate() {
        let text = q["question"].as_str().or_else(|| q.as_str())?.trim();
        if text.is_empty() {
            continue;
        }
        let mut field = json!({ "type": "string", "title": text });
        let options: Vec<&str> = q["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !options.is_empty() {
            field["enum"] = json!(options);
        }
        fields.insert(format!("q{n}"), field);
    }
    (!fields.is_empty()).then(|| json!({ "type": "object", "properties": fields }))
}

fn message_bytes(message: &Value) -> usize {
    // 그림은 글자 수로 세지 않는다(모델마다 수백~천여 토큰).
    match &message["content"] {
        Value::Array(parts) => parts
            .iter()
            .map(|p| p["text"].as_str().map_or(4000, str::len))
            .sum(),
        content => content.as_str().map_or(0, str::len) + message["tool_calls"].to_string().len(),
    }
}

/// 대화가 `limit` 바이트를 넘으면 오래된 도구 결과부터 비운다. 줄여도 넘으면 false.
pub fn fit(messages: &mut [Value], fixed: usize, limit: usize) -> bool {
    let mut total = fixed + messages.iter().map(message_bytes).sum::<usize>();
    let results: Vec<usize> = (0..messages.len())
        .filter(|&i| messages[i]["role"] == "tool")
        .collect();
    // 마지막 결과 둘은 지금 쓰는 것이라 둔다.
    for &i in results.iter().take(results.len().saturating_sub(2)) {
        if total <= limit {
            break;
        }
        let was = message_bytes(&messages[i]);
        if was > REMOVED.len() {
            messages[i]["content"] = REMOVED.into();
            total -= was - REMOVED.len();
        }
    }
    total <= limit
}

/// 중지로 끊긴 대화를 다음 요청에 쓸 수 있게 맞춘다: 답 없는 도구 호출에 답을 단다.
pub fn settle(messages: &mut Vec<Value>) {
    let Some(at) = messages.iter().rposition(|m| m["tool_calls"].is_array()) else {
        return;
    };
    let calls = messages[at]["tool_calls"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for call in calls {
        let answered = messages[at + 1..]
            .iter()
            .any(|m| m["tool_call_id"] == call["id"]);
        if !answered {
            messages.push(json!({
                "role": "tool", "tool_call_id": call["id"], "name": call["function"]["name"],
                "content": "The user stopped this. It may or may not have been applied.",
            }));
        }
    }
}

/// MCP 결과에서 모델이 읽을 글과 그림.
fn read_result(result: &Value) -> (String, Vec<String>) {
    let mut text = Vec::new();
    let mut images = Vec::new();
    for part in result["content"].as_array().into_iter().flatten() {
        if let Some(t) = part["text"].as_str() {
            text.push(t.to_string());
        } else if let Some(data) = part["data"].as_str() {
            let kind = part["mimeType"].as_str().unwrap_or("image/png");
            images.push(format!("data:{kind};base64,{data}"));
        }
    }
    (text.join("\n"), images)
}

struct Chat {
    id: String,
    dir: PathBuf,
    target: Target,
    system: String,
    mail: bool,
    mcp: Mcp,
    http: reqwest::Client,
    tools: Vec<Value>,
    messages: Vec<Value>,
    /// 바이트마다의 토큰 수(서버가 센 값으로 고쳐 간다).
    density: f64,
    asked: u64,
    calls: u64,
}

impl Chat {
    fn save(&self) {
        // 그림은 남기지 않는다.
        let kept: Vec<&Value> = self
            .messages
            .iter()
            .filter(|m| !m["content"].is_array())
            .collect();
        let path = self.dir.join(HISTORY);
        if let Ok(body) = serde_json::to_vec(&kept) {
            let _ = crate::agent::write_private(&path, &body);
        }
    }

    fn load(&mut self) -> bool {
        let read = std::fs::read(self.dir.join(HISTORY)).ok();
        let Some(Value::Array(list)) = read.and_then(|b| serde_json::from_slice(&b).ok()) else {
            return false;
        };
        self.messages = list;
        settle(&mut self.messages);
        true
    }

    fn user_message(&self, prompt: &Value) -> Value {
        let mut text = Vec::new();
        let mut images = Vec::new();
        for block in prompt.as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => text.push(block["text"].as_str().unwrap_or_default().to_string()),
                Some("resource_link") => {
                    let name = block["name"].as_str().unwrap_or_default();
                    match attached(&self.dir, name) {
                        Attached::Text(body) => text.push(format!(
                            "Attached: {name}\n<document_content>\n{body}\n</document_content>"
                        )),
                        Attached::Image(url) if self.target.vision => {
                            text.push(format!("Attached: {name} (image)"));
                            images.push(url);
                        }
                        _ => text.push(format!(
                            "Attached: {name}. You cannot read this file. Tell the user to open it in DoorWest if it is a document, or to paste its text."
                        )),
                    }
                }
                _ => {}
            }
        }
        let text = text.join("\n\n");
        if images.is_empty() {
            return json!({ "role": "user", "content": text });
        }
        let mut parts = vec![json!({ "type": "text", "text": text })];
        parts.extend(
            images
                .iter()
                .map(|u| json!({ "type": "image_url", "image_url": { "url": u } })),
        );
        json!({ "role": "user", "content": parts })
    }

    /// 지금 대화로 모델을 한 번 부른다.
    async fn think(&mut self) -> Result<chat::Reply, Fail> {
        let context = self.target.context;
        let output = if context > 0 {
            MAX_OUTPUT.min(context / 4)
        } else {
            MAX_OUTPUT
        };
        let fixed = self.system.len()
            + self
                .tools
                .iter()
                .map(|t| t.to_string().len())
                .sum::<usize>();
        if context > 0 {
            let limit = (context.saturating_sub(output + 256) as f64 / self.density) as usize;
            if !fit(&mut self.messages, fixed, limit) {
                return Err(Fail::TooLong);
            }
        }
        let mut shortened = false;
        loop {
            let mut all = vec![json!({ "role": "system", "content": self.system })];
            all.extend(self.messages.iter().cloned());
            let id = self.id.clone();
            let mut say = |piece: &str| {
                update(
                    &id,
                    json!({
                        "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": piece },
                    }),
                );
            };
            let sent = fixed + self.messages.iter().map(message_bytes).sum::<usize>();
            match chat::send(
                &self.http,
                &self.target,
                &all,
                &self.tools,
                output,
                &mut say,
            )
            .await
            {
                // 서버의 한도가 적어 둔 것보다 짧다: 절반으로 줄여 한 번 더.
                Err(Fail::TooLong) if !shortened => {
                    shortened = true;
                    if !fit(&mut self.messages, fixed, sent / 2) {
                        return Err(Fail::TooLong);
                    }
                }
                Ok(reply) => {
                    if reply.prompt_tokens > 200 {
                        // 어림이 낮으면 넘친다: 넉넉하게 잡는다.
                        self.density =
                            (reply.prompt_tokens as f64 * 1.05 / sent as f64).clamp(0.15, 1.5);
                    }
                    return Ok(reply);
                }
                Err(fail) => return Err(fail),
            }
        }
    }

    async fn ask(&mut self, args: &Value, waiting: &Waiting) -> String {
        let Some(schema) = question_form(args) else {
            return "questions must be a list of {question, options}.".into();
        };
        self.asked += 1;
        let id = self.asked;
        let (reply, answer) = oneshot::channel();
        waiting.borrow_mut().insert(id, reply);
        write(
            json!({ "jsonrpc": "2.0", "id": id, "method": "elicitation/create", "params": {
                "sessionId": self.id, "mode": "form", "message": "", "requestedSchema": schema,
            }}),
        );
        let result = answer.await.unwrap_or_default();
        // 질문 앞뒤의 말이 한 문단으로 붙지 않게 한다.
        update(&self.id, json!({
            "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "\n\n" },
        }));
        if result["action"] != "accept" {
            return "The user did not answer. Use a [[...]] placeholder for the missing fact and go on.".into();
        }
        let lines: Vec<String> = schema["properties"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, field)| {
                let given = result["content"][key].as_str().unwrap_or("(no answer)");
                format!(
                    "{}\n-> {given}",
                    field["title"].as_str().unwrap_or_default()
                )
            })
            .collect();
        lines.join("\n")
    }

    /// 도구 하나를 돌려 (글, 그림들, 됐나)를 낸다.
    async fn act(&mut self, call: &Call, waiting: &Waiting) -> (String, Vec<String>, bool) {
        let args = match &call.args {
            Ok(args) => args.clone(),
            Err(_) => {
                return (
                    "The arguments were not valid JSON. Send the call again with valid JSON."
                        .into(),
                    Vec::new(),
                    false,
                )
            }
        };
        if call.name == ASK {
            return (self.ask(&args, waiting).await, Vec::new(), true);
        }
        if call.name == CALCULATE {
            let lines: Vec<String> = args["expressions"]
                .as_array()
                .into_iter()
                .flatten()
                .take(40)
                .filter_map(|e| e.as_str().map(super::calc::answer))
                .collect();
            return match lines.is_empty() {
                true => ("Give expressions, a list of texts.".into(), Vec::new(), false),
                false => (lines.join("\n"), Vec::new(), true),
            };
        }
        if !self
            .tools
            .iter()
            .any(|t| t["function"]["name"] == call.name.as_str())
        {
            let names: Vec<&str> = self
                .tools
                .iter()
                .filter_map(|t| t["function"]["name"].as_str())
                .collect();
            return (
                format!(
                    "There is no tool {}. Tools: {}.",
                    call.name,
                    names.join(", ")
                ),
                Vec::new(),
                false,
            );
        }
        self.calls += 1;
        let id = format!("t{}", self.calls);
        update(
            &self.id,
            json!({
                "sessionUpdate": "tool_call", "toolCallId": id,
                "name": format!("mcp__doorwest__{}", call.name), "title": call.name, "rawInput": args,
            }),
        );
        let params = json!({ "name": call.name, "arguments": args });
        let (result, ok) = match self.mcp.call("tools/call", params).await {
            Ok(result) => {
                let ok = result["isError"] != true;
                (result, ok)
            }
            Err(text) => (
                json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
                false,
            ),
        };
        update(
            &self.id,
            json!({
                "sessionUpdate": "tool_call_update", "toolCallId": id,
                "status": if ok { "completed" } else { "failed" }, "rawOutput": result,
            }),
        );
        let (text, images) = read_result(&result);
        (text, images, ok)
    }

    async fn turn(&mut self, prompt: &Value, waiting: &Waiting) -> Result<(), Fail> {
        if self.tools.is_empty() {
            let listed = self
                .mcp
                .call("tools/list", json!({}))
                .await
                .map_err(Fail::Other)?;
            let listed = listed["tools"].as_array().cloned().unwrap_or_default();
            self.tools = tools_for(&listed, self.mail, self.target.vision);
        }
        let message = self.user_message(prompt);
        self.messages.push(message);
        let mut last = (String::new(), 0usize);
        for _ in 0..MAX_STEPS {
            let reply = self.think().await?;
            let mut said = json!({ "role": "assistant", "content": reply.text });
            if !reply.thinking.is_empty() {
                said["thinking"] = reply.thinking.clone().into();
            }
            if reply.calls.is_empty() {
                if chat::calls_as_text(&reply.text) {
                    return Err(Fail::NoTools);
                }
                if reply.cut && reply.text.trim().is_empty() {
                    return Err(Fail::TooLong);
                }
                if reply.text.trim().is_empty() {
                    return Err(Fail::Other("the model gave an empty answer".into()));
                }
                self.messages.push(said);
                return Ok(());
            }
            // 호출마다 이 대화에서 하나뿐인 번호를 준다(서버가 되풀이해 쓰기도 한다).
            let base = self.messages.len();
            let ids: Vec<String> = (0..reply.calls.len())
                .map(|n| format!("c{base}_{n}"))
                .collect();
            said["tool_calls"] = reply
                .calls
                .iter()
                .zip(&ids)
                .map(|(c, id)| {
                    let args = c.args.as_ref().map_or_else(|_| "{}".to_string(), Value::to_string);
                    json!({ "id": id, "type": "function", "function": { "name": c.name, "arguments": args } })
                })
                .collect::<Vec<_>>()
                .into();
            self.messages.push(said);
            let mut pictures = Vec::new();
            for (call, id) in reply.calls.iter().zip(&ids) {
                let key = format!("{} {:?}", call.name, call.args);
                last = if last.0 == key {
                    (key, last.1 + 1)
                } else {
                    (key, 1)
                };
                if last.1 >= REPEAT_STOP {
                    return Err(Fail::Other("the model repeated the same step".into()));
                }
                let (mut text, images, _) = self.act(call, waiting).await;
                if last.1 >= REPEAT_HINT {
                    text.push_str("\nYou already made this exact call. Do something else, or answer the user.");
                }
                self.messages.push(json!({
                    "role": "tool", "tool_call_id": id, "name": call.name, "content": text,
                }));
                pictures.extend(images);
            }
            if self.target.vision && !pictures.is_empty() {
                let mut parts = vec![json!({ "type": "text", "text": "The rendered pages:" })];
                parts.extend(
                    pictures
                        .iter()
                        .map(|u| json!({ "type": "image_url", "image_url": { "url": u } })),
                );
                self.messages
                    .push(json!({ "role": "user", "content": parts }));
            }
            self.save();
        }
        Err(Fail::Other("the model did not finish".into()))
    }
}

enum Attached {
    Text(String),
    Image(String),
    Other,
}

fn attached(dir: &Path, name: &str) -> Attached {
    let Ok(bytes) = std::fs::read(dir.join(name)) else {
        return Attached::Other;
    };
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let image = match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        _ => None,
    };
    if let Some(kind) = image {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Attached::Image(format!("data:{kind};base64,{data}"));
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => {
            Attached::Text(text.chars().take(MAX_ATTACHED).collect())
        }
        _ => Attached::Other,
    }
}

const MODES: &str =
    r#"{"currentModeId":"default","availableModes":[{"id":"default","name":"Ask"}]}"#;

fn open(params: &Value, id: String) -> Result<Chat, String> {
    let given = &params["_meta"]["doorwest"];
    let server = &params["mcpServers"][0];
    let target: Target =
        serde_json::from_value(given["target"].clone()).map_err(|e| e.to_string())?;
    let http = super::client(Duration::from_secs(10), super::SILENCE).map_err(|e| e.to_string())?;
    let local = super::client(Duration::from_secs(5), TOOL_WAIT).map_err(|e| e.to_string())?;
    Ok(Chat {
        id,
        dir: params["cwd"].as_str().unwrap_or_default().into(),
        target,
        system: given["system"].as_str().unwrap_or_default().into(),
        mail: given["mail"] == true,
        mcp: Mcp {
            http: local,
            url: server["url"].as_str().unwrap_or_default().into(),
            auth: server["headers"][0]["value"]
                .as_str()
                .unwrap_or_default()
                .into(),
        },
        http,
        tools: Vec::new(),
        messages: Vec::new(),
        density: 0.4,
        asked: 0,
        calls: 0,
    })
}

async fn serve(mut lines: mpsc::UnboundedReceiver<Value>) {
    let waiting: Waiting = Rc::default();
    let mut chat: Option<Chat> = None;
    let ok =
        |id: &Value, result: Value| write(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    let failed = |id: &Value, code: &str, text: &str| {
        write(json!({ "jsonrpc": "2.0", "id": id, "error": {
            "code": -32603, "message": text, "data": { "doorwest": code },
        }}))
    };
    while let Some(message) = lines.recv().await {
        let (id, params) = (&message["id"], &message["params"]);
        let modes: Value = serde_json::from_str(MODES).unwrap_or_default();
        match message["method"].as_str() {
            Some("initialize") => ok(
                id,
                json!({ "protocolVersion": 1, "agentCapabilities": {
                    "loadSession": true, "mcpCapabilities": { "http": true },
                }}),
            ),
            Some("session/new") => {
                let name = format!("local-{}", std::process::id());
                match open(params, name.clone()) {
                    Ok(opened) => {
                        chat = Some(opened);
                        ok(id, json!({ "sessionId": name, "modes": modes }));
                    }
                    Err(e) => failed(id, "failed", &e),
                }
            }
            Some("session/load") => {
                let name = params["sessionId"].as_str().unwrap_or_default().to_string();
                let mut opened = open(params, name).ok();
                if opened.as_mut().is_some_and(Chat::load) {
                    chat = opened;
                    ok(id, json!({ "modes": modes }));
                } else {
                    failed(id, "failed", "no such conversation");
                }
            }
            Some("session/set_mode") => ok(id, json!({})),
            Some("session/prompt") => {
                let Some(chat) = chat.as_mut() else {
                    failed(id, "failed", "no session");
                    continue;
                };
                let mut stopped = false;
                let result = {
                    let turn = chat.turn(&params["prompt"], &waiting);
                    tokio::pin!(turn);
                    loop {
                        tokio::select! {
                            result = &mut turn => break result,
                            line = lines.recv() => match line {
                                // 앱이 끝났다.
                                None => return,
                                Some(m) if m["method"] == "session/cancel" => {
                                    // 미래를 버리면 모델 서버와의 연결도 끊겨 서버가 쓰기를 멈춘다.
                                    stopped = true;
                                    break Ok(());
                                }
                                Some(m) if m["method"].is_null() => {
                                    let reply = m["id"].as_u64().and_then(|n| waiting.borrow_mut().remove(&n));
                                    if let Some(reply) = reply {
                                        let _ = reply.send(m["result"].clone());
                                    }
                                }
                                Some(_) => {}
                            }
                        }
                    }
                };
                waiting.borrow_mut().clear();
                settle(&mut chat.messages);
                chat.save();
                match result {
                    _ if stopped => ok(id, json!({ "stopReason": "cancelled" })),
                    Ok(()) => ok(id, json!({ "stopReason": "end_turn" })),
                    Err(fail) => {
                        let text = match &fail {
                            Fail::Other(text) => text.as_str(),
                            _ => "",
                        };
                        failed(id, fail.code(), text);
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn run() -> i32 {
    let (send, lines) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(value) = serde_json::from_str::<Value>(&line) {
                if send.send(value).is_err() {
                    break;
                }
            }
        }
    });
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return 1;
    };
    runtime.block_on(serve(lines));
    0
}
