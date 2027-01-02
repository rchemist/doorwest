//! The stream-json conversation with Claude Code (also used for the GLM kind) as a state machine.
//!
//! Lines from the CLI go in through [`Protocol::on_line`]; what comes out are [`Effect`]s the
//! session performs in order: events for the webview, lines for the CLI's stdin, a rewrite of the
//! settings file, or ending the process. Nothing here touches files, processes or the clock.

use std::collections::VecDeque;

use serde_json::{json, Value};

use super::launch::TOOLS;
use super::policy::{self, Context, Permits, Verdict, MCP_PREFIX};

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// An `agent-event` for the webview.
    Emit(Value),
    /// One JSON line for the CLI's stdin.
    Write(Value),
    /// Rewrite settings.json with these open document paths before the turn runs.
    Settings(Vec<String>),
    /// End the process; `forget` keeps the conversation from being resumed.
    Kill { forget: bool },
}

#[derive(Debug, Default, Clone)]
pub struct Message {
    pub text: String,
    pub doc_id: Option<String>,
    pub doc_name: Option<String>,
    pub open_paths: Vec<String>,
    pub attachments: Vec<String>,
}

/// A tool call the model announced, kept until its result arrives.
struct ToolUse {
    name: String,
    summary: Value,
    doc_id: Option<String>,
    denied: bool,
}

/// A permission request waiting for the user's card.
struct Pending {
    request_id: String,
    tool: String,
    input: Value,
    tool_use_id: String,
}

pub struct Protocol {
    pub permits: Permits,
    next_message: u64,
    next_interrupt: u64,
    busy: bool,
    interrupted: bool,
    verified: bool,
    session_id: Option<String>,
    queue: VecDeque<(u64, Message)>,
    /// Error code and text of the failed assistant turn, for classifying the result.
    failure: Option<(String, String)>,
    uses: Vec<(String, ToolUse)>,
    pending: Vec<Pending>,
}

impl Protocol {
    pub fn new(context: Context) -> Self {
        Protocol {
            permits: Permits::new(context),
            next_message: 1,
            next_interrupt: 1,
            busy: false,
            interrupted: false,
            verified: false,
            session_id: None,
            queue: VecDeque::new(),
            failure: None,
            uses: Vec::new(),
            pending: Vec::new(),
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    /// True once the CLI's tool and server list passed the start check.
    pub fn verified(&self) -> bool {
        self.verified
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn number_from(&mut self, next: u64) {
        self.next_message = next.max(1);
    }

    pub fn next_message_id(&self) -> u64 {
        self.next_message
    }

    /// (message id, queued behind a running turn, effects)
    pub fn send(&mut self, message: Message) -> (u64, bool, Vec<Effect>) {
        let id = self.next_message;
        self.next_message += 1;
        if self.busy {
            self.queue.push_back((id, message));
            return (id, true, Vec::new());
        }
        (id, false, self.begin(id, &message))
    }

    fn begin(&mut self, id: u64, message: &Message) -> Vec<Effect> {
        self.busy = true;
        self.interrupted = false;
        self.failure = None;
        let context = match &message.doc_id {
            Some(doc) => {
                let name = message
                    .doc_name
                    .as_deref()
                    .map(|n| format!(" name={}", flatten(n)))
                    .unwrap_or_default();
                format!(
                    "<doorwest_context>active document: docId={}{name}</doorwest_context>",
                    flatten(doc)
                )
            }
            None => "<doorwest_context>no document is open</doorwest_context>".to_string(),
        };
        let mut content = vec![
            json!({ "type": "text", "text": context }),
            json!({ "type": "text", "text": message.text }),
        ];
        if !message.attachments.is_empty() {
            let lines: Vec<String> = message
                .attachments
                .iter()
                .map(|name| format!("Attached: {name}"))
                .collect();
            content.push(json!({ "type": "text", "text": lines.join("\n") }));
        }
        vec![
            Effect::Settings(message.open_paths.clone()),
            Effect::Emit(json!({ "type": "turn_start", "messageId": id })),
            status("working"),
            Effect::Write(json!({
                "type": "user",
                "message": { "role": "user", "content": content },
            })),
        ]
    }

    pub fn interrupt(&mut self) -> Vec<Effect> {
        if !self.busy {
            return Vec::new();
        }
        self.interrupted = true;
        let mut out = self.drop_queue();
        let id = format!("interrupt-{}", self.next_interrupt);
        self.next_interrupt += 1;
        out.push(Effect::Write(json!({
            "type": "control_request",
            "request_id": id,
            "request": { "subtype": "interrupt" },
        })));
        out
    }

    fn drop_queue(&mut self) -> Vec<Effect> {
        if self.queue.is_empty() {
            return Vec::new();
        }
        let ids: Vec<u64> = self.queue.drain(..).map(|(id, _)| id).collect();
        vec![Effect::Emit(
            json!({ "type": "dropped", "messageIds": ids }),
        )]
    }

    /// The user's answer to a card. `(false, [])` when the request is unknown or already closed.
    pub fn answer(
        &mut self,
        request_id: &str,
        allow: bool,
        session_scope: bool,
        updated_input: Option<&Value>,
    ) -> (bool, Vec<Effect>) {
        let Some(at) = self.pending.iter().position(|p| p.request_id == request_id) else {
            return (false, Vec::new());
        };
        let ask = self.pending.remove(at);
        let reply = if ask.tool == "AskUserQuestion" {
            match allow.then(|| answered(&ask.input, updated_input)).flatten() {
                Some(input) => allow_reply(request_id, &input),
                None => deny_reply(request_id, "The user did not answer the questions."),
            }
        } else if !allow {
            self.mark_denied(&ask.tool_use_id);
            deny_reply(request_id, "The user declined this action.")
        } else {
            // The situation may have changed while the card was open.
            match self.permits.judge(&ask.tool, &ask.input) {
                Verdict::Deny(reason) => {
                    self.mark_denied(&ask.tool_use_id);
                    deny_reply(request_id, reason)
                }
                _ => {
                    if session_scope {
                        self.permits.remember(&ask.tool, &ask.input);
                    }
                    self.permits.grant(&ask.tool, &ask.input);
                    // Only the CLI's own input is sent back, never the webview's.
                    allow_reply(request_id, &ask.input)
                }
            }
        };
        (true, vec![Effect::Write(reply)])
    }

    fn mark_denied(&mut self, tool_use_id: &str) {
        if let Some((_, tool)) = self.uses.iter_mut().find(|(id, _)| id == tool_use_id) {
            tool.denied = true;
        }
    }

    pub fn on_line(&mut self, line: &str) -> Vec<Effect> {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => self.on_init(&event),
            Some("stream_event") => self.on_stream(&event),
            Some("assistant") => self.on_assistant(&event),
            Some("user") => self.on_user(&event),
            Some("rate_limit_event") => rate_limits(&event["rate_limit_info"])
                .into_iter()
                .map(Effect::Emit)
                .collect(),
            Some("control_request") => self.on_control(&event),
            Some("control_cancel_request") => self.on_cancel(&event),
            Some("result") => self.on_result(&event),
            _ => Vec::new(),
        }
    }

    fn on_init(&mut self, event: &Value) -> Vec<Effect> {
        if let Some(reason) = init_problem(event) {
            return self.unsafe_stop(reason);
        }
        self.verified = true;
        self.session_id = event["session_id"].as_str().map(str::to_string);
        Vec::new()
    }

    /// The CLI offers something other than the fixed tool set: end it and never resume it.
    fn unsafe_stop(&mut self, reason: &str) -> Vec<Effect> {
        self.busy = false;
        self.pending.clear();
        self.uses.clear();
        let mut out = vec![Effect::Emit(
            json!({ "type": "error", "kind": "unsafe-tools", "message": reason }),
        )];
        out.extend(self.drop_queue());
        out.push(Effect::Kill { forget: true });
        out
    }

    fn on_stream(&mut self, event: &Value) -> Vec<Effect> {
        let delta = &event["event"]["delta"];
        match (
            self.verified,
            delta["type"].as_str(),
            delta["text"].as_str(),
        ) {
            (true, Some("text_delta"), Some(text)) if !text.is_empty() => {
                vec![Effect::Emit(json!({ "type": "text_delta", "text": text }))]
            }
            _ => Vec::new(),
        }
    }

    fn on_assistant(&mut self, event: &Value) -> Vec<Effect> {
        if !self.verified {
            return self.unsafe_stop("The CLI produced output before its tools were checked.");
        }
        let blocks = event["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(code) = event["error"].as_str() {
            let text: Vec<&str> = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
            self.failure = Some((code.to_string(), text.join("\n")));
            return Vec::new();
        }
        let mut out = Vec::new();
        for block in &blocks {
            match block["type"].as_str() {
                Some("text") => {
                    if let Some(text) = block["text"].as_str().filter(|t| !t.trim().is_empty()) {
                        out.push(Effect::Emit(json!({ "type": "text", "text": text })));
                    }
                }
                Some("tool_use") => {
                    let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str())
                    else {
                        continue;
                    };
                    let summary = summary(name, &block["input"]);
                    out.push(Effect::Emit(json!({
                        "type": "tool_start", "id": id, "name": short(name), "summary": summary,
                    })));
                    self.uses.push((
                        id.to_string(),
                        ToolUse {
                            name: name.to_string(),
                            summary,
                            doc_id: block["input"]["docId"].as_str().map(str::to_string),
                            denied: false,
                        },
                    ));
                }
                _ => {}
            }
        }
        out
    }

    fn on_user(&mut self, event: &Value) -> Vec<Effect> {
        let blocks: Vec<&Value> = event["message"]["content"]
            .as_array()
            .map(|list| list.iter().filter(|b| b["type"] == "tool_result").collect())
            .unwrap_or_default();
        let single = blocks.len() == 1;
        let mut out = Vec::new();
        for block in blocks {
            let Some(id) = block["tool_use_id"].as_str() else {
                continue;
            };
            let Some(at) = self.uses.iter().position(|(use_id, _)| use_id == id) else {
                continue;
            };
            let (_, tool) = self.uses.remove(at);
            let ok = block["is_error"] != Value::Bool(true);
            let rejected = event["tool_result_meta"].as_array().is_some_and(|list| {
                list.iter().any(|meta| {
                    meta["id"].as_str().is_none_or(|m| m == id)
                        && meta["permission_decision"]["decision"] == "reject"
                })
            });
            let mut end = json!({
                "type": "tool_end", "id": id, "name": short(&tool.name),
                "summary": tool.summary, "ok": ok, "denied": tool.denied || rejected,
            });
            let writes = matches!(
                tool.name.strip_prefix(MCP_PREFIX),
                Some("doc_write" | "doc_edit" | "template_fill" | "doc_command")
            );
            if ok && writes {
                let structured = single.then(|| &event["tool_use_result"]["structuredContent"]);
                if let Some(change) = change_of(structured, block, tool.doc_id.as_deref()) {
                    end["change"] = change;
                }
            }
            out.push(Effect::Emit(end));
        }
        out
    }

    fn on_control(&mut self, event: &Value) -> Vec<Effect> {
        let request_id = event["request_id"].as_str().unwrap_or("");
        let request = &event["request"];
        if request["subtype"] != "can_use_tool" || request_id.is_empty() {
            return vec![Effect::Write(json!({
                "type": "control_response",
                "response": { "subtype": "error", "request_id": request_id, "error": "Unsupported request" },
            }))];
        }
        if !self.verified {
            return self.unsafe_stop("The CLI asked for a tool before its tools were checked.");
        }
        let tool = request["tool_name"].as_str().unwrap_or("").to_string();
        let input = if request["input"].is_null() {
            json!({})
        } else {
            request["input"].clone()
        };
        let tool_use_id = request["tool_use_id"].as_str().unwrap_or("").to_string();
        let ask = Pending {
            request_id: request_id.to_string(),
            tool,
            input,
            tool_use_id,
        };
        match self.permits.judge(&ask.tool, &ask.input) {
            Verdict::Allow => {
                self.permits.grant(&ask.tool, &ask.input);
                vec![Effect::Write(allow_reply(request_id, &ask.input))]
            }
            Verdict::Deny(reason) => {
                self.mark_denied(&ask.tool_use_id);
                vec![Effect::Write(deny_reply(request_id, reason))]
            }
            Verdict::Ask => {
                let card = json!({
                    "type": "permission_request", "requestId": request_id,
                    "tool": short(&ask.tool), "summary": summary(&ask.tool, &ask.input),
                    "sessionScope": policy::can_remember(&ask.tool, &ask.input),
                });
                self.pending.push(ask);
                vec![Effect::Emit(card)]
            }
            Verdict::Question => {
                let questions = &ask.input["questions"];
                let shaped = questions.as_array().is_some_and(|list| {
                    !list.is_empty()
                        && list
                            .iter()
                            .all(|q| q["question"].is_string() && q["options"].is_array())
                });
                if !shaped {
                    return vec![Effect::Write(deny_reply(
                        request_id,
                        "The questions are not in a supported shape.",
                    ))];
                }
                let card =
                    json!({ "type": "question", "requestId": request_id, "questions": questions });
                self.pending.push(ask);
                vec![Effect::Emit(card)]
            }
        }
    }

    fn on_cancel(&mut self, event: &Value) -> Vec<Effect> {
        let id = event["request_id"].as_str().unwrap_or("");
        match self.pending.iter().position(|p| p.request_id == id) {
            Some(at) => {
                self.pending.remove(at);
                vec![closed(id)]
            }
            None => Vec::new(),
        }
    }

    fn on_result(&mut self, event: &Value) -> Vec<Effect> {
        let mut out: Vec<Effect> = self
            .pending
            .drain(..)
            .map(|p| closed(&p.request_id))
            .collect();
        self.uses.clear();
        let ok = event["is_error"] != Value::Bool(true) && event["subtype"] == "success";
        let interrupted = self.interrupted;
        out.push(Effect::Emit(json!({
            "type": "result", "ok": ok, "interrupted": interrupted,
            "usage": event["usage"], "cost": event["total_cost_usd"],
            "durationMs": event["duration_ms"], "sessionId": event["session_id"],
        })));
        if !ok && !interrupted {
            let (code, said) = self.failure.take().unzip();
            let detail = [
                said.unwrap_or_default(),
                event["result"].as_str().unwrap_or("").to_string(),
            ]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
            let kind = classify(code.as_deref(), event["api_error_status"].as_u64(), &detail);
            // The CLI text of a sign-in failure can name the account.
            let message = if kind == "signed-out" {
                String::new()
            } else {
                scrub(&detail)
            };
            out.push(Effect::Emit(
                json!({ "type": "error", "kind": kind, "message": message }),
            ));
            if kind == "signed-out" {
                out.extend(self.drop_queue());
                self.busy = false;
                out.push(Effect::Kill { forget: true });
                return out;
            }
        }
        self.failure = None;
        match self.queue.pop_front() {
            Some((id, message)) => out.extend(self.begin(id, &message)),
            None => {
                self.busy = false;
                out.push(status("idle"));
            }
        }
        out
    }
}

fn status(state: &str) -> Effect {
    Effect::Emit(json!({ "type": "status", "state": state }))
}

fn closed(request_id: &str) -> Effect {
    Effect::Emit(json!({ "type": "request_closed", "requestId": request_id }))
}

fn control_response(request_id: &str, body: Value) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": body },
    })
}

fn allow_reply(request_id: &str, input: &Value) -> Value {
    control_response(
        request_id,
        json!({ "behavior": "allow", "updatedInput": input }),
    )
}

fn deny_reply(request_id: &str, message: &str) -> Value {
    control_response(
        request_id,
        json!({ "behavior": "deny", "message": message }),
    )
}

fn short(tool: &str) -> &str {
    tool.strip_prefix(MCP_PREFIX).unwrap_or(tool)
}

/// One line, no angle brackets (the value sits inside a tag), at most 200 characters.
fn flatten(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '\r' | '\n' | '<' | '>') {
                ' '
            } else {
                c
            }
        })
        .take(200)
        .collect()
}

/// The original input with `answers` limited to the questions that were asked; None when nothing
/// was answered.
fn answered(input: &Value, given: Option<&Value>) -> Option<Value> {
    let given = given?["answers"].as_object()?;
    let mut answers = serde_json::Map::new();
    for question in input["questions"].as_array()? {
        let text = question["question"].as_str()?;
        match given.get(text) {
            Some(Value::String(label)) => {
                answers.insert(text.to_string(), json!(label));
            }
            Some(Value::Array(labels)) => {
                let labels: Vec<&str> = labels.iter().filter_map(Value::as_str).collect();
                if !labels.is_empty() {
                    answers.insert(text.to_string(), json!(labels.join(", ")));
                }
            }
            _ => {}
        }
    }
    if answers.is_empty() {
        return None;
    }
    let mut reply = input.clone();
    reply["answers"] = Value::Object(answers);
    Some(reply)
}

/// `change` of a successful document write, from the structured result or the result's JSON text.
fn change_of(structured: Option<&Value>, block: &Value, doc_id: Option<&str>) -> Option<Value> {
    let read = |data: &Value| {
        Some((
            data["applied"].as_bool()?,
            data["changeSeqBefore"].as_u64()?,
            data["changeSeqAfter"].as_u64()?,
        ))
    };
    let texts: Vec<&str> = match &block["content"] {
        Value::String(text) => vec![text.as_str()],
        Value::Array(list) => list.iter().filter_map(|b| b["text"].as_str()).collect(),
        _ => Vec::new(),
    };
    let found = structured.and_then(read).or_else(|| {
        texts.iter().find_map(|t| {
            serde_json::from_str::<Value>(t)
                .ok()
                .as_ref()
                .and_then(read)
        })
    })?;
    Some(json!({
        "docId": doc_id?, "applied": found.0, "changeSeqBefore": found.1, "changeSeqAfter": found.2,
    }))
}

/// Why the CLI's start report is not the expected one, if it is not: any tool outside the fixed
/// set, any MCP server but ours, or no connected server.
pub fn init_problem(init: &Value) -> Option<&'static str> {
    let Some(tools) = init["tools"].as_array() else {
        return Some("The CLI did not list its tools.");
    };
    let known = |name: &str| TOOLS.contains(&name) || name.starts_with(MCP_PREFIX);
    if !tools.iter().all(|t| t.as_str().is_some_and(known)) {
        return Some("The CLI offers tools that are not allowed.");
    }
    let Some(servers) = init["mcp_servers"].as_array() else {
        return Some("The CLI did not list its MCP servers.");
    };
    if !servers.iter().all(|s| s["name"] == "doorwest") {
        return Some("The CLI loaded an MCP server that is not the app's.");
    }
    if !servers.iter().any(|s| s["status"] == "connected") {
        return Some("The app's MCP server is not connected.");
    }
    None
}

fn has_any(text: &str, needles: &[&str]) -> bool {
    let text = text.to_lowercase();
    needles.iter().any(|n| text.contains(n))
}

const SIGNED_OUT_TEXT: [&str; 4] = [
    "not logged in",
    "please run /login",
    "invalid api key",
    "authentication",
];
const NETWORK_TEXT: [&str; 8] = [
    "econnrefused",
    "econnreset",
    "enotfound",
    "etimedout",
    "fetch failed",
    "connection error",
    "unable to connect",
    "timed out",
];

/// Error kind of a failed turn from the assistant's error code, the API status and the text.
pub fn classify(code: Option<&str>, api_status: Option<u64>, text: &str) -> &'static str {
    if code == Some("authentication_failed") || api_status == Some(401) {
        "signed-out"
    } else if code == Some("rate_limit") || api_status == Some(429) {
        "rate-limit"
    } else if code == Some("overloaded") || matches!(api_status, Some(503 | 529)) {
        "overloaded"
    } else if has_any(text, &NETWORK_TEXT) {
        "network"
    } else if matches!(code, None | Some("unknown")) && has_any(text, &SIGNED_OUT_TEXT) {
        "signed-out"
    } else {
        "crashed"
    }
}

/// Error kind of a process that ended without a result, from what it printed on stderr.
pub fn classify_exit(stderr: &str) -> &'static str {
    if has_any(
        stderr,
        &["unknown option", "unknown argument", "unrecognized option"],
    ) {
        "needs-update"
    } else if has_any(stderr, &SIGNED_OUT_TEXT) {
        "signed-out"
    } else if has_any(stderr, &NETWORK_TEXT) {
        "network"
    } else {
        "crashed"
    }
}

/// CLI text that may be shown: account-like words hidden, the last 600 characters kept.
pub fn scrub(text: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(if word.contains('@') {
            "[account]"
        } else {
            word
        });
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    let trimmed = out.trim();
    let skip = trimmed.chars().count().saturating_sub(600);
    trimmed.chars().skip(skip).collect()
}

/// `rate_limit` events for the five-hour and seven-day windows of a `rate_limit_info` object.
pub fn rate_limits(info: &Value) -> Vec<Value> {
    let window = |name: &str, data: &Value| {
        let used = data["utilization"].as_f64().filter(|u| *u >= 0.0)?;
        let resets = data["resetsAt"].as_f64().filter(|r| *r > 0.0)?;
        Some(json!({
            "type": "rate_limit", "window": name,
            "utilization": used.min(1.0), "resetsAt": (resets * 1000.0).round() as u64,
        }))
    };
    const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];
    if let Some(all) = info["unifiedWindows"].as_object() {
        return WINDOWS
            .iter()
            .filter_map(|name| window(name, all.get(*name)?))
            .collect();
    }
    match info["rateLimitType"].as_str() {
        Some(name) if WINDOWS.contains(&name) => window(name, info).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// One line of at most `max` characters, `…` when cut.
fn cut(text: &str, max: usize) -> String {
    let line: String = text
        .chars()
        .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
        .collect();
    if line.chars().count() <= max {
        return line;
    }
    let mut kept: String = line.chars().take(max).collect();
    kept.push('…');
    kept
}

/// What a card or tool chip shows for a call: where it goes or what it does, never document text.
pub fn summary(tool: &str, input: &Value) -> Value {
    let field = |key: &str| input[key].as_str().unwrap_or("");
    if let Some(action) = policy::guarded(tool, input) {
        let shown = if action == "discard" {
            field("docId")
        } else {
            field("path")
        };
        return json!({ "text": cut(shown, 2000), "action": action });
    }
    if let Some(name) = tool.strip_prefix(MCP_PREFIX) {
        return match name {
            "doc_write" => json!({
                "text": cut(field("position"), 80),
                "blocks": input["blocks"].as_array().map_or(0, Vec::len),
            }),
            "doc_edit" | "doc_command" => {
                let op = ["op", "command", "name"]
                    .iter()
                    .map(|k| field(k))
                    .find(|s| !s.is_empty());
                json!({ "text": cut(op.unwrap_or(""), 80) })
            }
            "open_documents" => {
                let file = field("path").rsplit('/').next().unwrap_or("");
                json!({ "text": cut(format!("{} {file}", field("action")).trim(), 300) })
            }
            "doc_create" => json!({ "text": cut(field("title"), 80) }),
            "doc_find" => json!({ "text": cut(field("query"), 60) }),
            "doc_guide" => json!({ "text": cut(field("topic"), 80) }),
            "doc_read" | "doc_render" | "doc_check" => json!({
                "text": input["page"].as_u64().map(|p| format!("p. {p}")).unwrap_or_default(),
            }),
            _ => json!({ "text": "" }),
        };
    }
    let text = match tool {
        "Read" => cut(
            if field("file_path").is_empty() {
                field("path")
            } else {
                field("file_path")
            },
            300,
        ),
        "Glob" | "Grep" => cut(
            format!("{} {}", field("pattern"), field("path")).trim(),
            300,
        ),
        // Long on purpose: the user should see where data goes.
        "WebFetch" => cut(field("url"), 2000),
        "WebSearch" => cut(field("query"), 500),
        _ => String::new(),
    };
    json!({ "text": text })
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
