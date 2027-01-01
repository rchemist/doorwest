//! 모델 서버와의 한 번의 주고받기(스트리밍). 대화는 OpenAI 모양으로 들고, Ollama에는 바꿔서 보낸다.
// 모양의 근거: https://docs.ollama.com/api/chat, ollama api/types.go(ChatRequest.truncate),
// https://lmstudio.ai/docs/developer/openai-compat/tools, llama.cpp tools/server/README.md.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::Kind;

/// 붐빌 때 다시 해 보는 횟수와, 서버가 알려 주지 않을 때의 간격.
const RETRIES: u32 = 2;
const RETRY_AFTER: u64 = 10;
const MAX_RETRY_AFTER: u64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub kind: Kind,
    /// Ollama는 서버 뿌리, 그 밖에는 `/v1`까지.
    pub url: String,
    pub model: String,
    #[serde(default)]
    pub key: Option<String>,
    /// 한 번에 읽는 길이(토큰). 0이면 모른다.
    #[serde(default)]
    pub context: u64,
    #[serde(default)]
    pub vision: bool,
}

/// 화면이 아는 실패 종류.
#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// 서버에 닿지 않는다.
    Off,
    NoModel,
    /// 문맥보다 길다.
    TooLong,
    /// 이 모델(이나 서버 설정)은 도구를 쓰지 못한다.
    NoTools,
    Busy,
    Denied,
    /// 답하는 도중에 끊겼다.
    Lost,
    Other(String),
}

impl Fail {
    pub fn code(&self) -> &'static str {
        match self {
            Fail::Off => "local-off",
            Fail::NoModel => "local-no-model",
            Fail::TooLong => "local-too-long",
            Fail::NoTools => "local-no-tools",
            Fail::Busy => "overloaded",
            Fail::Denied => "local-denied",
            Fail::Lost => "local-lost",
            Fail::Other(_) => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    /// 해석하지 못한 인자는 Err(원문).
    pub args: Result<Value, String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub thinking: String,
    pub calls: Vec<Call>,
    pub prompt_tokens: u64,
    /// 길이 제한에 걸려 잘렸다.
    pub cut: bool,
}

/// 상태와 본문으로 실패 종류를 가른다. 서버마다 글이 달라 낱말로 본다.
pub fn classify(status: u16, body: &str) -> Fail {
    let text = body.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&[
        "does not support tools",
        "enable-auto-tool-choice",
        "tool-call-parser",
        "tools param requires",
        "does not support tool",
    ]) {
        return Fail::NoTools;
    }
    if has(&[
        "exceed_context",
        "context length",
        "context size",
        "context window",
        "maximum context",
        "context_length_exceeded",
        "longer than the model",
        "prompt is too long",
        "input length",
    ]) {
        return Fail::TooLong;
    }
    match status {
        401 | 403 => Fail::Denied,
        404 => Fail::NoModel,
        429 | 502 | 503 | 504 => Fail::Busy,
        _ if has(&["model not found", "model_not_found", "no models loaded"]) => Fail::NoModel,
        _ => Fail::Other(format!(
            "{status} {}",
            body.chars().take(300).collect::<String>()
        )),
    }
}

/// 생각을 답 글에 섞어 보내는 서버를 위해 맨 앞의 `<think>…</think>`를 걷어 낸다.
#[derive(Default)]
pub struct Visible {
    held: String,
    state: State,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Start,
    Thinking,
    Answer,
}

impl Visible {
    const OPEN: &'static str = "<think>";
    const CLOSE: &'static str = "</think>";

    /// 지금 보여도 되는 글.
    pub fn push(&mut self, piece: &str) -> String {
        if self.state == State::Answer {
            return piece.to_string();
        }
        self.held.push_str(piece);
        if self.state == State::Start {
            let start = self.held.trim_start();
            if start.is_empty() || (start.len() < Self::OPEN.len() && Self::OPEN.starts_with(start))
            {
                return String::new();
            }
            if !start.starts_with(Self::OPEN) {
                self.state = State::Answer;
                return std::mem::take(&mut self.held);
            }
            self.state = State::Thinking;
        }
        let Some(at) = self.held.find(Self::CLOSE) else {
            return String::new();
        };
        self.state = State::Answer;
        let rest = self.held[at + Self::CLOSE.len()..].trim_start().to_string();
        self.held.clear();
        rest
    }

    /// 글이 끝났다: 아직 들고 있는 것 가운데 생각이 아닌 것.
    pub fn end(&mut self) -> String {
        match self.state {
            State::Start => std::mem::take(&mut self.held),
            _ => String::new(),
        }
    }
}

#[derive(Default)]
struct Partial {
    id: String,
    name: String,
    args: String,
}

/// 흘러오는 조각을 모은다.
#[derive(Default)]
pub struct Gather {
    reply: Reply,
    calls: Vec<(u64, Partial)>,
    visible: Visible,
}

impl Gather {
    fn text(&mut self, piece: &str, on_text: &mut dyn FnMut(&str)) {
        let shown = self.visible.push(piece);
        if !shown.is_empty() {
            self.reply.text.push_str(&shown);
            on_text(&shown);
        }
    }

    /// OpenAI `chat.completion.chunk` 하나.
    pub fn openai(&mut self, chunk: &Value, on_text: &mut dyn FnMut(&str)) {
        if let Some(n) = chunk["usage"]["prompt_tokens"].as_u64() {
            self.reply.prompt_tokens = n;
        }
        let choice = &chunk["choices"][0];
        let delta = &choice["delta"];
        for key in ["reasoning_content", "reasoning"] {
            if let Some(t) = delta[key].as_str() {
                self.reply.thinking.push_str(t);
                break;
            }
        }
        if let Some(t) = delta["content"].as_str() {
            self.text(t, on_text);
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            // 번호가 없는 서버는 조각마다 온전한 호출 하나다.
            let index = call["index"].as_u64().unwrap_or(self.calls.len() as u64);
            let slot = match self.calls.iter().position(|(i, _)| *i == index) {
                Some(at) => at,
                None => {
                    self.calls.push((index, Partial::default()));
                    self.calls.len() - 1
                }
            };
            let part = &mut self.calls[slot].1;
            if let Some(id) = call["id"].as_str().filter(|id| !id.is_empty()) {
                part.id = id.into();
            }
            if let Some(name) = call["function"]["name"].as_str() {
                if part.name.is_empty() {
                    part.name = name.into();
                }
            }
            match &call["function"]["arguments"] {
                Value::String(s) => part.args.push_str(s),
                Value::Object(o) => part.args = Value::Object(o.clone()).to_string(),
                _ => {}
            }
        }
        if choice["finish_reason"] == "length" {
            self.reply.cut = true;
        }
    }

    /// Ollama `/api/chat`의 한 줄.
    pub fn ollama(&mut self, line: &Value, on_text: &mut dyn FnMut(&str)) {
        let message = &line["message"];
        if let Some(t) = message["thinking"].as_str() {
            self.reply.thinking.push_str(t);
        }
        if let Some(t) = message["content"].as_str() {
            self.text(t, on_text);
        }
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            let args = &call["function"]["arguments"];
            self.calls.push((
                self.calls.len() as u64,
                Partial {
                    id: call["id"].as_str().unwrap_or_default().into(),
                    name: call["function"]["name"].as_str().unwrap_or_default().into(),
                    args: args
                        .as_str()
                        .map_or_else(|| args.to_string(), str::to_string),
                },
            ));
        }
        if let Some(n) = line["prompt_eval_count"].as_u64() {
            self.reply.prompt_tokens = n;
        }
        if line["done_reason"] == "length" {
            self.reply.cut = true;
        }
    }

    pub fn finish(mut self, on_text: &mut dyn FnMut(&str)) -> Reply {
        let rest = self.visible.end();
        if !rest.is_empty() {
            self.reply.text.push_str(&rest);
            on_text(&rest);
        }
        self.reply.calls = self
            .calls
            .into_iter()
            .filter(|(_, p)| !p.name.is_empty())
            .enumerate()
            .map(|(n, (_, p))| Call {
                id: if p.id.is_empty() {
                    format!("call_{n}")
                } else {
                    p.id
                },
                name: p.name,
                args: match p.args.trim() {
                    "" | "null" => Ok(json!({})),
                    text => match serde_json::from_str::<Value>(text) {
                        Ok(v) if v.is_object() => Ok(v),
                        _ => Err(text.to_string()),
                    },
                },
            })
            .collect();
        self.reply
    }
}

/// 도구 호출을 글로 적어 보냈다: 서버가 그 모델의 호출 모양을 모른다.
pub fn calls_as_text(text: &str) -> bool {
    let t = text.trim_start();
    ["<tool_call>", "<|tool_call", "[TOOL_CALLS]", "<function="]
        .iter()
        .any(|mark| t.contains(mark))
        || (t.starts_with("{\"name\"") && t.contains("\"arguments\""))
}

/// OpenAI 모양의 대화를 Ollama 모양으로.
pub fn to_ollama(messages: &[Value]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| {
            let mut out = Map::new();
            out.insert("role".into(), m["role"].clone());
            let mut text = String::new();
            let mut images = Vec::new();
            match &m["content"] {
                Value::String(s) => text.push_str(s),
                Value::Array(parts) => {
                    for part in parts {
                        if let Some(t) = part["text"].as_str() {
                            text.push_str(t);
                        }
                        if let Some((_, data)) =
                            part["image_url"]["url"].as_str().and_then(|u| u.split_once(";base64,"))
                        {
                            images.push(Value::from(data));
                        }
                    }
                }
                _ => {}
            }
            out.insert("content".into(), text.into());
            if !images.is_empty() {
                out.insert("images".into(), images.into());
            }
            if let Some(t) = m["thinking"].as_str() {
                out.insert("thinking".into(), t.into());
            }
            if let Some(calls) = m["tool_calls"].as_array() {
                let calls: Vec<Value> = calls
                    .iter()
                    .map(|c| {
                        let raw = c["function"]["arguments"].as_str().unwrap_or("{}");
                        json!({ "id": c["id"], "function": {
                            "name": c["function"]["name"],
                            "arguments": serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!({})),
                        }})
                    })
                    .collect();
                out.insert("tool_calls".into(), calls.into());
            }
            if m["role"] == "tool" {
                out.insert("tool_name".into(), m["name"].clone());
                out.insert("tool_call_id".into(), m["tool_call_id"].clone());
            }
            Value::Object(out)
        })
        .collect()
}

/// 앱 안에서만 쓰는 칸(`thinking`, 도구 이름)을 뺀다.
fn to_openai(messages: &[Value]) -> Vec<Value> {
    messages
        .iter()
        .cloned()
        .map(|mut m| {
            if let Some(o) = m.as_object_mut() {
                o.shift_remove("thinking");
                o.shift_remove("name");
            }
            m
        })
        .collect()
}

pub fn body(target: &Target, messages: &[Value], tools: &[Value], max_tokens: u64) -> Value {
    match target.kind {
        Kind::Ollama => {
            let mut options = json!({ "num_predict": max_tokens });
            if target.context > 0 {
                options["num_ctx"] = target.context.into();
            }
            json!({
                "model": target.model,
                "messages": to_ollama(messages),
                "tools": tools,
                "stream": true,
                "keep_alive": "15m",
                // 넘치면 앞을 말없이 버리지 말고 알린다.
                "truncate": false,
                "shift": false,
                "options": options,
            })
        }
        Kind::Openai => json!({
            "model": target.model,
            "messages": to_openai(messages),
            "tools": tools,
            "stream": true,
            "stream_options": { "include_usage": true },
            "max_tokens": max_tokens,
        }),
    }
}

pub async fn send(
    client: &reqwest::Client,
    target: &Target,
    messages: &[Value],
    tools: &[Value],
    max_tokens: u64,
    on_text: &mut dyn FnMut(&str),
) -> Result<Reply, Fail> {
    let path = match target.kind {
        Kind::Ollama => "/api/chat",
        Kind::Openai => "/chat/completions",
    };
    let url = format!("{}{path}", target.url.trim_end_matches('/'));
    let body = body(target, messages, tools, max_tokens).to_string();
    let mut tries = 0;
    let mut response = loop {
        let mut request = client
            .post(&url)
            .header("content-type", "application/json")
            .body(body.clone());
        if let Some(key) = target.key.as_deref().filter(|k| !k.is_empty()) {
            request = request.header("authorization", format!("Bearer {key}"));
        }
        let response = request.send().await.map_err(|e| {
            if e.is_connect() {
                Fail::Off
            } else if e.is_timeout() {
                Fail::Busy
            } else {
                Fail::Lost
            }
        })?;
        let status = response.status().as_u16();
        if status == 200 {
            break response;
        }
        let wait = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
            .unwrap_or(RETRY_AFTER)
            .min(MAX_RETRY_AFTER);
        let text = response.text().await.unwrap_or_default();
        let fail = classify(status, &text);
        if fail != Fail::Busy || tries >= RETRIES {
            return Err(fail);
        }
        tries += 1;
        tokio::time::sleep(Duration::from_secs(wait)).await;
    };

    let mut gather = Gather::default();
    let mut pending: Vec<u8> = Vec::new();
    let mut seen = false;
    let mut ended = false;
    'read: while let Some(bytes) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            Fail::Busy
        } else {
            Fail::Lost
        }
    })? {
        pending.extend_from_slice(&bytes);
        while let Some(at) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=at).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            let data = match target.kind {
                Kind::Ollama => line,
                Kind::Openai => match line.strip_prefix("data:") {
                    Some(data) => data.trim(),
                    None => continue,
                },
            };
            if data == "[DONE]" {
                ended = true;
                break 'read;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if !chunk["error"].is_null() {
                let text = chunk["error"].to_string();
                let code = chunk["error"]["code"].as_u64().unwrap_or(500) as u16;
                return Err(classify(code, &text));
            }
            seen = true;
            match target.kind {
                Kind::Ollama => {
                    gather.ollama(&chunk, on_text);
                    ended |= chunk["done"] == true;
                }
                Kind::Openai => {
                    gather.openai(&chunk, on_text);
                    ended |= !chunk["choices"][0]["finish_reason"].is_null();
                }
            }
        }
    }
    if !seen {
        return Err(Fail::Other("the server sent an empty answer".into()));
    }
    if !ended {
        return Err(Fail::Lost);
    }
    Ok(gather.finish(on_text))
}
