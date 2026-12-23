//! 127.0.0.1의 `POST /mcp`(Streamable HTTP, SSE 없이 application/json).

use std::convert::Infallible;
use std::sync::Arc;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{HeaderValue, ALLOW, AUTHORIZATION, CONTENT_TYPE, ORIGIN, WWW_AUTHENTICATE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;

use serde_json::Value;

use super::external::{self, Desk, Outside};
use super::mail::{Mailbox, WithMail};
use super::protocol::{handle, Bridge, BridgeFuture, Reply};
use super::{Gate, Sessions};
use crate::log_dw;

const MAX_BODY: usize = 16 * 1024 * 1024;
const SESSION_HEADER: &str = "mcp-session-id";

/// 연결을 받아 처리한다(앱이 사는 동안).
pub async fn serve(
    listener: TcpListener,
    token: Arc<str>,
    bridge: Arc<dyn Bridge>,
    sessions: Sessions,
    desk: Arc<Desk>,
    mail: Arc<Mailbox>,
) {
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                log_dw(&format!("mcp accept failed: {e}"));
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
        };
        let token = token.clone();
        let bridge = bridge.clone();
        let sessions = sessions.clone();
        let desk = desk.clone();
        let mail = mail.clone();
        tokio::spawn(async move {
            let service = service_fn(move |req: Request<Incoming>| {
                let token = token.clone();
                let bridge = bridge.clone();
                let sessions = sessions.clone();
                let desk = desk.clone();
                let mail = mail.clone();
                async move {
                    let reply = route(req, &token, bridge.as_ref(), &sessions, &desk, &mail).await;
                    Ok::<_, Infallible>(reply)
                }
            });
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// DNS rebinding 방어(MCP 규격): Origin이 있으면 loopback이나 tauri:// 만 받는다.
fn origin_allowed(origin: Option<&HeaderValue>) -> bool {
    let Some(value) = origin else { return true };
    let Ok(origin) = value.to_str() else {
        return false;
    };
    if origin.starts_with("tauri://") {
        return true;
    }
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    ["127.0.0.1", "localhost", "[::1]", "tauri.localhost"]
        .iter()
        .any(|host| {
            rest.strip_prefix(host).is_some_and(|tail| {
                tail.is_empty()
                    || tail
                        .strip_prefix(':')
                        .is_some_and(|port| port.parse::<u16>().is_ok())
            })
        })
}

/// 걸리는 시간이 일치하는 길이에 기대지 않는 비교.
fn authorized(header: Option<&HeaderValue>, token: &str) -> bool {
    let Some(given) = header.and_then(|v| v.as_bytes().strip_prefix(b"Bearer ")) else {
        return false;
    };
    given.len() == token.len()
        && given
            .iter()
            .zip(token.as_bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

fn empty(status: StatusCode) -> Response<Full<Bytes>> {
    let mut res = Response::new(Full::new(Bytes::new()));
    *res.status_mut() = status;
    res
}

fn json_response(status: StatusCode, value: &serde_json::Value) -> Response<Full<Bytes>> {
    let mut res = Response::new(Full::new(Bytes::from(value.to_string())));
    *res.status_mut() = status;
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    res
}

/// 세션 토큰으로 온 요청: 도구를 돌리기 전에 그 세션의 문을 거친다.
struct Gated<'a> {
    inner: &'a dyn Bridge,
    gate: Arc<dyn Gate>,
    /// 세션 토큰(부른 쪽의 열쇠).
    client: &'a str,
}

impl Bridge for Gated<'_> {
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
            if self.gate.forbids(name, &args) {
                return Ok(super::forbidden());
            }
            if !self.gate.allow(name, &args).await {
                return Ok(super::refused());
            }
            let mut result = self
                .inner
                .call(Some(self.client), name, args, request)
                .await?;
            if let Some(note) = self.gate.note() {
                super::annotate(&mut result, note);
            }
            Ok(result)
        })
    }
    fn cancel(&self, request: &str) {
        self.inner.cancel(request)
    }
}

async fn route<B>(
    req: Request<B>,
    token: &str,
    bridge: &dyn Bridge,
    sessions: &Sessions,
    desk: &Arc<Desk>,
    mail: &Mailbox,
) -> Response<Full<Bytes>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if !origin_allowed(req.headers().get(ORIGIN)) {
        return empty(StatusCode::FORBIDDEN);
    }
    let header = req.headers().get(AUTHORIZATION);
    let found = sessions
        .all()
        .into_iter()
        .find(|(session, _)| authorized(header, session));
    // 문서를 바꾼 도구의 시간 초과를 부른 세션마다 따로 적는다. 토큰은 열쇠로만 쓰고 내보내지 않는다.
    let (gate, caller) = match found {
        Some((session, gate)) => (Some(gate), Some(session)),
        None => (None, None),
    };
    if gate.is_none() && !authorized(header, token) {
        let mut res = empty(StatusCode::UNAUTHORIZED);
        res.headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return res;
    }
    if req.uri().path() != "/mcp" {
        return empty(StatusCode::NOT_FOUND);
    }
    if req.method() != Method::POST {
        let mut res = empty(StatusCode::METHOD_NOT_ALLOWED);
        res.headers_mut()
            .insert(ALLOW, HeaderValue::from_static("POST"));
        return res;
    }
    let session_name = req
        .headers()
        .get(SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(external::name_from_session_id);
    let Ok(body) = Limited::new(req.into_body(), MAX_BODY).collect().await else {
        return empty(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let body = body.to_bytes();
    let mut issued = None;
    let reply = match gate {
        Some(gate) => {
            let tools = WithMail {
                inner: bridge,
                mail,
                me: gate.mail_name().into(),
            };
            handle(
                &body,
                &Gated {
                    inner: &tools,
                    gate,
                    client: caller.as_deref().unwrap_or_default(),
                },
            )
            .await
        }
        None => {
            // 앱 전역 토큰: 바깥 에이전트.
            let message: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let declared = external::declared_name(&message);
            if message["method"] == "initialize" {
                issued = declared.as_deref().map(external::session_id);
            }
            let client = declared.or(session_name);
            let tools = WithMail {
                inner: bridge,
                mail,
                me: format!("ext:{}", client.as_deref().unwrap_or("app")),
            };
            let outside = Outside {
                inner: &tools,
                desk: desk.clone(),
                client,
            };
            handle(&body, &outside).await
        }
    };
    let mut res = match reply {
        Reply::Accepted => empty(StatusCode::ACCEPTED),
        Reply::Json(value) => json_response(StatusCode::OK, &value),
        Reply::Rejected(value) => json_response(StatusCode::BAD_REQUEST, &value),
    };
    if let Some(id) = issued.and_then(|id| HeaderValue::from_str(&id).ok()) {
        res.headers_mut().insert(SESSION_HEADER, id);
    }
    res
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{json, Value};
    use tokio::sync::mpsc;

    use super::*;
    use crate::mcp::protocol::BridgeFuture;

    const TOKEN: &str = "0123456789abcdef";

    /// 창이 없는 앱: 묻는 호출은 바로 거절된다.
    fn nobody() -> Arc<Desk> {
        Arc::new(Desk::new(Box::new(|_, _| false), Duration::ZERO))
    }

    fn nomail() -> Mailbox {
        let dir = std::env::temp_dir().join(format!("dw-http-mail-{}", std::process::id()));
        Mailbox::new(dir, Box::new(|_| {}))
    }

    async fn send(method: Method, headers: &[(&str, &str)], body: &str) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri("/mcp");
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = route(
            req.body(Full::new(Bytes::from(body.to_string()))).unwrap(),
            TOKEN,
            &Fake,
            &Sessions::default(),
            &nobody(),
            &nomail(),
        )
        .await;
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn rpc(body: &str) -> (StatusCode, Value) {
        send(
            Method::POST,
            &[("authorization", "Bearer 0123456789abcdef")],
            body,
        )
        .await
    }

    #[tokio::test]
    async fn missing_or_wrong_token_is_401() {
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(
            send(Method::POST, &[], ping).await.0,
            StatusCode::UNAUTHORIZED
        );
        for wrong in ["Bearer 0123456789abcdee", "Bearer 0123", "0123456789abcdef"] {
            let got = send(Method::POST, &[("authorization", wrong)], ping)
                .await
                .0;
            assert_eq!(got, StatusCode::UNAUTHORIZED, "{wrong}");
        }
        assert_eq!(rpc(ping).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn origin_guard() {
        let auth = ("authorization", "Bearer 0123456789abcdef");
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        for ok in [
            "http://127.0.0.1:5000",
            "http://localhost",
            "tauri://localhost",
            "http://[::1]:80",
        ] {
            let got = send(Method::POST, &[auth, ("origin", ok)], ping).await.0;
            assert_eq!(got, StatusCode::OK, "{ok}");
        }
        for bad in [
            "https://example.com",
            "http://127.0.0.1.example.com",
            "http://localhost@example.com",
            "null",
        ] {
            let got = send(Method::POST, &[auth, ("origin", bad)], ping).await.0;
            assert_eq!(got, StatusCode::FORBIDDEN, "{bad}");
        }
    }

    #[tokio::test]
    async fn get_is_405() {
        let got = send(
            Method::GET,
            &[("authorization", "Bearer 0123456789abcdef")],
            "",
        )
        .await
        .0;
        assert_eq!(got, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn initialize_negotiates_version() {
        for (asked, expected) in [
            ("2025-06-18", "2025-06-18"),
            ("2025-11-25", "2025-11-25"),
            ("1999-01-01", "2025-11-25"),
        ] {
            let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": { "protocolVersion": asked } });
            let (status, v) = rpc(&body.to_string()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(v["result"]["protocolVersion"], expected);
            assert_eq!(v["result"]["serverInfo"]["name"], "doorwest");
            assert_eq!(v["result"]["capabilities"]["tools"]["listChanged"], false);
        }
    }

    #[tokio::test]
    async fn notification_is_202_without_body() {
        let (status, v) = rpc(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).await;
        assert_eq!((status, v), (StatusCode::ACCEPTED, Value::Null));
    }

    #[tokio::test]
    async fn json_rpc_errors() {
        for (body, status, code) in [
            ("{", StatusCode::BAD_REQUEST, -32700),
            ("[]", StatusCode::BAD_REQUEST, -32600),
            (
                r#"{"jsonrpc":"2.0","id":1}"#,
                StatusCode::BAD_REQUEST,
                -32600,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"nope"}"#,
                StatusCode::OK,
                -32601,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#,
                StatusCode::OK,
                -32602,
            ),
            (
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x"}}"#,
                StatusCode::OK,
                -32602,
            ),
        ] {
            let (got, v) = rpc(body).await;
            assert_eq!(
                (got, v["error"]["code"].as_i64()),
                (status, Some(code)),
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn stateless_tools_without_initialize() {
        let headers = [
            ("authorization", "Bearer 0123456789abcdef"),
            ("mcp-method", "tools/call"),
            ("mcp-name", "echo"),
        ];
        let body = r#"{"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"echo","arguments":{"n":2}}}"#;
        let (status, v) = send(Method::POST, &headers, body).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["result"]["args"]["n"], 2);
        let (_, list) = rpc(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).await;
        assert_eq!(list["result"]["tools"][0]["name"], "echo");
    }

    type Events = mpsc::UnboundedReceiver<(String, Value)>;

    fn desk(wait: Duration) -> (Arc<Desk>, Events) {
        let (send, events) = mpsc::unbounded_channel();
        let emit = move |name: &str, payload| send.send((name.to_string(), payload)).is_ok();
        (Arc::new(Desk::new(Box::new(emit), wait)), events)
    }

    /// 답을 기다리는 시험용: 시험이 답하기 전에는 끝나지 않는 길이.
    const LONG: Duration = Duration::from_secs(3600);

    /// 앱 전역 토큰으로 한 요청.
    async fn external(
        desk: Arc<Desk>,
        headers: Vec<(&'static str, String)>,
        message: Value,
    ) -> Response<Full<Bytes>> {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("authorization", format!("Bearer {TOKEN}"));
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let body = Full::new(Bytes::from(message.to_string()));
        route(
            req.body(body).unwrap(),
            TOKEN,
            &Fake,
            &Sessions::default(),
            &desk,
            &nomail(),
        )
        .await
    }

    async fn result(res: Response<Full<Bytes>>) -> Value {
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice::<Value>(&bytes).unwrap()["result"].take()
    }

    fn call(name: &str, args: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": name, "arguments": args } })
    }

    fn overwrite(path: &str) -> Value {
        call(
            "open_documents",
            json!({ "action": "save_as", "docId": "d", "path": path, "overwrite": true }),
        )
    }

    fn as_client(name: &str) -> Vec<(&'static str, String)> {
        vec![(SESSION_HEADER, external::session_id(name))]
    }

    /// 인자를 그대로 돌려줘 도구가 돌았는지 보인다.
    struct Fake;
    impl Bridge for Fake {
        fn tools(&self) -> BridgeFuture<'_, Vec<Value>> {
            Box::pin(async {
                Ok(["echo", "open_documents", "doc_write"]
                    .map(|name| json!({ "name": name }))
                    .to_vec())
            })
        }
        fn call<'a>(
            &'a self,
            _client: Option<&'a str>,
            _name: &'a str,
            args: Value,
            _request: String,
        ) -> BridgeFuture<'a, Value> {
            Box::pin(async move { Ok(json!({ "content": [], "args": args })) })
        }
    }

    async fn event(events: &mut Events) -> (String, Value) {
        events.recv().await.unwrap()
    }

    #[tokio::test]
    async fn unanswered_overwrite_is_denied_after_the_wait() {
        let (desk, mut events) = desk(Duration::from_millis(20));
        let res = external(
            desk.clone(),
            as_client("claude-code"),
            overwrite("/nx/a.hwpx"),
        )
        .await;
        let denied = result(res).await;
        assert_eq!(denied["isError"], true);
        assert!(denied.get("args").is_none(), "the tool must not run");
        let (name, card) = event(&mut events).await;
        assert_eq!(name, "mcp-permission");
        assert_eq!(card["client"], "claude-code");
        assert_eq!(card["summary"]["action"], "overwrite");
        assert_eq!(card["summary"]["text"], "/nx/a.hwpx");
        let (name, closed) = event(&mut events).await;
        assert_eq!(name, "mcp-permission-closed");
        assert_eq!(closed["requestId"], card["requestId"]);
        // 닫힌 뒤의 허용은 아무것도 하지 않는다.
        assert!(!desk.answer(card["requestId"].as_str().unwrap(), true, true));
    }

    #[tokio::test]
    async fn open_and_discard_are_asked_and_a_denial_stops_them() {
        for args in [
            json!({ "action": "open", "path": "/nx/a.hwpx" }),
            json!({ "action": "close", "docId": "d", "discard": true }),
        ] {
            let (desk, mut events) = desk(LONG);
            let asked = tokio::spawn(external(
                desk.clone(),
                Vec::new(),
                call("open_documents", args.clone()),
            ));
            let (_, card) = event(&mut events).await;
            assert_eq!(card["client"], Value::Null);
            assert_eq!(
                card["sessionScope"], false,
                "a nameless client is not remembered"
            );
            assert!(desk.answer(card["requestId"].as_str().unwrap(), false, false));
            assert_eq!(
                result(asked.await.unwrap()).await["isError"],
                true,
                "{args}"
            );
        }
    }

    #[tokio::test]
    async fn approval_once_proceeds_and_asks_again() {
        let (desk, mut events) = desk(LONG);
        for _ in 0..2 {
            let asked = tokio::spawn(external(
                desk.clone(),
                as_client("claude-code"),
                overwrite("/nx/a.hwpx"),
            ));
            let (name, card) = event(&mut events).await;
            assert_eq!(name, "mcp-permission");
            assert!(desk.answer(card["requestId"].as_str().unwrap(), true, false));
            let ran = result(asked.await.unwrap()).await;
            assert_eq!(ran["args"]["path"], "/nx/a.hwpx");
        }
    }

    #[tokio::test]
    async fn session_allowance_is_per_client_and_per_target() {
        let (desk, mut events) = desk(LONG);
        let asked = tokio::spawn(external(
            desk.clone(),
            as_client("claude-code"),
            overwrite("/nx/a.hwpx"),
        ));
        let (_, card) = event(&mut events).await;
        assert!(desk.answer(card["requestId"].as_str().unwrap(), true, true));
        assert!(result(asked.await.unwrap()).await.get("args").is_some());

        let again = external(
            desk.clone(),
            as_client("claude-code"),
            overwrite("/nx/a.hwpx"),
        )
        .await;
        assert!(result(again).await.get("args").is_some());
        assert!(events.try_recv().is_err(), "no second card");

        for (client, path) in [("codex", "/nx/a.hwpx"), ("claude-code", "/nx/b.hwpx")] {
            let asked = tokio::spawn(external(desk.clone(), as_client(client), overwrite(path)));
            let (name, card) = event(&mut events).await;
            assert_eq!(name, "mcp-permission", "{client} {path}");
            assert!(desk.answer(card["requestId"].as_str().unwrap(), false, false));
            assert_eq!(result(asked.await.unwrap()).await["isError"], true);
        }
    }

    #[tokio::test]
    async fn ordinary_edits_are_not_asked() {
        let (desk, mut events) = desk(LONG);
        for message in [
            call("doc_write", json!({ "docId": "d", "blocks": [] })),
            call("open_documents", json!({ "action": "save", "docId": "d" })),
            call(
                "open_documents",
                json!({ "action": "save_as", "docId": "d", "path": "/nx/new.hwpx" }),
            ),
            call("open_documents", json!({ "action": "close", "docId": "d" })),
        ] {
            let res = external(desk.clone(), as_client("claude-code"), message.clone()).await;
            assert!(result(res).await.get("args").is_some(), "{message}");
        }
        assert!(events.try_recv().is_err());
    }

    #[tokio::test]
    async fn initialize_issues_a_header_that_names_later_calls() {
        let (desk, mut events) = desk(Duration::ZERO);
        let init = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": { "clientInfo": { "name": "codex", "version": "1" } } });
        let res = external(desk.clone(), Vec::new(), init).await;
        let id = res.headers()[SESSION_HEADER].to_str().unwrap().to_string();
        external(desk, vec![(SESSION_HEADER, id)], overwrite("/nx/a.hwpx")).await;
        assert_eq!(event(&mut events).await.1["client"], "codex");
    }

    #[tokio::test]
    async fn a_cancelled_request_cannot_be_approved_later() {
        let (desk, mut events) = desk(LONG);
        let asked = tokio::spawn(external(
            desk.clone(),
            as_client("claude-code"),
            overwrite("/nx/a.hwpx"),
        ));
        let (_, card) = event(&mut events).await;
        let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": { "requestId": 1 } });
        external(desk.clone(), as_client("claude-code"), cancel).await;
        assert_eq!(event(&mut events).await.0, "mcp-permission-closed");
        assert!(!desk.answer(card["requestId"].as_str().unwrap(), true, false));
        assert_eq!(result(asked.await.unwrap()).await["isError"], true);
    }
    /// 검토 세션의 토큰으로 온 호출은 저장·버리기까지 도구에 닿지 않는다.
    #[tokio::test]
    async fn a_reviewer_token_cannot_save_or_discard() {
        use crate::agent::reviewer_gate;

        let sessions = Sessions::default();
        let token = sessions.open(reviewer_gate()).unwrap();
        let run = |message: Value| {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/mcp")
                .header("authorization", format!("Bearer {token}"))
                .body(Full::new(Bytes::from(message.to_string())))
                .unwrap();
            let sessions = sessions.clone();
            async move {
                let desk = nobody();
                result(route(req, TOKEN, &Fake, &sessions, &desk, &nomail()).await).await
            }
        };
        let open = |args: Value| call("open_documents", args);
        // 시험에는 도는 세션이 없어 어떤 호출도 돌지 않는다: 누가 막았는지를 문구로 가른다.
        let by_role = |got: &Value| {
            got["content"][0]["text"]
                .as_str()
                .is_some_and(|text| text.starts_with("Your role is read-only"))
        };
        for message in [
            open(json!({ "action": "save", "docId": "d" })),
            open(json!({ "action": "save_as", "docId": "d", "path": "/nx/new.hwpx" })),
            open(json!({ "action": "close", "docId": "d", "discard": true })),
            open(json!({ "action": "close", "docId": "d" })),
            call("doc_write", json!({ "docId": "d", "blocks": [] })),
        ] {
            let got = run(message.clone()).await;
            assert!(by_role(&got), "{message}: {got}");
            assert!(
                got.get("args").is_none(),
                "the tool must not run: {message}"
            );
        }
        let list = run(open(json!({ "action": "list" }))).await;
        assert!(
            !by_role(&list),
            "reading is not the role's business: {list}"
        );
    }
}
