//! 127.0.0.1의 Anthropic 호환 프록시. 세션 토큰을 확인하고 진짜 키로 바꿔 상류에 보낸다.
//! 성공 응답은 조각이 오는 대로 흘려보낸다(SSE).
// 출처: rchemist harness glm-proxy(internal/glm/proxy.go)의 정책을 옮김.

use std::collections::HashSet;
use std::convert::Infallible;
use std::net::TcpListener;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::header::{HeaderMap, HeaderName, AUTHORIZATION, CONTENT_TYPE};
use hyper::{Request, Response, StatusCode};
use serde_json::{json, Value};

use super::keys::KeyStore;
use super::pool::{error_code, format_reset, lock, parse_reset, Lease, Pool, Shared};
use crate::log_dw;

pub const UPSTREAM: &str = "https://api.z.ai/api/anthropic";
/// 대화에 그림·PDF가 실려도 넉넉한 상한.
const MAX_REQUEST: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct Config {
    pub upstream: String,
    pub monitor_url: String,
    /// 같은 키의 1302 재시도 횟수와 첫 대기(두 배씩).
    pub retries_1302: u32,
    pub backoff_1302: Duration,
    /// 다른 키가 없을 때 1302를 붙들고 기다리는 총 시간.
    pub wait_1302: Duration,
    /// 1302가 이어진 키를 새 배정에서 빼는 시간.
    pub soft_1302: Duration,
    pub poll: Duration,
    pub min_gap: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            upstream: UPSTREAM.into(),
            monitor_url: super::usage::MONITOR_URL.into(),
            retries_1302: 4,
            backoff_1302: Duration::from_secs(1),
            wait_1302: Duration::from_secs(180),
            soft_1302: Duration::from_secs(3),
            poll: Duration::from_secs(120),
            min_gap: Duration::from_secs(20),
        }
    }
}

pub struct Proxy {
    pub config: Config,
    pub pool: Shared,
    pub client: reqwest::Client,
    /// 사용자가 고른 모델. 첫째가 고정 기본값이다.
    pub models: RwLock<Vec<String>>,
    pub tokens: Mutex<HashSet<String>>,
    pub wake: tokio::sync::Notify,
    store: Arc<dyn KeyStore>,
    /// 키 목록 읽기를 줄 세워, 늦게 끝난 옛 결과가 새 결과를 덮지 않게 한다.
    reloading: tokio::sync::Mutex<()>,
}

pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

type OutBody = UnsyncBoxBody<Bytes, Box<dyn std::error::Error + Send + Sync>>;

/// 상류 본문을 그대로 넘기면서, 끝나거나 버려질 때까지 키를 빌려 둔다.
struct Leased {
    inner: reqwest::Body,
    _lease: Lease,
}

impl Body for Leased {
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx).map_err(Into::into)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

fn full(bytes: impl Into<Bytes>) -> OutBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

/// 상류의 한 번 건너는 머리말과, 진짜 키로 바꿔 넣을 머리말.
fn hop(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "host"
            | "content-length"
            | "connection"
            | "transfer-encoding"
            | "keep-alive"
            | "authorization"
            | "x-api-key"
            | "accept-encoding"
    )
}

fn end_to_end(headers: &HeaderMap) -> HeaderMap {
    headers
        .iter()
        .filter(|(name, _)| !hop(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn reply(status: StatusCode, headers: HeaderMap, body: OutBody) -> Response<OutBody> {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

fn error(status: StatusCode, kind: &str, code: Option<&str>, message: String) -> Response<OutBody> {
    let mut error = json!({ "type": kind, "message": message });
    if let Some(code) = code {
        error["code"] = code.into();
    }
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("application/json"),
    );
    reply(
        status,
        headers,
        full(json!({ "type": "error", "error": error }).to_string()),
    )
}

fn quota_error(until: f64) -> Response<OutBody> {
    let message = format!(
        "[1308][every GLM key is resting; limit will reset at {}]",
        format_reset(until)
    );
    error(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limit_error",
        Some("1308"),
        message,
    )
}

/// `metadata.user_id`의 session_id(Claude Code는 JSON 문자열로 보낸다). 없으면 user_id 전체.
fn session_id(body: &Value) -> Option<String> {
    let user = body.pointer("/metadata/user_id")?.as_str()?;
    let nested = serde_json::from_str::<Value>(user).ok();
    let id = nested.as_ref().and_then(|v| v["session_id"].as_str());
    Some(id.unwrap_or(user).to_string())
}

impl Proxy {
    pub fn new(
        config: Config,
        store: Arc<dyn KeyStore>,
        models: Vec<String>,
    ) -> Result<Arc<Self>, reqwest::Error> {
        let client = reqwest::Client::builder()
            .no_proxy()
            // 상류가 다른 곳으로 돌려도 키를 들고 따라가지 않는다.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(3600))
            .build()?;
        Ok(Arc::new(Proxy {
            config,
            pool: Shared::default(),
            client,
            models: RwLock::new(models),
            tokens: Mutex::new(HashSet::new()),
            wake: tokio::sync::Notify::new(),
            store,
            reloading: tokio::sync::Mutex::new(()),
        }))
    }

    /// 키체인을 다시 읽는다. 못 읽으면 지금 목록을 둔다.
    pub async fn reload(&self) {
        let _one = self.reloading.lock().await;
        let store = self.store.clone();
        match tauri::async_runtime::spawn_blocking(move || store.load()).await {
            Ok(Ok(found)) => lock(&self.pool).replace(found),
            Ok(Err(e)) => log_dw(&format!("glm keys: {e}")),
            Err(e) => log_dw(&format!("glm keys: {e}")),
        }
    }

    pub fn store(&self) -> Arc<dyn KeyStore> {
        self.store.clone()
    }

    /// 요청 모델이 고른 목록에 있으면 두고, 아니면 기본(첫째)으로 고정한다.
    fn pinned(&self, requested: &str) -> Option<String> {
        let models = self.models.read().unwrap_or_else(|e| e.into_inner());
        if models.iter().any(|m| m == requested) {
            return Some(requested.to_string());
        }
        models.first().cloned()
    }

    /// 과부하일 때 한 번 옮겨 갈 목록의 다음 모델.
    fn next_model(&self, current: &str) -> Option<String> {
        let models = self.models.read().unwrap_or_else(|e| e.into_inner());
        let at = models.iter().position(|m| m == current)?;
        let next = &models[(at + 1) % models.len()];
        (next != current).then(|| next.clone())
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let bearer = headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        let api_key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
        let tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        bearer.or(api_key).is_some_and(|t| tokens.contains(t))
    }

    pub async fn handle(&self, request: Request<Incoming>) -> Response<OutBody> {
        if !self.authorized(request.headers()) {
            return error(
                StatusCode::UNAUTHORIZED,
                "authentication_error",
                None,
                "unknown session token".into(),
            );
        }
        let (parts, body) = request.into_parts();
        let Ok(body) = Limited::new(body, MAX_REQUEST).collect().await else {
            return error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "invalid_request_error",
                None,
                "request too large".into(),
            );
        };
        let mut body = body.to_bytes();
        let mut json: Option<Value> = serde_json::from_slice(&body).ok();
        let sid = json.as_ref().and_then(session_id);
        let sid = sid.as_deref();
        let mut model = json
            .as_ref()
            .and_then(|v| v["model"].as_str())
            .map(str::to_string);
        let use_model = |json: &mut Option<Value>, body: &mut Bytes, name: &str| {
            if let Some(v) = json {
                v["model"] = name.into();
                *body = v.to_string().into();
            }
        };
        if let Some(requested) = model.clone() {
            if let Some(wanted) = self.pinned(&requested).filter(|w| *w != requested) {
                use_model(&mut json, &mut body, &wanted);
                model = Some(wanted);
            }
        }

        if lock(&self.pool).is_empty() {
            self.reload().await;
        }
        let path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
        let url = format!("{}{path}", self.config.upstream.trim_end_matches('/'));

        let started = now();
        let mut tried: HashSet<String> = HashSet::new();
        let mut retries = 0;
        let mut waited_1302 = false;
        let mut fell_back = false;
        let mut retry_key: Option<String> = None;
        // 모델만 바꿔 다시 보낼 때 그대로 쓰는 키.
        let mut held: Option<Lease> = None;
        let mut last: Option<(StatusCode, HeaderMap, Bytes)> = None;
        let mut rescanned = false;
        loop {
            let lease = held
                .take()
                .or_else(|| {
                    retry_key
                        .take()
                        .and_then(|a| Pool::reacquire(&self.pool, &a))
                })
                .or_else(|| Pool::choose(&self.pool, sid, &tried, now()));
            let Some(lease) = lease else {
                if !rescanned && last.is_none() {
                    rescanned = true;
                    self.reload().await;
                    continue;
                }
                let (empty, resting, soft) = {
                    let pool = lock(&self.pool);
                    (
                        pool.is_empty(),
                        pool.all_resting_until(now()),
                        pool.soft_wait(&tried, now()),
                    )
                };
                if empty {
                    return error(
                        StatusCode::UNAUTHORIZED,
                        "authentication_error",
                        None,
                        "no GLM key is registered".into(),
                    );
                }
                if let Some(until) = resting {
                    return quota_error(until);
                }
                if let Some((status, headers, data)) = last {
                    return reply(status, headers, full(data));
                }
                let Some(until) = soft else {
                    return quota_error(now() + self.config.soft_1302.as_secs_f64());
                };
                tokio::time::sleep(Duration::from_secs_f64((until - now()).max(0.0))).await;
                continue;
            };

            let mut headers = end_to_end(&parts.headers);
            let Ok(mut bearer) =
                hyper::header::HeaderValue::from_str(&format!("Bearer {}", lease.secret))
            else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    None,
                    "a GLM key has invalid characters".into(),
                );
            };
            bearer.set_sensitive(true);
            headers.insert(AUTHORIZATION, bearer);
            headers.insert(
                "accept-encoding",
                hyper::header::HeaderValue::from_static("identity"),
            );
            let sent = self
                .client
                .request(parts.method.clone(), &url)
                .headers(headers)
                .body(body.clone())
                .send()
                .await;
            let response = match sent {
                Ok(response) => Response::<reqwest::Body>::from(response),
                Err(e) => {
                    log_dw(&format!("glm {} upstream error: {e}", lease.alias));
                    return error(
                        StatusCode::BAD_GATEWAY,
                        "api_error",
                        None,
                        "GLM upstream is unreachable".into(),
                    );
                }
            };
            let (head, upstream) = response.into_parts();
            let headers = end_to_end(&head.headers);
            if !(head.status.is_client_error() || head.status.is_server_error()) {
                let body = Leased {
                    inner: upstream,
                    _lease: lease,
                };
                return reply(head.status, headers, body.boxed_unsync());
            }
            let Ok(data) = upstream.collect().await.map(|c| c.to_bytes()) else {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "api_error",
                    None,
                    "GLM upstream closed early".into(),
                );
            };
            last = Some((head.status, headers.clone(), data.clone()));
            match error_code(&data) {
                Some(code @ (1308 | 1310 | 1113)) => {
                    let until = parse_reset(&data, now());
                    lock(&self.pool).quota_exhausted(&lease.alias, sid, until);
                    log_dw(&format!(
                        "glm {} {code}: resting until {}",
                        lease.alias,
                        format_reset(until)
                    ));
                    tried.insert(lease.alias.clone());
                    self.wake.notify_one();
                }
                Some(1302) => {
                    let alias = lease.alias.clone();
                    drop(lease);
                    if retries < self.config.retries_1302 {
                        tokio::time::sleep(self.config.backoff_1302 * 2u32.pow(retries)).await;
                        retries += 1;
                        retry_key = Some(alias);
                        continue;
                    }
                    let waited = Duration::from_secs_f64((now() - started).max(0.0));
                    let alone = !lock(&self.pool).has_alternative(&alias, &tried, now());
                    if alone && !waited_1302 && waited < self.config.wait_1302 {
                        waited_1302 = true;
                        let step = self.config.backoff_1302 * 2u32.pow(self.config.retries_1302);
                        tokio::time::sleep(step.min(self.config.wait_1302 - waited)).await;
                        retry_key = Some(alias);
                        continue;
                    }
                    let until = now() + self.config.soft_1302.as_secs_f64();
                    let mut pool = lock(&self.pool);
                    pool.refused_1302(&alias);
                    pool.soft_rest(&alias, until);
                    log_dw(&format!("glm {alias} 1302: detour"));
                    tried.insert(alias);
                }
                Some(1305) if !fell_back => {
                    let Some(next) = model.as_deref().and_then(|m| self.next_model(m)) else {
                        return reply(head.status, headers, full(data));
                    };
                    log_dw(&format!(
                        "glm {} 1305: this request goes to {next}",
                        lease.alias
                    ));
                    use_model(&mut json, &mut body, &next);
                    model = Some(next);
                    fell_back = true;
                    held = Some(lease);
                }
                _ => return reply(head.status, headers, full(data)),
            }
        }
    }
}

/// 127.0.0.1의 빈 포트를 잡는다. 받기는 [`serve`]가 한다.
pub fn bind() -> std::io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

pub async fn serve(proxy: Arc<Proxy>, listener: TcpListener) {
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(e) => return log_dw(&format!("glm proxy listen failed: {e}")),
    };
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(e) => {
                log_dw(&format!("glm proxy accept failed: {e}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let proxy = proxy.clone();
        tokio::spawn(async move {
            let service = hyper::service::service_fn(move |request| {
                let proxy = proxy.clone();
                async move { Ok::<_, Infallible>(proxy.handle(request).await) }
            });
            let io = hyper_util::rt::TokioIo::new(stream);
            // 끊긴 연결은 흔하다(CLI가 턴을 멈춤).
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(io, service)
                .await;
        });
    }
}
