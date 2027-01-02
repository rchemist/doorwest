//! JSON-RPC 에이전트(ACP·Codex app-server)의 공통 상태 기계: handshake, 턴 대기열, 권한·질문 카드,
//! 도구 단계. 선로 모양은 acp.rs·codex.rs가 정한다. 프로세스·Tauri를 모른다.
// 출처: stablyai/orca src/main/acp/protocol·requests, src/main/codex/app-server (MIT) — 요청·응답의
// 모양을 보고 Rust로 새로 씀.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde_json::{json, Map, Value};

use super::backend::Backend;
use super::catalog::AgentKind;
use super::launch::Language;
use super::policy::{self, Context, Permits, Verdict, MCP_PREFIX};
use super::protocol::{classify, scrub, summary, Effect, Message};
use super::{acp, codex};

/// Claude용 지침(launch.rs)은 그대로 쓰고, 도구 이름이 다른 점만 덧붙인다.
const ADDENDUM: &str = "
The tool names above are not all available to you. You cannot write files or run commands; the \
`doorwest` MCP tools are your only way to documents. Where the text says AskUserQuestion, use your \
own tool for asking the user if you have one, otherwise ask in plain text and end your turn.
";

pub fn instructions(language: Language) -> String {
    format!("{}{ADDENDUM}", super::launch::system_prompt(language))
}

/// 새 세션에 알려 줄 것. 토큰은 stdin으로만 전한다.
pub struct Setup {
    pub kind: AgentKind,
    pub cwd: String,
    pub url: String,
    pub token: String,
    pub language: Language,
    /// 이어 갈 공급자 세션 id.
    pub resume: Option<String>,
    /// 로컬 LLM의 모델 서버(주소·모델·키). stdin으로만 전한다.
    pub target: Option<Value>,
}

/// 답을 선로에 어떤 모양으로 돌려줄지.
pub enum Reply {
    /// ACP `session/request_permission`: 고를 optionId.
    Permission {
        allow: Option<String>,
        reject: Option<String>,
    },
    /// MCP elicitation 모양의 승인(Codex의 MCP 도구 승인).
    Approval,
    /// elicitation form.
    Form(Vec<Field>),
    /// Codex `item/tool/requestUserInput`: (질문 글, id).
    UserInput(Vec<(String, String)>),
}

pub struct Field {
    pub key: String,
    pub question: String,
    pub kind: String,
    /// (화면 글, 보낼 값)
    pub choices: Vec<(String, Value)>,
    /// 고르는 질문에 딸린 직접 입력 칸(agy의 "Other"). 고를 것에 없는 답은 이 칸으로 보낸다.
    pub other: Option<String>,
}

/// 에이전트가 하려는 일. 선로가 알아낸 것을 공통 정책에 넣는다.
pub struct Ask {
    pub rpc_id: Value,
    pub tool: String,
    pub input: Value,
    pub tool_call: String,
    pub reply: Reply,
}

struct Tool {
    name: String,
    summary: Value,
    doc_id: Option<String>,
    denied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Initialize,
    Session,
    Resume,
    Mode,
    Turn,
    Interrupt,
}

pub struct Rpc {
    pub setup: Setup,
    permits: Permits,
    /// 세션이 만들어졌고 턴을 받을 수 있다.
    ready: bool,
    busy: bool,
    pub interrupted: bool,
    queue: VecDeque<(u64, Message)>,
    next_message: u64,
    next_request: u64,
    sent: HashMap<u64, Sent>,
    cards: BTreeMap<String, Ask>,
    next_card: u64,
    tools: HashMap<String, Tool>,
    pub session_id: Option<String>,
    /// 도는 Codex 턴의 id(중단에 쓴다).
    pub turn_id: Option<String>,
    /// 지금 흘러 들어오는 답 글.
    answer: String,
    /// 첫 턴에 지침을 실어야 하는 에이전트(muse).
    pub preamble: bool,
    pub usage: Value,
    closed: bool,
    /// Codex thread의 기록 파일.
    pub transcript: Option<String>,
    /// ACP `session/load` 중: 다시 흘러오는 지난 대화는 그리지 않는다.
    pub loading: bool,
}

/// 이어 갔는지 화면에 알린다.
pub fn resumed(ok: bool) -> Effect {
    Effect::Emit(json!({ "type": "resume", "ok": ok }))
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

pub fn respond(id: &Value, result: Value) -> Effect {
    Effect::Write(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

pub fn unsupported(id: &Value) -> Effect {
    Effect::Write(json!({
        "jsonrpc": "2.0", "id": id,
        "error": { "code": -32601, "message": "Unsupported request" },
    }))
}

fn status(state: &str) -> Effect {
    Effect::Emit(json!({ "type": "status", "state": state }))
}

/// MCP 쓰기 결과(글이나 객체)에서 변경 기록에 쓸 값.
pub fn change_of(result: &Value, doc_id: Option<&str>) -> Option<Value> {
    // 글 결과는 마지막 줄이 변경 번호다(mcp-bridge.ts).
    let parse = |text: &str| {
        serde_json::from_str::<Value>(text)
            .or_else(|_| {
                serde_json::from_str(text.trim_end().rsplit('\n').next().unwrap_or_default())
            })
            .ok()
    };
    let found = match result {
        Value::String(text) => parse(text)?,
        Value::Array(blocks) => {
            let text: String = blocks
                .iter()
                .filter_map(|b| b["content"]["text"].as_str().or_else(|| b["text"].as_str()))
                .collect();
            parse(&text)?
        }
        Value::Object(_) if result["structuredContent"].is_object() => {
            result["structuredContent"].clone()
        }
        Value::Object(_) if result["content"].is_array() => {
            return change_of(&result["content"], doc_id)
        }
        other => other.clone(),
    };
    Some(json!({
        "docId": doc_id?,
        "applied": found["applied"].as_bool()?,
        "changeSeqBefore": found["changeSeqBefore"].as_i64()?,
        "changeSeqAfter": found["changeSeqAfter"].as_i64()?,
    }))
}

impl Rpc {
    pub fn new(setup: Setup, ctx: Context) -> Self {
        let preamble = setup.kind == AgentKind::Muse && setup.resume.is_none();
        Rpc {
            setup,
            permits: Permits::new(ctx),
            ready: false,
            busy: false,
            interrupted: false,
            queue: VecDeque::new(),
            next_message: 1,
            next_request: 1,
            sent: HashMap::new(),
            cards: BTreeMap::new(),
            next_card: 1,
            tools: HashMap::new(),
            session_id: None,
            turn_id: None,
            answer: String::new(),
            preamble,
            usage: Value::Null,
            closed: false,
            transcript: None,
            loading: false,
        }
    }

    fn is_codex(&self) -> bool {
        self.setup.kind == AgentKind::Codex
    }

    pub fn call(&mut self, what: Sent, method: &str, params: Value) -> Effect {
        let id = self.next_request;
        self.next_request += 1;
        self.sent.insert(id, what);
        Effect::Write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }

    /// 세션이 만들어졌다. 밀려 있던 메시지를 보낸다.
    pub fn session_ready(&mut self, id: &str) -> Vec<Effect> {
        self.session_id = Some(id.to_string());
        self.ready = true;
        match self.queue.pop_front() {
            Some((id, message)) => self.start_turn(id, message),
            None => Vec::new(),
        }
    }

    fn start_turn(&mut self, id: u64, message: Message) -> Vec<Effect> {
        self.busy = true;
        self.interrupted = false;
        self.answer.clear();
        self.usage = Value::Null;
        let mut out = vec![
            Effect::Emit(json!({ "type": "turn_start", "messageId": id })),
            status("working"),
        ];
        let prompt = if self.is_codex() {
            codex::prompt(self, &message)
        } else {
            acp::prompt(self, &message)
        };
        out.push(prompt);
        out
    }

    pub fn text_delta(&mut self, text: &str) -> Vec<Effect> {
        if !self.busy || text.is_empty() {
            return Vec::new();
        }
        self.answer.push_str(text);
        vec![Effect::Emit(json!({ "type": "text_delta", "text": text }))]
    }

    /// 흘러온 글을 하나로 확정한다. `whole`이 있으면 그 글이 정본이다.
    pub fn text_done(&mut self, whole: Option<&str>) -> Vec<Effect> {
        let streamed = std::mem::take(&mut self.answer);
        let text = whole.map(str::to_string).unwrap_or(streamed);
        if text.trim().is_empty() {
            return Vec::new();
        }
        vec![Effect::Emit(json!({ "type": "text", "text": text }))]
    }

    pub fn tool_start(&mut self, id: &str, name: &str, input: &Value) -> Vec<Effect> {
        if self.tools.contains_key(id) {
            return Vec::new();
        }
        let mut out = self.text_done(None);
        let summary = summary(name, input);
        out.push(Effect::Emit(json!({
            "type": "tool_start", "id": id,
            "name": name.strip_prefix(MCP_PREFIX).unwrap_or(name), "summary": summary,
        })));
        self.tools.insert(
            id.to_string(),
            Tool {
                name: name.to_string(),
                summary,
                doc_id: input["docId"].as_str().map(str::to_string),
                denied: false,
            },
        );
        out
    }

    pub fn tool_end(&mut self, id: &str, ok: bool, result: &Value) -> Vec<Effect> {
        let Some(tool) = self.tools.remove(id) else {
            return Vec::new();
        };
        let short = tool.name.strip_prefix(MCP_PREFIX).unwrap_or(&tool.name);
        let mut emit = json!({
            "type": "tool_end", "id": id, "name": short,
            "summary": tool.summary, "ok": ok, "denied": tool.denied,
        });
        let writes = matches!(short, "doc_write" | "doc_edit" | "template_fill" | "doc_command");
        if writes && tool.name.starts_with(MCP_PREFIX) && ok {
            if let Some(change) = change_of(result, tool.doc_id.as_deref()) {
                emit["change"] = change;
            }
        }
        vec![Effect::Emit(emit)]
    }

    /// 거부를 돌려줄 때의 선로 답.
    fn refusal(ask: &Ask) -> Effect {
        match &ask.reply {
            Reply::Permission { reject, .. } => match reject {
                Some(option) => respond(
                    &ask.rpc_id,
                    json!({ "outcome": { "outcome": "selected", "optionId": option } }),
                ),
                None => respond(
                    &ask.rpc_id,
                    json!({ "outcome": { "outcome": "cancelled" } }),
                ),
            },
            Reply::Approval | Reply::Form(_) => {
                respond(&ask.rpc_id, json!({ "action": "decline" }))
            }
            Reply::UserInput(_) => respond(&ask.rpc_id, json!({ "answers": {} })),
        }
    }

    fn approval(ask: &Ask) -> Effect {
        match &ask.reply {
            // `allow_always`는 고르지 않는다. 기억은 앱 정책이 한다.
            Reply::Permission {
                allow: Some(option),
                ..
            } => respond(
                &ask.rpc_id,
                json!({ "outcome": { "outcome": "selected", "optionId": option } }),
            ),
            Reply::Approval => respond(&ask.rpc_id, json!({ "action": "accept", "content": {} })),
            _ => Self::refusal(ask),
        }
    }

    fn mark_denied(&mut self, tool_call: &str) {
        if let Some(tool) = self.tools.get_mut(tool_call) {
            tool.denied = true;
        }
    }

    /// 권한 요청 하나를 앱 정책으로 판정한다.
    pub fn permission(&mut self, ask: Ask) -> Vec<Effect> {
        match self.permits.judge(&ask.tool, &ask.input) {
            Verdict::Allow => {
                self.permits.grant(&ask.tool, &ask.input);
                vec![Self::approval(&ask)]
            }
            Verdict::Deny(_) | Verdict::Question => {
                self.mark_denied(&ask.tool_call);
                vec![Self::refusal(&ask)]
            }
            Verdict::Ask => {
                let card = self.card_id();
                let emit = json!({
                    "type": "permission_request", "requestId": card,
                    "tool": ask.tool.strip_prefix(MCP_PREFIX).unwrap_or(&ask.tool),
                    "summary": summary(&ask.tool, &ask.input),
                    "sessionScope": policy::can_remember(&ask.tool, &ask.input),
                });
                self.cards.insert(card, ask);
                vec![Effect::Emit(emit)]
            }
        }
    }

    fn card_id(&mut self) -> String {
        let id = format!("rpc-{}", self.next_card);
        self.next_card += 1;
        id
    }

    /// 질문 카드.
    pub fn question(&mut self, ask: Ask, questions: Vec<Value>) -> Vec<Effect> {
        if questions.is_empty() {
            return vec![Self::refusal(&ask)];
        }
        let card = self.card_id();
        let emit = json!({ "type": "question", "requestId": card, "questions": questions });
        self.cards.insert(card, ask);
        vec![Effect::Emit(emit)]
    }

    fn answered(ask: &Ask, given: &Map<String, Value>) -> Option<Effect> {
        let text_of = |question: &str| given.get(question).and_then(Value::as_str);
        match &ask.reply {
            Reply::Form(fields) => {
                let content: Map<String, Value> = fields
                    .iter()
                    .filter_map(|f| Some(field_content(f, text_of(&f.question)?)))
                    .flatten()
                    .collect();
                (!content.is_empty()).then(|| {
                    respond(
                        &ask.rpc_id,
                        json!({ "action": "accept", "content": content }),
                    )
                })
            }
            Reply::UserInput(questions) => {
                let answers: Map<String, Value> = questions
                    .iter()
                    .filter_map(|(question, id)| {
                        Some((id.clone(), json!({ "answers": [text_of(question)?] })))
                    })
                    .collect();
                (!answers.is_empty()).then(|| respond(&ask.rpc_id, json!({ "answers": answers })))
            }
            _ => None,
        }
    }

    fn close_cards(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.cards)
            .into_iter()
            .flat_map(|(card, ask)| {
                let cancel = match ask.reply {
                    Reply::Permission { .. } => respond(
                        &ask.rpc_id,
                        json!({ "outcome": { "outcome": "cancelled" } }),
                    ),
                    Reply::Approval | Reply::Form(_) => {
                        respond(&ask.rpc_id, json!({ "action": "cancel" }))
                    }
                    Reply::UserInput(_) => respond(&ask.rpc_id, json!({ "answers": {} })),
                };
                [
                    cancel,
                    Effect::Emit(json!({ "type": "request_closed", "requestId": card })),
                ]
            })
            .collect()
    }

    fn drop_queue(&mut self) -> Vec<Effect> {
        let ids: Vec<u64> = self.queue.drain(..).map(|(id, _)| id).collect();
        if ids.is_empty() {
            Vec::new()
        } else {
            vec![Effect::Emit(
                json!({ "type": "dropped", "messageIds": ids }),
            )]
        }
    }

    /// 턴이 끝났다. `error`: (종류, 글).
    pub fn turn_done(&mut self, error: Option<(&'static str, String)>) -> Vec<Effect> {
        if !self.busy {
            return Vec::new();
        }
        let interrupted = self.interrupted;
        let mut out = self.text_done(None);
        out.extend(self.close_cards());
        self.tools.clear();
        self.turn_id = None;
        out.push(Effect::Emit(json!({
            "type": "result",
            "ok": error.is_none() && !interrupted,
            "interrupted": interrupted,
            "usage": self.usage,
            "sessionId": self.session_id,
        })));
        if let Some((kind, message)) = error.filter(|_| !interrupted) {
            if kind == "signed-out" {
                out.extend(self.fatal(kind, &message));
                return out;
            }
            out.push(Effect::Emit(
                json!({ "type": "error", "kind": kind, "message": scrub(&message) }),
            ));
        }
        match self.queue.pop_front() {
            Some((id, message)) => out.extend(self.start_turn(id, message)),
            None => {
                self.busy = false;
                out.push(status("idle"));
            }
        }
        out
    }

    /// 이 세션은 더 쓸 수 없다. 로그인 안내에는 CLI 글을 싣지 않는다(계정 이름이 들 수 있다).
    pub fn fatal(&mut self, kind: &'static str, message: &str) -> Vec<Effect> {
        let message = if kind == "signed-out" {
            String::new()
        } else {
            scrub(message)
        };
        let mut out = vec![Effect::Emit(
            json!({ "type": "error", "kind": kind, "message": message }),
        )];
        out.extend(self.drop_queue());
        self.busy = false;
        self.closed = true;
        out.push(Effect::Kill { forget: true });
        out
    }
}

/// 질문 카드의 답(글)을 form 값으로. 여러 개 고른 답은 `, `로 이어 온다.
fn field_value(field: &Field, answer: &str) -> Option<Value> {
    let pick = |label: &str| {
        field
            .choices
            .iter()
            .find(|(shown, _)| shown == label)
            .map(|(_, value)| value.clone())
    };
    match field.kind.as_str() {
        "array" => Some(
            answer
                .split(", ")
                .map(|part| pick(part).unwrap_or_else(|| part.into()))
                .collect::<Vec<Value>>()
                .into(),
        ),
        "boolean" => answer.parse::<bool>().ok().map(Value::from),
        "integer" => answer.trim().parse::<i64>().ok().map(Value::from),
        "number" => answer.trim().parse::<f64>().ok().map(Value::from),
        _ => Some(pick(answer).unwrap_or_else(|| answer.into())),
    }
}

/// 답 하나를 form의 칸들로. 고를 것에 없는 글은 딸린 직접 입력 칸에 넣는다.
pub fn field_content(field: &Field, answer: &str) -> Vec<(String, Value)> {
    let value = |answer: &str| field_value(field, answer).map(|v| (field.key.clone(), v));
    let Some(other) = &field.other else {
        return value(answer).into_iter().collect();
    };
    let listed = |text: &str| field.choices.iter().any(|(shown, _)| shown == text);
    if listed(answer) {
        return value(answer).into_iter().collect();
    }
    if field.kind != "array" {
        return vec![(other.clone(), answer.into())];
    }
    let (picked, typed): (Vec<&str>, Vec<&str>) = answer.split(", ").partition(|p| listed(p));
    let mut content = Vec::new();
    if !picked.is_empty() {
        content.extend(value(&picked.join(", ")));
    }
    if !typed.is_empty() {
        content.push((other.clone(), typed.join(", ").into()));
    }
    content
}

/// 앞의 고르는 질문에 딸린 직접 입력 칸인가.
fn is_other(key: &str, prop: &Value, before: Option<&Field>) -> bool {
    let plain = prop["type"].as_str().unwrap_or("string") == "string"
        && ["enum", "oneOf", "anyOf"].iter().all(|k| prop[*k].is_null());
    let Some(before) = before.filter(|f| plain && f.other.is_none() && !f.choices.is_empty()) else {
        return false;
    };
    before.kind != "boolean"
        && (["__other", "_custom", "_other"]
            .iter()
            .any(|tail| key.strip_suffix(tail) == Some(before.key.as_str()))
            || prop["title"].as_str().is_some_and(|t| t.trim() == "Other"))
}

/// elicitation form의 `requestedSchema`를 질문과 답 칸으로.
pub fn form(message: &str, schema: &Value) -> (Vec<Value>, Vec<Field>) {
    let mut questions = Vec::new();
    let mut fields: Vec<Field> = Vec::new();
    let empty = Map::new();
    for (key, prop) in schema["properties"].as_object().unwrap_or(&empty) {
        if is_other(key, prop, fields.last()) {
            if let Some(before) = fields.last_mut() {
                before.other = Some(key.clone());
            }
            continue;
        }
        let kind = prop["type"].as_str().unwrap_or("string").to_string();
        let mut question = ["title", "description"]
            .iter()
            .find_map(|k| prop[*k].as_str().filter(|s| !s.is_empty()))
            .unwrap_or(if message.is_empty() { key } else { message })
            .to_string();
        if fields.iter().any(|f| f.question == question) {
            question = format!("{question} ({key})");
        }
        let items = if kind == "array" {
            &prop["items"]
        } else {
            prop
        };
        let titled = ["oneOf", "anyOf"].iter().find_map(|k| items[*k].as_array());
        let mut choices: Vec<(String, Value)> = match (titled, items["enum"].as_array()) {
            (Some(list), _) => list
                .iter()
                .map(|o| {
                    let value = o["const"].clone();
                    let label = o["title"].as_str().or_else(|| value.as_str());
                    (label.unwrap_or_default().to_string(), value.clone())
                })
                .collect(),
            (None, Some(list)) => list
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let label = prop["enumNames"][i].as_str().or_else(|| v.as_str());
                    let label = label.map(str::to_string).unwrap_or_else(|| v.to_string());
                    (label, v.clone())
                })
                .collect(),
            _ => Vec::new(),
        };
        if kind == "boolean" {
            choices = vec![("true".into(), true.into()), ("false".into(), false.into())];
        }
        let options: Vec<Value> = choices
            .iter()
            .map(|(label, _)| json!({ "label": label }))
            .collect();
        questions.push(json!({
            "question": question,
            "options": options,
            "multiSelect": kind == "array",
            "boolean": kind == "boolean",
        }));
        fields.push(Field {
            key: key.clone(),
            question,
            kind,
            choices,
            other: None,
        });
    }
    (questions, fields)
}

/// JSON-RPC 오류를 화면이 아는 종류로.
const LOCAL_KINDS: [&str; 8] = [
    "local-off",
    "local-no-model",
    "local-too-long",
    "local-no-tools",
    "local-denied",
    "local-lost",
    "overloaded",
    "failed",
];

pub fn error_kind(error: &Value) -> (&'static str, String) {
    let message = error["data"]["error"]["message"]
        .as_str()
        .or_else(|| error["message"].as_str())
        .unwrap_or_default()
        .to_string();
    // 로컬 LLM은 까닭을 스스로 안다(local/chat.rs).
    let own = error["data"]["doorwest"]
        .as_str()
        .and_then(|own| LOCAL_KINDS.into_iter().find(|k| *k == own));
    if let Some(kind) = own {
        return (kind, message);
    }
    // -32000은 ACP의 auth_required.
    let kind = if error["code"] == -32000 {
        "signed-out"
    } else {
        match classify(None, None, &message) {
            "crashed" => "failed",
            kind => kind,
        }
    };
    (kind, message)
}

impl Backend for Rpc {
    fn start(&mut self) -> Vec<Effect> {
        let params = if self.is_codex() {
            codex::initialize()
        } else {
            acp::initialize()
        };
        vec![self.call(Sent::Initialize, "initialize", params)]
    }

    fn send(&mut self, message: Message) -> (u64, bool, Vec<Effect>) {
        let id = self.next_message;
        self.next_message += 1;
        if self.busy {
            self.queue.push_back((id, message));
            return (id, true, Vec::new());
        }
        if !self.ready {
            // handshake가 끝나면 session_ready가 꺼낸다. 그동안도 일하는 중이다.
            self.busy = true;
            self.queue.push_back((id, message));
            return (id, false, vec![status("working")]);
        }
        (id, false, self.start_turn(id, message))
    }

    fn interrupt(&mut self) -> Vec<Effect> {
        if !self.busy {
            return Vec::new();
        }
        self.interrupted = true;
        let mut out = self.drop_queue();
        if !self.ready {
            self.busy = false;
            out.push(status("idle"));
            return out;
        }
        out.extend(self.close_cards());
        let cancel = if self.is_codex() {
            codex::cancel(self)
        } else {
            acp::cancel(self)
        };
        out.extend(cancel);
        out
    }

    fn answer(
        &mut self,
        request_id: &str,
        allow: bool,
        session_scope: bool,
        updated_input: Option<&Value>,
    ) -> (bool, Vec<Effect>) {
        let Some(ask) = self.cards.remove(request_id) else {
            return (false, Vec::new());
        };
        let effect = if matches!(ask.reply, Reply::Form(_) | Reply::UserInput(_)) {
            allow
                .then(|| updated_input.and_then(|v| v["answers"].as_object()))
                .flatten()
                .and_then(|given| Self::answered(&ask, given))
                .unwrap_or_else(|| Self::refusal(&ask))
        } else if !allow {
            self.mark_denied(&ask.tool_call);
            Self::refusal(&ask)
        } else {
            // 카드가 떠 있는 동안 상황이 바뀔 수 있어 한 번 더 판정한다.
            match self.permits.judge(&ask.tool, &ask.input) {
                Verdict::Deny(_) => Self::refusal(&ask),
                _ => {
                    if session_scope {
                        self.permits.remember(&ask.tool, &ask.input);
                    }
                    self.permits.grant(&ask.tool, &ask.input);
                    Self::approval(&ask)
                }
            }
        };
        (true, vec![effect])
    }

    fn on_line(&mut self, line: &str) -> Vec<Effect> {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        if self.closed {
            return Vec::new();
        }
        let params = &message["params"];
        let id = message.get("id").filter(|id| !id.is_null());
        match (message["method"].as_str(), id) {
            (Some(method), Some(id)) if self.is_codex() => {
                codex::on_request(self, id, method, params)
            }
            (Some(method), Some(id)) => acp::on_request(self, id, method, params),
            (Some(method), None) if self.is_codex() => codex::on_notification(self, method, params),
            (Some(method), None) => acp::on_notification(self, method, params),
            (None, Some(id)) => {
                let Some(what) = id.as_u64().and_then(|id| self.sent.remove(&id)) else {
                    return Vec::new();
                };
                let result = match message.get("error") {
                    Some(error) => Err(error),
                    None => Ok(&message["result"]),
                };
                if self.is_codex() {
                    codex::on_response(self, what, result)
                } else {
                    acp::on_response(self, what, result)
                }
            }
            _ => Vec::new(),
        }
    }

    fn permits(&mut self) -> &mut Permits {
        &mut self.permits
    }

    fn busy(&self) -> bool {
        self.busy
    }

    fn verified(&self) -> bool {
        self.ready
    }

    fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    fn transcript(&self) -> Option<&str> {
        self.transcript.as_deref()
    }

    fn number_from(&mut self, next: u64) {
        self.next_message = next;
    }

    fn next_message_id(&self) -> u64 {
        self.next_message
    }
}

/// 문서 이름 같은 사용자 자료가 표시 구조를 깨지 못하게 한 줄로.
pub fn context_line(message: &Message) -> String {
    let clean = |s: &str| {
        s.replace(['\n', '\r', '<', '>'], " ")
            .chars()
            .take(200)
            .collect::<String>()
    };
    match (&message.doc_id, &message.doc_name) {
        (Some(doc), name) => format!(
            "<doorwest_context>active document: docId={} name={}</doorwest_context>",
            clean(doc),
            clean(name.as_deref().unwrap_or_default()),
        ),
        _ => "<doorwest_context>no document is open</doorwest_context>".to_string(),
    }
}
