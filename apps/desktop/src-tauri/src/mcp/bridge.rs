//! 웹뷰 다리: 도구 호출을 `mcp-call` 이벤트로 보내고 `mcp_reply` 명령으로 답을 받는다.
//! 같은 문서의 호출을 줄 세우는 일은 웹뷰(TS)가 한다.
//!
//! 시간을 넘긴 문서 변경 호출은 웹뷰가 계속 돌린다. 같은 줄(부른 쪽, docId)의 다음 호출은 그
//! 뒤에 서므로, 뒤늦은 답을 적어 두었다가 그 호출에 알려 준다 — 모델이 같은 변경을 다시 보내
//! 두 번 적는 일을 막는다. 이미 적힌 변경 번호를 `expectedChangeSeq`에 넘겨 웹뷰의 STALE로 거른다.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::{oneshot, watch, Notify};

use super::protocol::{subject, tool_error, Bridge, BridgeError, BridgeFuture, Kind};
use crate::log_dw;

const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// 문서를 바꾸는 호출. 큰 문서·느린 기기에서 오래 걸릴 수 있고, 시간 초과 뒤에도 적용된다.
const WRITE_TIMEOUT: Duration = Duration::from_secs(300);
/// 앱이 뜨는 중에 온 요청이 웹뷰의 도구 등록을 기다리는 시간.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// 시간을 넘긴 문서 변경 호출의 뒤늦은 답을 기다리는 시간.
const LATE_WAIT: Duration = Duration::from_secs(20);
/// 다음 호출의 답을 돌려주기 직전에 다시 기다리는 짧은 시간(줄의 앞 호출이 막 끝난 경우).
const LATE_GRACE: Duration = Duration::from_secs(2);
/// 시간을 넘긴 호출을 기억하는 수와 시간.
const LATE_KEEP: usize = 128;
const LATE_TTL: Duration = Duration::from_secs(60 * 30);

/// 시간을 넘긴 호출을 다시 보내지 않도록 거를 때 쓰는 글.
const NOT_SENT: &str = "Not sent: an earlier call from you on this document timed out and the app has not finished it yet. This change is not sent, so it cannot be applied twice. Call doc_read on the document first. It is answered after that call has ended and its note tells you whether the change was applied. If it is still unknown, send the change with expectedChangeSeq set to that read's changeSeqAfter.";

/// 시간을 넘긴 문서 변경 호출 하나와, 웹뷰가 나중에 준 답.
#[derive(Clone)]
struct Late {
    /// 시간을 넘긴 호출의 번호.
    id: u64,
    /// 부른 쪽(모르면 빈 문자열)과 docId.
    line: (String, String),
    name: String,
    at: Instant,
    outcome: Option<Outcome>,
}

/// 뒤늦은 답에서 적어 두는 것(문서 글은 적지 않는다).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome {
    /// changeSeq 앞·뒤.
    Applied(u64, u64),
    /// 오류 이름(`isError` 결과의 code가 STALE일 때만, 아니면 "error").
    NotApplied(Option<&'static str>),
}

impl Outcome {
    fn of(result: &Value) -> Option<Self> {
        let failed = result["isError"].as_bool().unwrap_or(false);
        let data = &result["structuredContent"];
        // 오류 글은 문서 글을 품을 수 있어 넣지 않는다. code는 도구가 정한 짧은 이름이다.
        let code = (data["code"] == "STALE").then_some("STALE");
        if failed {
            return Some(Outcome::NotApplied(code.or(Some("error"))));
        }
        match (
            data["applied"].as_bool(),
            data["changeSeqBefore"].as_u64(),
            data["changeSeqAfter"].as_u64(),
        ) {
            (Some(true), Some(before), Some(after)) => Some(Outcome::Applied(before, after)),
            _ => Some(Outcome::NotApplied(code)),
        }
    }

    fn note(&self, name: &str) -> String {
        match self {
            Outcome::Applied(before, after) => format!(
                "Note: your earlier {name} call on this document timed out, but the app finished it and the change was applied (changeSeq {before} to {after}). Do not send that change again. Read the document again before the next change."
            ),
            Outcome::NotApplied(code) => format!(
                "Note: your earlier {name} call on this document timed out, and the app has now finished it without applying it ({}). The change is not in the document.",
                code.unwrap_or("not applied")
            ),
        }
    }
}

/// 도구별 제한 시간. 사람의 답을 기다리는 도구(ask_user)는 여기서 늘린다.
fn timeout_for(tool: &str) -> Duration {
    match tool {
        "doc_write" | "doc_edit" | "template_fill" | "doc_command" | "doc_create" | "open_documents" => WRITE_TIMEOUT,
        _ => CALL_TIMEOUT,
    }
}

/// 웹뷰로 호출을 내보내는 길(시험에서는 가짜).
pub type Emit = Box<dyn Fn(Value) -> bool + Send + Sync>;

/// 답을 기다리는 호출 하나.
struct Waiting {
    tx: oneshot::Sender<Value>,
    /// JSON-RPC 요청 id(취소 알림이 이 번호로 온다).
    request: String,
    /// 클라이언트가 그만 기다린다고 알렸다.
    abandoned: bool,
}

pub struct WebviewBridge {
    emit: Emit,
    tools: watch::Sender<Option<Vec<Value>>>,
    pending: Mutex<HashMap<u64, Waiting>>,
    next_id: AtomicU64,
    timeout: fn(&str) -> Duration,
    ready_timeout: Duration,
    late_wait: Duration,
    late_grace: Duration,
    /// 시간을 넘긴 호출(부른 번호로 찾는다).
    late: Mutex<HashMap<u64, Late>>,
    /// 그 호출에 답이 왔다.
    settled: Notify,
}

impl WebviewBridge {
    pub fn new(emit: Emit) -> Self {
        Self::with_timeouts(emit, timeout_for, READY_TIMEOUT)
    }

    fn with_timeouts(emit: Emit, timeout: fn(&str) -> Duration, ready_timeout: Duration) -> Self {
        WebviewBridge {
            emit,
            tools: watch::channel(None).0,
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            timeout,
            ready_timeout,
            late_wait: LATE_WAIT,
            late_grace: LATE_GRACE,
            late: Mutex::new(HashMap::new()),
            settled: Notify::new(),
        }
    }

    /// `line`(부른 쪽, docId)에 적어 둔 호출. 오래된 것은 여기서 지운다.
    fn earlier(&self, line: &(String, String)) -> Option<Late> {
        let mut late = self.late.lock().unwrap();
        late.retain(|_, l| l.at + LATE_TTL > Instant::now());
        late.values().find(|l| &l.line == line).cloned()
    }

    /// `line`의 시간을 넘긴 호출. 답이 이미 왔거나 `wait`가 지나면 그때의 것을 준다.
    async fn settle(&self, line: &(String, String), wait: Duration) -> Option<Late> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            // 알림을 먼저 받아 둔 뒤 확인한다(사이에 답이 와도 놓치지 않게).
            let woken = self.settled.notified();
            match self.earlier(line) {
                Some(found) if found.outcome.is_some() => return Some(found),
                None => return None,
                _ => {}
            }
            if tokio::time::Instant::now() >= deadline
                || tokio::time::timeout_at(deadline, woken).await.is_err()
            {
                return self.earlier(line);
            }
        }
    }

    /// 시간을 넘긴 문서 변경 호출을 적어 둔다. 같은 줄의 더 오래된 것은 가장 최근 것으로 대신한다.
    fn expect(&self, call_id: u64, line: (String, String), name: &str) {
        let mut late = self.late.lock().unwrap();
        late.retain(|_, l| l.line != line);
        late.insert(
            call_id,
            Late {
                id: call_id,
                line,
                name: name.to_owned(),
                at: Instant::now(),
                outcome: None,
            },
        );
        while late.len() > LATE_KEEP {
            let oldest = late.iter().min_by_key(|(_, l)| l.at).map(|(id, _)| *id);
            match oldest {
                Some(id) => {
                    late.remove(&id);
                }
                None => break,
            }
        }
    }

    /// 시간을 넘긴 호출 `call_id`의 뒤늦은 답을 적는다.
    fn record(&self, call_id: u64, result: &Value) {
        let outcome = Outcome::of(result);
        let mut late = self.late.lock().unwrap();
        let Some(found) = late.get_mut(&call_id) else {
            return;
        };
        found.outcome = outcome;
        log_dw(&format!(
            "mcp_late call={call_id} tool={} outcome={:?}",
            found.name, outcome
        ));
        drop(late);
        self.settled.notify_waiters();
    }

    /// 모델에게 알려 준 것은 지운다.
    fn forget(&self, call_id: u64) {
        self.late.lock().unwrap().remove(&call_id);
    }

    /// 앞 호출의 답을 짧게 기다려 이 호출에 붙일 말을 정한다.
    async fn catch_up(&self, line: &(String, String)) -> Option<String> {
        let late = self.settle(line, self.late_grace).await?;
        match late.outcome {
            Some(outcome) => {
                let note = outcome.note(&late.name);
                self.forget(late.id);
                Some(note)
            }
            None => Some(format!(
                "Note: your earlier {} call on this document timed out and the app has not finished it yet, so it is still unknown whether it changed anything.",
                late.name
            )),
        }
    }

    /// 웹뷰가 듣기를 시작하며 도구 정의를 알린다(새로 읽으면 다시 온다). 새로 읽은 웹뷰는 예전
    /// 호출을 모르므로, 답을 아직 못 받은 기록은 영영 답이 오지 않는 것으로 지운다.
    pub fn ready(&self, tools: Vec<Value>) {
        self.tools.send_replace(Some(tools));
        self.late
            .lock()
            .unwrap()
            .retain(|_, late| late.outcome.is_some());
        self.settled.notify_waiters();
    }

    /// 웹뷰의 답. 기다리는 쪽이 없으면(시간 초과·요청 끊김) 버리고 false.
    /// 시간을 넘긴 문서 변경 호출의 답이면 결과를 적어 둔다(웹뷰에는 여전히 false).
    pub fn reply(&self, call_id: u64, result: Value) -> bool {
        let waiting = self.pending.lock().unwrap().remove(&call_id);
        let Some(waiting) = waiting else {
            self.record(call_id, &result);
            return false;
        };
        waiting.tx.send(result).is_ok() && !waiting.abandoned
    }

    /// `notifications/cancelled`: 그 요청의 답은 전해지지 않는 것으로 친다. 호출은 멈추지 않는다 —
    /// 번호는 클라이언트마다 따로 매겨 겹칠 수 있으므로, 하나로 가려질 때만 표시한다.
    fn abandon(&self, request: &str) {
        let mut pending = self.pending.lock().unwrap();
        let mut matching = pending.values_mut().filter(|w| w.request == request);
        if let (Some(waiting), None) = (matching.next(), matching.next()) {
            waiting.abandoned = true;
        }
    }

    async fn ready_tools(&self) -> Result<Vec<Value>, BridgeError> {
        let mut rx = self.tools.subscribe();
        let tools = tokio::time::timeout(self.ready_timeout, rx.wait_for(Option::is_some))
            .await
            .map_err(|_| BridgeError::Timeout)?
            .map_err(|_| BridgeError::Unavailable)?;
        Ok(tools.clone().unwrap_or_default())
    }

    async fn dispatch(
        &self,
        client: Option<&str>,
        name: &str,
        mut args: Value,
        request: String,
    ) -> Result<Value, BridgeError> {
        let asked = subject(name, &args);
        let kind = asked.as_ref().map(|(kind, _)| *kind);
        let line = asked.map(|(_, doc)| (client.unwrap_or("").to_owned(), doc));
        // 이 줄에 시간을 넘긴 문서 변경이 있으면 그 답을 기다렸다가 이 호출에 알려 준다.
        let earlier = match &line {
            Some(line) => self.settle(line, self.late_wait).await,
            None => None,
        };
        let mut note = None;
        // 답이 아직 오지 않은 앞 호출: 이 호출의 답을 돌려주기 직전에 한 번 더 본다.
        let mut follows = false;
        if let Some(late) = earlier {
            match late.outcome {
                Some(outcome) => {
                    note = Some(outcome.note(&late.name));
                    // 앞 호출이 이미 글을 바꿨다면, 부른 쪽이 변경 번호를 주지 않았을 때 그 번호를
                    // 넘겨 웹뷰가 STALE로 거르게 한다.
                    if let (Some(Kind::Change), Outcome::Applied(before, _)) = (kind, outcome) {
                        if args.get("expectedChangeSeq").is_none() {
                            args["expectedChangeSeq"] = before.into();
                        }
                    }
                    self.forget(late.id);
                }
                // 아직 모른다: 같은 변경을 또 보내면 두 번 적을 수 있다. 보내지 않고 먼저 읽게 한다.
                // 부른 쪽이 읽은 뒤의 변경 번호를 직접 주면 웹뷰가 STALE로 거르므로 보낸다
                // (답이 영영 오지 않을 때 그 줄이 30분 막히지 않게).
                None if kind == Some(Kind::Change) && args.get("expectedChangeSeq").is_none() => {
                    return Ok(tool_error(NOT_SENT));
                }
                None => follows = true,
            }
        }
        let call_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let waiting = Waiting { tx, request, abandoned: false };
        self.pending.lock().unwrap().insert(call_id, waiting);
        let outcome = if (self.emit)(json!({ "callId": call_id, "name": name, "args": args })) {
            match tokio::time::timeout((self.timeout)(name), rx).await {
                Ok(Ok(mut result)) => {
                    if follows {
                        note = self
                            .catch_up(line.as_ref().expect("a line to follow"))
                            .await;
                    }
                    if let Some(text) = note {
                        super::annotate(&mut result, &text);
                    }
                    Ok(result)
                }
                Ok(Err(_)) => Err(BridgeError::Unavailable),
                Err(_) => {
                    // 웹뷰는 이 호출을 계속 돌린다: 문서를 바꾸는 호출이면 뒤늦은 답을 적어 둔다.
                    // 기다리는 표에서 빼기 전에 적어 두어, 사이에 온 답을 놓치지 않는다.
                    if let (Some(Kind::Change), Some(line)) = (kind, line) {
                        self.expect(call_id, line, name);
                    }
                    Err(BridgeError::Timeout)
                }
            }
        } else {
            Err(BridgeError::Unavailable)
        };
        self.pending.lock().unwrap().remove(&call_id);
        outcome
    }
}

impl Bridge for WebviewBridge {
    fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
        Box::pin(self.ready_tools())
    }

    fn call<'a>(
        &'a self,
        client: Option<&'a str>,
        name: &'a str,
        args: Value,
        request: String,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(self.dispatch(client, name, args, request))
    }

    fn cancel(&self, request: &str) {
        self.abandon(request);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, OnceLock};

    use super::*;
    use crate::mcp::protocol::{handle, Reply};

    fn short(_: &str) -> Duration {
        Duration::from_millis(20)
    }

    fn tool() -> Vec<Value> {
        vec![json!({ "name": "echo", "inputSchema": { "type": "object" } })]
    }

    #[tokio::test]
    async fn silent_webview_times_out_as_tool_error() {
        let bridge = WebviewBridge::with_timeouts(Box::new(|_| true), short, short(""));
        bridge.ready(tool());
        let body = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo"}}"#;
        let Reply::Json(v) = handle(body, &bridge).await else {
            panic!("json reply")
        };
        assert_eq!(v["result"]["isError"], true);
        assert_eq!(
            v["result"]["content"][0]["text"],
            "The app did not answer in time. This call changes nothing: you can try again."
        );
        assert!(bridge.pending.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn reply_reaches_the_waiting_call() {
        let slot: Arc<OnceLock<Arc<WebviewBridge>>> = Arc::new(OnceLock::new());
        let inner = slot.clone();
        let bridge = Arc::new(WebviewBridge::new(Box::new(move |payload| {
            let id = payload["callId"].as_u64().unwrap();
            inner
                .get()
                .unwrap()
                .reply(id, json!({ "content": [], "echo": payload["args"] }));
            true
        })));
        let _ = slot.set(bridge.clone());
        let result = bridge
            .call(None, "echo", json!({ "a": 1 }), "1".into())
            .await
            .unwrap();
        assert_eq!(result["echo"]["a"], 1);
    }

    #[tokio::test]
    async fn a_reply_after_the_call_ended_is_reported_undelivered() {
        let bridge = WebviewBridge::with_timeouts(Box::new(|_| true), short, short(""));
        assert_eq!(
            bridge.call(None, "echo", json!({}), "1".into()).await,
            Err(BridgeError::Timeout)
        );
        assert!(!bridge.reply(1, json!({})));
        // 기다리던 쪽이 중간에 사라진(요청 끊김) 경우.
        let bridge = WebviewBridge::new(Box::new(|_| true));
        let gone = tokio::time::timeout(
            short(""),
            bridge.call(None, "doc_write", json!({}), "1".into()),
        )
        .await;
        assert!(gone.is_err());
        assert!(!bridge.reply(1, json!({})));
    }

    #[tokio::test]
    async fn a_cancelled_call_reports_its_reply_as_undelivered() {
        let slot: Arc<OnceLock<Arc<WebviewBridge>>> = Arc::new(OnceLock::new());
        let inner = slot.clone();
        let delivered = Arc::new(Mutex::new(None));
        let seen = delivered.clone();
        let bridge = Arc::new(WebviewBridge::new(Box::new(move |payload| {
            let bridge = inner.get().unwrap();
            let body = br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#;
            let bridge2 = bridge.clone();
            let id = payload["callId"].as_u64().unwrap();
            let seen = seen.clone();
            tokio::spawn(async move {
                handle(body, bridge2.as_ref()).await;
                *seen.lock().unwrap() = Some(bridge2.reply(id, json!({ "content": [] })));
            });
            true
        })));
        let _ = slot.set(bridge.clone());
        bridge.ready(tool());
        let call = br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"echo"}}"#;
        handle(call, bridge.as_ref()).await;
        assert_eq!(*delivered.lock().unwrap(), Some(false));
    }

    #[test]
    fn writing_tools_wait_longer() {
        assert_eq!(timeout_for("doc_write"), WRITE_TIMEOUT);
        assert_eq!(timeout_for("doc_read"), CALL_TIMEOUT);
    }

    /// 앱에 닿지 않은 호출(웹뷰가 아직 도구를 알리지 않았다)은 바뀐 것이 없다고만 한다.
    #[tokio::test]
    async fn a_call_the_app_never_received_changes_nothing() {
        let bridge = WebviewBridge::with_timeouts(Box::new(|_| true), short, short(""));
        let body =
            br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"doc_write"}}"#;
        let Reply::Json(v) = handle(body, &bridge).await else {
            panic!("json reply")
        };
        let text = v["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("This call changes nothing"), "{text}");
    }

    // ── 시간을 넘긴 문서 변경 ────────────────────

    type Sent = Arc<Mutex<Vec<Value>>>;

    /// 앱이 답하지 않는 다리. 보낸 호출을 적어 둔다. `doc_edit`만 시간이 짧다.
    fn quiet() -> (Arc<WebviewBridge>, Sent) {
        let sent = Sent::default();
        let seen = sent.clone();
        let bridge = Arc::new(WebviewBridge {
            late_wait: Duration::from_millis(40),
            late_grace: Duration::from_millis(40),
            ..WebviewBridge::with_timeouts(
                Box::new(move |payload| {
                    seen.lock().unwrap().push(payload);
                    true
                }),
                |name| {
                    if name == "doc_edit" {
                        short(name)
                    } else {
                        Duration::from_secs(5)
                    }
                },
                short(""),
            )
        });
        bridge.ready(
            [
                "doc_write",
                "doc_edit",
                "doc_read",
                "doc_create",
                "open_documents",
            ]
            .map(|name| json!({ "name": name }))
            .to_vec(),
        );
        (bridge, sent)
    }

    /// 부른 쪽 이름이 정해진 다리(바깥 에이전트처럼).
    struct Named<'a>(&'a str, &'a WebviewBridge);

    impl Bridge for Named<'_> {
        fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
            self.1.tools()
        }
        fn call<'a>(
            &'a self,
            _: Option<&'a str>,
            name: &'a str,
            args: Value,
            request: String,
        ) -> BridgeFuture<'a, Value> {
            self.1.call(Some(self.0), name, args, request)
        }
        fn cancel(&self, request: &str) {
            self.1.cancel(request)
        }
    }

    async fn rpc(bridge: &Named<'_>, name: &str, args: Value, id: u64) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": args } });
        let Reply::Json(v) = handle(body.to_string().as_bytes(), bridge).await else {
            panic!("json reply")
        };
        v["result"].clone()
    }

    /// 앱이 `n`개째 호출을 받을 때까지 양보한다.
    async fn received(sent: &Sent, n: usize) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while sent.lock().unwrap().len() < n {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    fn sent(sent: &Sent, n: usize) -> (u64, String, Value) {
        let call = sent.lock().unwrap()[n].clone();
        (
            call["callId"].as_u64().unwrap(),
            call["name"].as_str().unwrap().to_owned(),
            call["args"].clone(),
        )
    }

    /// 결과 글의 첫 줄(덧붙인 말이 있으면 그것).
    fn first_line(result: &Value) -> &str {
        result["content"][0]["text"].as_str().unwrap()
    }

    /// 덧붙인 말이 글 앞에 따로 놓였는지.
    fn noted(result: &Value, note: &str, rest: &str) -> bool {
        first_line(result) == format!("{note}\n")
            && result["content"][1]["text"] == rest
            && result["structuredContent"]["note"] == note
    }

    /// 웹뷰의 답: 글 마지막 줄에 변경 번호, structuredContent에 같은 것.
    fn applied(before: u64, after: u64) -> Value {
        json!({
            "content": [{ "type": "text", "text": format!("Done.\n{{\"applied\":true,\"changeSeqBefore\":{before},\"changeSeqAfter\":{after}}}") }],
            "structuredContent": { "ok": true, "applied": true, "changeSeqBefore": before, "changeSeqAfter": after, "content": "Done." }
        })
    }

    fn refused_stale() -> Value {
        json!({
            "content": [{ "type": "text", "text": "The document changed since you read it. Read it again." }],
            "isError": true,
            "structuredContent": { "ok": false, "code": "STALE", "applied": false, "content": "The document changed since you read it. Read it again." }
        })
    }

    /// 시간을 넘긴 변경은 다시 보내지 않고, 앱이 끝내 적었다면 다음 변경에 그 번호를 실어
    /// 웹뷰가 STALE로 거르게 한다.
    #[tokio::test]
    async fn a_timed_out_change_is_not_applied_twice() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        let first = rpc(
            &me,
            "doc_edit",
            json!({ "docId": "d1", "op": "replace_text" }),
            1,
        )
        .await;
        assert_eq!(first["isError"], true);
        let said = first_line(&first);
        assert!(
            said.contains("may still be applied")
                && said.contains("doc_read")
                && said.contains("expectedChangeSeq"),
            "{said}"
        );
        assert_eq!(calls.lock().unwrap().len(), 1);
        let (first_call, _, _) = sent(&calls, 0);

        // 앱이 아직 그 호출을 돌리는 동안 같은 줄의 변경을 또 보낸다: 앱에 보내지 않는다.
        let again = rpc(&me, "doc_write", json!({ "docId": "d1" }), 2).await;
        assert_eq!(first_line(&again), NOT_SENT);
        assert_eq!(calls.lock().unwrap().len(), 1, "not sent to the app");

        // 앱이 마침내 끝냈다: 변경은 한 번 적혔다. 웹뷰에는 여전히 전해지지 않은 답이다.
        assert!(!bridge.reply(first_call, applied(7, 9)));
        assert!(bridge.pending.lock().unwrap().is_empty());

        // 이제 보낸 변경에는 앞 변경 앞의 번호가 실린다(현재는 9이므로 웹뷰가 STALE로 거른다).
        let retry = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_write",
                    json!({ "docId": "d1" }),
                    3,
                )
                .await
            }
        });
        received(&calls, 2).await;
        let (answer, _, retry_args) = sent(&calls, 1);
        assert_eq!(retry_args["expectedChangeSeq"], 7);
        assert!(bridge.reply(answer, refused_stale()));
        let retry = retry.await.unwrap();
        assert!(noted(
            &retry,
            &Outcome::Applied(7, 9).note("doc_edit"),
            "The document changed since you read it. Read it again."
        ));
        assert!(
            bridge.late.lock().unwrap().is_empty(),
            "told once, then forgotten"
        );
    }

    /// 앞 호출이 끝났고 적히지 않았다면: 다음 읽기의 답에 그 사실을 싣는다.
    #[tokio::test]
    async fn a_read_carries_the_result_of_the_timed_out_change() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        assert!(rpc(&me, "doc_edit", json!({ "docId": "d1" }), 1).await["isError"] == true);
        assert!(!bridge.reply(1, refused_stale()));
        let read = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        assert!(bridge.reply(
            sent(&calls, 1).0,
            json!({ "content": [{ "type": "text", "text": "Body text." }] })
        ));
        let read = read.await.unwrap();
        // 읽기 결과에는 structuredContent가 없으니 글에만 싣는다.
        assert_eq!(
            first_line(&read),
            format!("{}\n", Outcome::NotApplied(Some("STALE")).note("doc_edit"))
        );
        assert_eq!(read["content"][1]["text"], "Body text.");
        assert!(bridge.late.lock().unwrap().is_empty());
        // 두 번째 읽기에는 더 붙이지 않는다.
        let read = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    3,
                )
                .await
            }
        });
        received(&calls, 3).await;
        assert!(bridge.reply(
            sent(&calls, 2).0,
            json!({ "content": [{ "type": "text", "text": "Body text." }] })
        ));
        assert_eq!(first_line(&read.await.unwrap()), "Body text.");
    }

    /// 앞 호출이 읽기의 답까지도 끝나지 않았다: 읽기는 가고, 아직 모른다고 적는다. 뒤늦은 답은
    /// 그다음 호출에 전한다.
    #[tokio::test]
    async fn a_change_with_its_own_change_seq_is_sent_while_the_earlier_one_is_unknown() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        assert!(rpc(&me, "doc_edit", json!({ "docId": "d1" }), 1).await["isError"] == true);
        let write = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_write",
                    json!({ "docId": "d1", "expectedChangeSeq": 7 }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        let (id, name, args) = sent(&calls, 1);
        assert_eq!(name, "doc_write");
        assert_eq!(args["expectedChangeSeq"], 7, "the caller's number is kept");
        assert!(bridge.reply(id, refused_stale()));
        assert!(write.await.unwrap()["isError"] == true);
    }

    #[tokio::test]
    async fn a_change_the_app_is_still_running_is_reported_as_unknown() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        assert!(rpc(&me, "doc_edit", json!({ "docId": "d1" }), 1).await["isError"] == true);
        let read = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        assert!(bridge.reply(
            sent(&calls, 1).0,
            json!({ "content": [{ "type": "text", "text": "Body text." }] })
        ));
        let read = read.await.unwrap();
        assert!(
            first_line(&read).starts_with("Note: your earlier doc_edit call on this document timed out and the app has not finished it yet"),
            "{}",
            first_line(&read)
        );
        assert_eq!(
            bridge.late.lock().unwrap().len(),
            1,
            "kept for the next call"
        );
        // 변경을 다시 보려면 여전히 막는다.
        let again = rpc(&me, "doc_write", json!({ "docId": "d1" }), 3).await;
        assert_eq!(first_line(&again), NOT_SENT);

        assert!(!bridge.reply(1, applied(7, 9)));
        let read = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    4,
                )
                .await
            }
        });
        received(&calls, 3).await;
        assert!(bridge.reply(
            sent(&calls, 2).0,
            json!({ "content": [{ "type": "text", "text": "Body text." }] })
        ));
        let read = read.await.unwrap();
        assert_eq!(
            first_line(&read),
            format!("{}\n", Outcome::Applied(7, 9).note("doc_edit"))
        );
        assert_eq!(read["content"][1]["text"], "Body text.");
    }

    /// 부른 쪽이 변경 번호를 스스로 정했다면 그대로 둔다(웹뷰가 STALE로 거른다).
    #[tokio::test]
    async fn a_change_number_given_by_the_caller_is_not_replaced() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        assert!(rpc(&me, "doc_edit", json!({ "docId": "d1" }), 1).await["isError"] == true);
        assert!(!bridge.reply(1, applied(7, 9)));
        let pending = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_write",
                    json!({ "docId": "d1", "expectedChangeSeq": 9 }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        pending.await.unwrap();
        assert_eq!(sent(&calls, 1).2["expectedChangeSeq"], 9);
    }

    /// 다른 부른 쪽의 호출은 기다리지도 막지도 않는다.
    #[tokio::test]
    async fn another_caller_is_not_kept_waiting() {
        let (bridge, calls) = quiet();
        assert!(
            rpc(
                &Named("one", &bridge),
                "doc_edit",
                json!({ "docId": "d1" }),
                1
            )
            .await["isError"]
                == true
        );
        let other = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("two", &bridge),
                    "doc_write",
                    json!({ "docId": "d1" }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        assert_eq!(sent(&calls, 1).2["expectedChangeSeq"], Value::Null);
        assert!(bridge.reply(sent(&calls, 1).0, applied(1, 2)));
        assert_eq!(
            first_line(&other.await.unwrap()),
            first_line(&applied(1, 2))
        );
    }

    /// 웹뷰가 다시 시작하면 답을 못 받은 기록은 버린다(영영 답이 오지 않으므로).
    #[tokio::test]
    async fn a_webview_that_starts_again_forgets_what_it_never_answered() {
        let (bridge, calls) = quiet();
        let me = Named("writer", &bridge);
        assert!(rpc(&me, "doc_edit", json!({ "docId": "d1" }), 1).await["isError"] == true);
        assert_eq!(
            first_line(&rpc(&me, "doc_write", json!({ "docId": "d1" }), 2).await),
            NOT_SENT
        );
        bridge.ready(
            ["doc_write", "doc_edit"]
                .map(|name| json!({ "name": name }))
                .to_vec(),
        );
        let change = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("writer", &bridge),
                    "doc_write",
                    json!({ "docId": "d1" }),
                    3,
                )
                .await
            }
        });
        received(&calls, 2).await;
        assert_eq!(
            sent(&calls, 1).2["expectedChangeSeq"],
            Value::Null,
            "sent without a change number"
        );
        assert!(bridge.reply(sent(&calls, 1).0, applied(1, 2)));
        assert_eq!(first_line(&change.await.unwrap()), first_line(&applied(1, 2)));
    }

    /// 기억은 오래가지 않는다.
    #[tokio::test]
    async fn an_old_record_is_forgotten() {
        let (bridge, calls) = quiet();
        assert!(
            rpc(
                &Named("one", &bridge),
                "doc_edit",
                json!({ "docId": "d1" }),
                1
            )
            .await["isError"]
                == true
        );
        bridge.late.lock().unwrap().get_mut(&1).unwrap().at = Instant::now() - LATE_TTL;
        let read = tokio::spawn({
            let bridge = bridge.clone();
            async move {
                rpc(
                    &Named("one", &bridge),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    2,
                )
                .await
            }
        });
        received(&calls, 2).await;
        assert!(bridge.reply(
            sent(&calls, 1).0,
            json!({ "content": [{ "type": "text", "text": "Body text." }] })
        ));
        assert_eq!(first_line(&read.await.unwrap()), "Body text.");
    }

    /// 시간이 지나도 적는 호출(읽기·앱 차례)은 기억하지 않는다.
    #[tokio::test]
    async fn only_document_changes_are_remembered() {
        let bridge = WebviewBridge::with_timeouts(Box::new(|_| true), short, short(""));
        bridge.ready(
            ["doc_read", "doc_create"]
                .map(|name| json!({ "name": name }))
                .to_vec(),
        );
        assert_eq!(
            bridge
                .call(
                    Some("one"),
                    "doc_read",
                    json!({ "docId": "d1" }),
                    "1".into()
                )
                .await,
            Err(BridgeError::Timeout)
        );
        assert!(!bridge.reply(1, json!({ "content": [] })));
        assert!(bridge.late.lock().unwrap().is_empty());
        let body =
            br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"doc_create"}}"#;
        let Reply::Json(v) = handle(body, &bridge).await else {
            panic!("json reply")
        };
        let text = v["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("Do not send it again yet") && text.contains("list"),
            "{text}"
        );
    }

    #[test]
    fn calls_are_sorted_by_what_they_touch() {
        let doc = json!({ "docId": "d1" });
        assert_eq!(subject("doc_edit", &doc), Some((Kind::Change, "d1".into())));
        assert_eq!(
            subject(
                "doc_command",
                &json!({ "docId": "d1", "op": "list_commands" })
            ),
            Some((Kind::Read, "d1".into()))
        );
        assert_eq!(subject("doc_read", &doc), Some((Kind::Read, "d1".into())));
        assert_eq!(
            subject("open_documents", &json!({ "action": "open" })),
            Some((Kind::App, String::new()))
        );
        assert_eq!(subject("doc_guide", &doc), None);
        assert_eq!(subject("doc_edit", &json!({})), None);
    }

    #[tokio::test]
    async fn tools_wait_for_the_webview() {
        let bridge = WebviewBridge::with_timeouts(Box::new(|_| true), short, short(""));
        assert_eq!(bridge.tools().await, Err(BridgeError::Timeout));
        bridge.ready(tool());
        assert_eq!(bridge.tools().await.unwrap().len(), 1);
    }
}
