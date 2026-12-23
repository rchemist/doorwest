//! 가짜 상류(로컬 HTTP)로 프록시를 끝까지 돌린다. 실제 z.ai는 부르지 않는다.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Body, Bytes, Frame, Incoming};
use hyper::{Request, Response};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::keys::{KeyStore, MemoryKeys};
use super::pool::{format_reset, lock};
use super::proxy::{bind, now, serve, Config, Proxy};
use super::{check_new_key, clean_models, issue_token, usage};

/// 상류가 본 요청 하나.
#[derive(Clone, Debug)]
struct Seen {
    path: String,
    key: String,
    model: String,
}

type Answer = (u16, String);
/// (본 요청, 순번) → 답
type Rule = Box<dyn Fn(&Seen, usize) -> Answer + Send + Sync>;

/// 조각을 시험이 하나씩 밀어 넣는 SSE 본문.
struct Pushed(mpsc::UnboundedReceiver<Bytes>);

impl Body for Pushed {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|chunk| chunk.map(|c| Ok(Frame::data(c))))
    }
}

#[derive(Default)]
struct Upstream {
    seen: Mutex<Vec<Seen>>,
    streams: Mutex<VecDeque<mpsc::UnboundedReceiver<Bytes>>>,
}

async fn upstream(rule: Rule) -> (String, Arc<Upstream>) {
    let state = Arc::new(Upstream::default());
    let rule = Arc::new(rule);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = state.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (shared, rule) = (shared.clone(), rule.clone());
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let (shared, rule) = (shared.clone(), rule.clone());
                    async move {
                        let path = request.uri().to_string();
                        let auth = request
                            .headers()
                            .get("authorization")
                            .unwrap()
                            .to_str()
                            .unwrap();
                        let key = auth.trim_start_matches("Bearer ").to_string();
                        assert!(request.headers().get("x-api-key").is_none());
                        let body = request.into_body().collect().await.unwrap().to_bytes();
                        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                        let model = body["model"].as_str().unwrap_or("").to_string();
                        let seen = Seen { path, key, model };
                        let index = {
                            let mut list = shared.seen.lock().unwrap();
                            list.push(seen.clone());
                            list.len() - 1
                        };
                        let (status, text) = rule(&seen, index);
                        let body = if text == "sse" {
                            let rx = shared.streams.lock().unwrap().pop_front().unwrap();
                            Pushed(rx).boxed_unsync()
                        } else {
                            Full::new(Bytes::from(text)).boxed_unsync()
                        };
                        Ok::<_, Infallible>(Response::builder().status(status).body(body).unwrap())
                    }
                });
                let io = hyper_util::rt::TokioIo::new(stream);
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (url, state)
}

struct Rig {
    proxy: Arc<Proxy>,
    url: String,
    token: String,
    upstream: Arc<Upstream>,
    keys: Arc<MemoryKeys>,
}

impl Rig {
    async fn new(aliases: &[&str], models: &[&str], rule: Rule) -> Rig {
        let (base, upstream) = upstream(rule).await;
        let keys = Arc::new(MemoryKeys::default());
        for alias in aliases {
            keys.put(alias, &format!("fake-{alias}")).unwrap();
        }
        let config = Config {
            upstream: format!("{base}/api/anthropic"),
            monitor_url: format!("{base}/api/monitor/usage/quota/limit"),
            retries_1302: 2,
            backoff_1302: Duration::from_millis(5),
            wait_1302: Duration::from_millis(100),
            soft_1302: Duration::from_millis(100),
            ..Config::default()
        };
        let proxy = Proxy::new(config, keys.clone(), clean_models(models.iter().copied())).unwrap();
        proxy.reload().await;
        let (listener, port) = bind().unwrap();
        tokio::spawn(serve(proxy.clone(), listener));
        let token = issue_token(&proxy).unwrap();
        Rig {
            proxy,
            url: format!("http://127.0.0.1:{port}"),
            token,
            upstream,
            keys,
        }
    }

    async fn post(&self, session: &str, model: &str) -> reqwest::Response {
        let user = json!({ "device_id": "d", "session_id": session }).to_string();
        let body = json!({ "model": model, "metadata": { "user_id": user } }).to_string();
        reqwest::Client::new()
            .post(format!("{}/v1/messages?beta=true", self.url))
            .header("Authorization", format!("Bearer {}", self.token))
            .body(body)
            .send()
            .await
            .unwrap()
    }

    /// 상류가 본 (키, 모델) 순서.
    fn seen(&self) -> Vec<(String, String)> {
        let list = self.upstream.seen.lock().unwrap();
        list.iter()
            .map(|s| (s.key.clone(), s.model.clone()))
            .collect()
    }

    fn keys_seen(&self) -> Vec<String> {
        self.seen().into_iter().map(|(k, _)| k).collect()
    }
}

fn limit(code: u32, reset_in: f64) -> Answer {
    let message = format!(
        "[{code}][limit will reset at {}]",
        format_reset(now() + reset_in)
    );
    let body = json!({ "error": { "code": code.to_string(), "message": message } });
    (429, body.to_string())
}

fn ok() -> Answer {
    (200, "{\"ok\":true}".into())
}

#[tokio::test]
async fn a_limited_key_rests_and_the_other_one_continues() {
    let rule: Rule = Box::new(|s, _| {
        if s.key == "fake-a" {
            limit(1308, 3600.0)
        } else {
            ok()
        }
    });
    let rig = Rig::new(&["a", "b"], &["m1"], rule).await;
    let response = rig.post("s1", "m1").await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.text().await.unwrap(), "{\"ok\":true}");
    // 쉬는 키는 새 세션에도 다시 쓰지 않는다.
    assert_eq!(rig.post("s2", "m1").await.status(), 200);
    assert_eq!(rig.keys_seen(), ["fake-a", "fake-b", "fake-b"]);
    let rest = lock(&rig.proxy.pool).status(now())[0].resting_sec;
    assert!((3590..=3610).contains(&rest), "{rest}");
    assert_eq!(
        rig.upstream.seen.lock().unwrap()[0].path,
        "/api/anthropic/v1/messages?beta=true"
    );
}

#[tokio::test]
async fn all_resting_answers_1308_with_the_earliest_reset() {
    for code in [1310, 1113] {
        let rule: Rule =
            Box::new(move |s, _| limit(code, if s.key == "fake-a" { 7200.0 } else { 600.0 }));
        let rig = Rig::new(&["a", "b"], &["m1"], rule).await;
        for round in 0..2 {
            let response = rig.post("s1", "m1").await;
            assert_eq!(response.status(), 429);
            let body: Value = serde_json::from_str(&response.text().await.unwrap()).unwrap();
            assert_eq!(body["error"]["code"], "1308", "{round}");
            let earliest = lock(&rig.proxy.pool).all_resting_until(now()).unwrap();
            let message = body["error"]["message"].as_str().unwrap();
            assert!(message.contains(&format_reset(earliest)), "{message}");
            assert!(earliest - now() < 700.0);
        }
        // 둘째 요청은 상류에 가지 않는다.
        assert_eq!(rig.keys_seen(), ["fake-a", "fake-b"]);
    }
}

#[tokio::test]
async fn concurrency_retries_the_same_key_then_detours_one_request() {
    let rule: Rule = Box::new(|s, i| {
        if s.key == "fake-a" && i < 3 {
            limit(1302, 0.0)
        } else {
            ok()
        }
    });
    let rig = Rig::new(&["a", "b"], &["m1"], rule).await;
    assert_eq!(rig.post("s1", "m1").await.status(), 200);
    assert_eq!(rig.keys_seen(), ["fake-a", "fake-a", "fake-a", "fake-b"]);
    tokio::time::sleep(Duration::from_millis(150)).await;
    // 세션은 제 키에 남는다.
    assert_eq!(rig.post("s1", "m1").await.status(), 200);
    assert_eq!(rig.keys_seen()[4], "fake-a");
}

#[tokio::test]
async fn concurrency_with_one_key_gives_up_with_the_upstream_answer() {
    let rule: Rule = Box::new(|_, _| limit(1302, 0.0));
    let rig = Rig::new(&["a"], &["m1"], rule).await;
    let response = rig.post("s1", "m1").await;
    assert_eq!(response.status(), 429);
    assert!(response.text().await.unwrap().contains("1302"));
    assert_eq!(rig.keys_seen().len(), 4);
}

#[tokio::test]
async fn overload_moves_to_the_next_model_once() {
    let rule: Rule = Box::new(|_, _| (529, json!({ "error": { "code": "1305" } }).to_string()));
    let rig = Rig::new(&["a", "b"], &["m1", "m2", "m3"], rule).await;
    assert_eq!(rig.post("s1", "claude-anything").await.status(), 529);
    let pairs = [
        ("fake-a".to_string(), "m1".to_string()),
        ("fake-a".into(), "m2".into()),
    ];
    assert_eq!(rig.seen(), pairs);
}

#[tokio::test]
async fn the_default_model_is_pinned_and_a_chosen_one_is_kept() {
    let rig = Rig::new(&["a"], &["m1", "m2"], Box::new(|_, _| ok())).await;
    rig.post("s1", "claude-opus").await;
    rig.post("s1", "m2").await;
    let models: Vec<String> = rig.seen().into_iter().map(|(_, m)| m).collect();
    assert_eq!(models, ["m1", "m2"]);
}

#[tokio::test]
async fn sessions_stick_to_their_key() {
    let rig = Rig::new(&["a", "b"], &["m1"], Box::new(|_, _| ok())).await;
    for session in ["s1", "s2", "s1", "s2", "s1"] {
        rig.post(session, "m1").await;
    }
    assert_eq!(
        rig.keys_seen(),
        ["fake-a", "fake-b", "fake-a", "fake-b", "fake-a"]
    );
}

#[tokio::test]
async fn sse_chunks_arrive_before_the_stream_ends() {
    let rig = Rig::new(&["a"], &["m1"], Box::new(|_, _| (200, "sse".into()))).await;
    let (tx, rx) = mpsc::unbounded_channel();
    rig.upstream.streams.lock().unwrap().push_back(rx);
    let wait = Duration::from_secs(5);
    tx.send(Bytes::from_static(b"event: one\n\n")).unwrap();
    let mut response = tokio::time::timeout(wait, rig.post("s1", "m1"))
        .await
        .unwrap();
    for expected in ["event: one\n\n", "event: two\n\n"] {
        let chunk = tokio::time::timeout(wait, response.chunk())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(chunk, expected.as_bytes());
        if expected.contains("one") {
            tx.send(Bytes::from_static(b"event: two\n\n")).unwrap();
        }
    }
    drop(tx);
    assert!(response.chunk().await.unwrap().is_none());
}

#[tokio::test]
async fn an_unknown_token_is_refused_and_key_changes_apply_at_once() {
    let rig = Rig::new(&[], &["m1"], Box::new(|_, _| ok())).await;
    let stranger = reqwest::Client::new()
        .post(format!("{}/v1/messages", rig.url))
        .header("Authorization", "Bearer nope")
        .send()
        .await
        .unwrap();
    assert_eq!(stranger.status(), 401);
    assert_eq!(rig.post("s1", "m1").await.status(), 401);
    rig.keys.put("late", "fake-late").unwrap();
    assert_eq!(rig.post("s1", "m1").await.status(), 200);
    rig.keys.remove("late").unwrap();
    rig.proxy.reload().await;
    assert_eq!(rig.post("s1", "m1").await.status(), 401);
    assert_eq!(rig.keys_seen(), ["fake-late"]);
}

#[tokio::test]
async fn the_monitor_is_read_per_key_and_a_full_window_rests_it() {
    let rule: Rule = Box::new(|s, _| {
        assert_eq!(s.path, "/api/monitor/usage/quota/limit");
        let percentage = if s.key == "fake-a" { 100 } else { 10 };
        let reset = ((now() + 3600.0) * 1000.0) as u64;
        let limit = json!({ "type": "TOKENS_LIMIT", "unit": 3, "number": 5,
            "percentage": percentage, "nextResetTime": reset });
        (
            200,
            json!({ "success": true, "data": { "limits": [limit] } }).to_string(),
        )
    });
    let rig = Rig::new(&["a", "b"], &["m1"], rule).await;
    usage::poll_once(&rig.proxy).await;
    let status = lock(&rig.proxy.pool).status(now());
    assert!(status[0].resting_sec > 3500);
    assert_eq!(status[1].resting_sec, 0);
    assert_eq!(status[1].limits[0].window, "5h");
    let shown = serde_json::to_string(&status).unwrap();
    assert!(!shown.contains("fake-"), "{shown}");
}

#[test]
fn settings_input_is_checked() {
    assert_eq!(
        clean_models([" a ", "", "b c", "a", "glm-5.4"]),
        ["a", "glm-5.4"]
    );
    assert_eq!(clean_models([]), ["glm-5.3-flash"]);
    assert!(check_new_key("main", "abc.def").is_ok());
    assert_eq!(check_new_key("", "k"), Err("alias"));
    assert_eq!(check_new_key(&"x".repeat(33), "k"), Err("alias"));
    assert_eq!(check_new_key("main", "a b"), Err("key"));
}

#[cfg(unix)]
/// GLM 세션의 자식이 받는 환경만으로 프록시를 지나 상류에 진짜 키가 간다.
#[tokio::test(flavor = "current_thread")]
async fn the_agent_environment_reaches_the_proxy_without_the_real_key() {
    let rig = Rig::new(&["k1"], &["glm-a"], Box::new(|_, _| ok())).await;
    let token = issue_token(&rig.proxy).unwrap();
    let base = [
        ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        (
            "CLAUDE_CODE_OAUTH_TOKEN".to_string(),
            "subscription".to_string(),
        ),
        ("ANTHROPIC_API_KEY".to_string(), "api".to_string()),
    ];
    let mut env = crate::agent::env::child_env(&base, std::path::Path::new("/usr/bin/curl"));
    crate::agent::env::with_glm(&mut env, &rig.url, &token, std::path::Path::new("/nx/glm"));
    assert!(!env
        .iter()
        .any(|(k, _)| k == "ANTHROPIC_API_KEY" || k == "CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(!env.iter().any(|(_, v)| v.contains("fake-k1")));
    let child = tokio::task::spawn_blocking(move || {
        std::process::Command::new("/bin/sh")
            .args(["-c", "/usr/bin/curl -s -o /dev/null -w %{http_code} -H \"Authorization: Bearer $ANTHROPIC_AUTH_TOKEN\" -H content-type:application/json -d '{\"model\":\"claude-x\"}' \"$ANTHROPIC_BASE_URL/v1/messages\""])
            .env_clear()
            .envs(env)
            .output()
            .unwrap()
    });
    assert_eq!(child.await.unwrap().stdout, b"200");
    assert_eq!(rig.keys_seen(), ["fake-k1"]);
}
