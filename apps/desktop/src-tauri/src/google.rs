//! 구글 문서·시트·슬라이드를 Office 형식으로 받아 열고, 다시 올린다.
//!
//! 권한은 `drive.file` 하나다: 사용자가 구글의 고르기 창에서 고른 파일과 앱이 만든 파일만 다룬다. 로그인과
//! 고르기는 시스템 브라우저에서 하고, 답은 이 컴퓨터의 임시 포트로 받는다(PKCE). 갱신 토큰은 키체인(Windows는
//! 자격 증명 관리자)에만 둔다. 우리 서버는 없다.

use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::log_dw;

const SERVICE: &str = if cfg!(feature = "drive") {
    "io.rchemist.doorwest.drive.google"
} else {
    "io.rchemist.doorwest.google"
};
const ACCOUNT: &str = "refresh";
const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// 브라우저에서 고르기를 마칠 때까지 기다리는 시간.
const WAIT: Duration = Duration::from_secs(10 * 60);
/// 구글이 한 번에 내보내 주는 크기가 10MB라 받는 쪽도 넉넉히 막는다.
const MAX_BYTES: usize = 64 * 1024 * 1024;
const FIELDS: &str = "id,name,mimeType,modifiedTime,capabilities(canEdit)";

/// (앱의 형식, 구글 형식, Office 형식)
const KINDS: [(&str, &str, &str); 3] = [
    (
        "docx",
        "application/vnd.google-apps.document",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.google-apps.spreadsheet",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "pptx",
        "application/vnd.google-apps.presentation",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
];

/// 화면에 넘기는 실패 코드. 자세한 까닭은 로그에만 적는다(토큰과 주소는 적지 않는다).
type Failure = &'static str;

fn failed(code: Failure, detail: impl std::fmt::Display) -> Failure {
    log_dw(&format!("google {code}: {detail}"));
    code
}

#[derive(Clone)]
struct Google {
    auth: String,
    token: String,
    api: String,
    client_id: String,
    client_secret: String,
}

impl Google {
    /// 등록한 앱의 값은 빌드할 때 환경 변수로 받는다. 없으면 이 기능이 보이지 않는다.
    fn new() -> Option<Google> {
        if cfg!(feature = "drive") {
            if let Ok(base) = std::env::var("DW_GOOGLE_URL") {
                return Some(Google::at(&base));
            }
        }
        Some(Google {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            api: "https://www.googleapis.com".into(),
            client_id: option_env!("DOORWEST_GOOGLE_CLIENT_ID")?.into(),
            client_secret: option_env!("DOORWEST_GOOGLE_CLIENT_SECRET")?.into(),
        })
    }

    /// 시험용 가짜 서버.
    fn at(base: &str) -> Google {
        Google {
            auth: format!("{base}/auth"),
            token: format!("{base}/token"),
            api: base.into(),
            client_id: "test-client".into(),
            client_secret: "test-secret".into(),
        }
    }
}

#[derive(Default)]
pub struct Session {
    access: Mutex<Option<(String, Instant)>>,
    cancel: Notify,
}

struct Tokens {
    access: String,
    until: Instant,
    refresh: Option<String>,
}

/// 구글에 있는 파일 하나. `stamp`는 마지막으로 바뀐 때로, 덮어쓰기 전에 그대로인지 본다.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    id: String,
    name: String,
    format: String,
    stamp: String,
    can_edit: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    file: Linked,
    b64: String,
}

fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form(pairs: &[(&str, &str)]) -> String {
    let parts: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={}", encoded(v))).collect();
    parts.join("&")
}

fn random() -> Result<String, Failure> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| failed("io", e))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn valid_id(id: &str) -> bool {
    (1..=200).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn http() -> Result<reqwest::Client, Failure> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| failed("network", e))
}

fn offline(e: reqwest::Error) -> Failure {
    failed("network", e.without_url())
}

/// 본문을 읽고, 실패한 답이면 구글이 적은 까닭을 코드로 바꾼다.
async fn body(mut reply: reqwest::Response) -> Result<Vec<u8>, Failure> {
    let status = reply.status();
    let mut bytes = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(offline)? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err(failed("too_large", "reply"));
        }
        bytes.extend_from_slice(&chunk);
    }
    if status.is_success() {
        return Ok(bytes);
    }
    let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let reason = value["error"]["errors"][0]["reason"]
        .as_str()
        .or(value["error"].as_str())
        .unwrap_or_default();
    let code = match (status.as_u16(), reason) {
        (_, "exportSizeLimitExceeded") => "too_large",
        (_, "storageQuotaExceeded") => "drive_full",
        (_, "invalid_grant") | (401, _) => "signed_out",
        (_, "rateLimitExceeded" | "userRateLimitExceeded") | (429, _) => "busy",
        (403, _) => "denied",
        (404, _) => "not_found",
        (500.., _) => "busy",
        _ => "refused",
    };
    Err(failed(code, format!("status={status} reason={reason}")))
}

async fn token(google: &Google, pairs: &[(&str, &str)]) -> Result<Tokens, Failure> {
    let mut all = vec![("client_id", google.client_id.as_str()), ("client_secret", google.client_secret.as_str())];
    all.extend_from_slice(pairs);
    let reply = http()?
        .post(&google.token)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form(&all))
        .send()
        .await
        .map_err(offline)?;
    let value: Value = serde_json::from_slice(&body(reply).await?).map_err(|e| failed("refused", e))?;
    let access = value["access_token"].as_str().ok_or_else(|| failed("refused", "no access token"))?;
    let seconds = value["expires_in"].as_u64().unwrap_or(0).saturating_sub(60);
    Ok(Tokens {
        access: access.into(),
        until: Instant::now() + Duration::from_secs(seconds),
        refresh: value["refresh_token"].as_str().map(str::to_string),
    })
}

const PAGE: &str = "<!doctype html><meta charset=utf-8><title>DoorWest</title>\
<body style=\"font:18px system-ui;margin:20vh auto;max-width:28em;text-align:center\">";

/// 브라우저가 돌아오기를 기다려 주소에 실린 값을 돌려준다. `state`가 다른 요청은 답으로 여기지 않는다.
async fn answer(listener: &TcpListener, state: &str) -> Result<Vec<(String, String)>, Failure> {
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| failed("io", e))?;
        let mut head = Vec::new();
        let read = async {
            let mut buffer = [0u8; 4096];
            while head.len() < 32 * 1024 && !head.windows(2).any(|w| w == b"\r\n") {
                match stream.read(&mut buffer).await {
                    Ok(n) if n > 0 => head.extend_from_slice(&buffer[..n]),
                    _ => break,
                }
            }
        };
        // 말없이 붙어 있는 연결이 답을 막지 않게 한다.
        let _ = tokio::time::timeout(Duration::from_secs(5), read).await;
        let line = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
        let query = line.strip_prefix("GET /?").and_then(|l| l.split(' ').next()).unwrap_or_default();
        let pairs: Vec<(String, String)> =
            query.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), decoded(v))).collect();
        let ours = pairs.iter().any(|(k, v)| k == "state" && v == state);
        let (status, text) = if ours {
            ("200 OK", crate::shell::l("도어웨스트로 돌아가세요. 이 창은 닫아도 됩니다.", "Go back to DoorWest. You can close this window."))
        } else {
            ("404 Not Found", "")
        };
        let page = format!("{PAGE}{text}");
        let reply = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
        if ours {
            return Ok(pairs);
        }
    }
}

/// 브라우저에서 로그인하고(`pick`이면 파일도 고르고) 토큰과 고른 파일의 id를 받는다.
async fn authorize(
    google: &Google,
    pick: bool,
    open: impl FnOnce(&str) -> Result<(), Failure>,
    cancelled: impl Future<Output = ()>,
) -> Result<(Tokens, Vec<String>), Failure> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| failed("io", e))?;
    let port = listener.local_addr().map_err(|e| failed("io", e))?.port();
    let redirect = format!("http://127.0.0.1:{port}");
    let (state, verifier) = (random()?, random()?);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut pairs = vec![
        ("client_id", google.client_id.as_str()),
        ("redirect_uri", &redirect),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("access_type", "offline"),
        ("prompt", "consent"),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ];
    let types = KINDS.map(|k| k.1).join(",");
    if pick {
        pairs.extend([("trigger_onepick", "true"), ("allow_multiple", "true"), ("mimetypes", &types)]);
    }
    open(&format!("{}?{}", google.auth, form(&pairs)))?;
    let pairs = tokio::select! {
        pairs = answer(&listener, &state) => pairs?,
        _ = cancelled => return Err("cancelled"),
        _ = tokio::time::sleep(WAIT) => return Err(failed("cancelled", "no answer from the browser")),
    };
    let value = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    if let Some(error) = value("error") {
        return Err(failed("cancelled", error));
    }
    let code = value("code").ok_or_else(|| failed("refused", "no code"))?;
    let picked = value("picked_file_ids").unwrap_or_default();
    let picked = picked.split(',').filter(|id| valid_id(id)).map(str::to_string).collect();
    let tokens = token(
        google,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
        ],
    )
    .await?;
    Ok((tokens, picked))
}

fn linked(value: &Value) -> Result<Linked, Failure> {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let kind = KINDS.iter().find(|k| value["mimeType"] == k.1).ok_or_else(|| failed("unsupported", &value["mimeType"]))?;
    Ok(Linked {
        id: text("id"),
        name: text("name"),
        format: kind.0.into(),
        stamp: text("modifiedTime"),
        can_edit: value["capabilities"]["canEdit"].as_bool().unwrap_or(false),
    })
}

async fn about(google: &Google, access: &str, id: &str) -> Result<Linked, Failure> {
    if !valid_id(id) {
        return Err(failed("not_found", "bad id"));
    }
    let url = format!("{}/drive/v3/files/{id}?supportsAllDrives=true&fields={}", google.api, encoded(FIELDS));
    let reply = http()?.get(url).bearer_auth(access).send().await.map_err(offline)?;
    linked(&serde_json::from_slice(&body(reply).await?).map_err(|e| failed("refused", e))?)
}

/// 파일을 Office 형식으로 받는다. 바뀐 때를 먼저 읽으므로, 받는 사이에 누가 고치면 덮어쓸 때 드러난다.
async fn fetch(google: &Google, access: &str, id: &str) -> Result<(Linked, Vec<u8>), Failure> {
    let file = about(google, access, id).await?;
    let office = KINDS.iter().find(|k| k.0 == file.format).map_or("", |k| k.2);
    let url = format!("{}/drive/v3/files/{id}/export?mimeType={}", google.api, encoded(office));
    let reply = http()?.get(url).bearer_auth(access).send().await.map_err(offline)?;
    Ok((file, body(reply).await?))
}

/// 올린다. `over`가 없으면 새 구글 문서를 만들고, 있으면 그 문서의 내용 전체를 바꾼다.
/// 연 뒤에 구글에서 바뀌었으면 쓰지 않고 `changed`로 돌려준다.
async fn upload(
    google: &Google,
    access: &str,
    name: &str,
    format: &str,
    over: Option<(&str, &str)>,
    bytes: Vec<u8>,
) -> Result<Linked, Failure> {
    let kind = KINDS.iter().find(|k| k.0 == format).ok_or_else(|| failed("unsupported", format))?;
    let query = format!("uploadType=resumable&supportsAllDrives=true&fields={}", encoded(FIELDS));
    let (request, metadata) = match over {
        Some((id, stamp)) => {
            let now = about(google, access, id).await?;
            if now.format != format {
                return Err(failed("unsupported", "another kind of file"));
            }
            if now.stamp != stamp {
                return Err(failed("changed", "edited since it was opened"));
            }
            (http()?.patch(format!("{}/upload/drive/v3/files/{id}?{query}", google.api)), json!({}))
        }
        None => (
            http()?.post(format!("{}/upload/drive/v3/files?{query}", google.api)),
            json!({ "name": name, "mimeType": kind.1 }),
        ),
    };
    let reply = request
        .bearer_auth(access)
        .header("content-type", "application/json; charset=UTF-8")
        .header("x-upload-content-type", kind.2)
        .header("x-upload-content-length", bytes.len())
        .body(metadata.to_string())
        .send()
        .await
        .map_err(offline)?;
    let place = reply.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
    body(reply).await?;
    let place = place.ok_or_else(|| failed("refused", "no upload address"))?;
    let reply = http()?.put(place).header("content-type", kind.2).body(bytes).send().await.map_err(offline)?;
    let file = linked(&serde_json::from_slice(&body(reply).await?).map_err(|e| failed("refused", e))?)?;
    Ok(if over.is_none() { settled(google, access, file).await } else { file })
}

/// 새로 만든 문서는 구글이 몇 초 뒤에 바뀐 때를 한 번 더 고친다(실측 3초쯤). 그때를 기다려 기억하지 않으면
/// 다음에 덮어쓸 때 남이 고친 것으로 보인다. 끝내 바뀌지 않으면 처음 받은 때를 쓴다.
async fn settled(google: &Google, access: &str, file: Linked) -> Linked {
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if let Ok(now) = about(google, access, &file.id).await {
            if now.stamp != file.stamp {
                return now;
            }
        }
    }
    file
}

/// 갱신 토큰을 두는 곳.
#[cfg(any(target_os = "macos", windows))]
mod kept {
    use crate::glm::{KeyStore, Keychain};

    fn store() -> Keychain {
        Keychain { service: super::SERVICE.into() }
    }

    pub fn get() -> Result<Option<String>, String> {
        Ok(store().load()?.into_iter().find(|(a, _)| a == super::ACCOUNT).map(|(_, token)| token))
    }

    pub fn put(token: &str) -> Result<(), String> {
        store().put(super::ACCOUNT, token)
    }

    pub fn remove() -> Result<(), String> {
        store().remove(super::ACCOUNT)
    }
}

/// 이 OS에는 토큰을 둘 곳이 없다.
#[cfg(not(any(target_os = "macos", windows)))]
mod kept {
    pub fn get() -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn put(_token: &str) -> Result<(), String> {
        Err("unsupported".into())
    }

    pub fn remove() -> Result<(), String> {
        Ok(())
    }
}

/// 지금 쓸 접근 토큰. 없거나 끝났으면 보관한 갱신 토큰으로 새로 받는다.
async fn access(app: &AppHandle, google: &Google) -> Result<String, Failure> {
    let session = app.state::<Session>();
    if let Some((token, until)) = session.access.lock().unwrap().as_ref() {
        if Instant::now() < *until {
            return Ok(token.clone());
        }
    }
    let refresh = kept::get().map_err(|e| failed("io", e))?.ok_or("signed_out")?;
    let tokens = token(google, &[("grant_type", "refresh_token"), ("refresh_token", &refresh)]).await?;
    Ok(keep(app, tokens))
}

fn keep(app: &AppHandle, tokens: Tokens) -> String {
    if let Some(refresh) = &tokens.refresh {
        // 보관하지 못해도 이번 실행 동안은 쓴다. 다음에 다시 로그인하면 된다.
        if let Err(e) = kept::put(refresh) {
            log_dw(&format!("google keep failed: {e}"));
        }
    }
    *app.state::<Session>().access.lock().unwrap() = Some((tokens.access.clone(), tokens.until));
    tokens.access
}

fn google() -> Result<Google, Failure> {
    Google::new().ok_or("unsupported")
}

/// 이 빌드가 구글 연동을 할 수 있는지(등록한 앱의 값이 들었는지).
#[tauri::command]
pub fn google_ready() -> bool {
    Google::new().is_some()
}

/// 브라우저에서 로그인한다. `pick`이면 파일도 고르게 하고 고른 파일의 id를 돌려준다.
#[tauri::command]
pub async fn google_sign_in(app: AppHandle, pick: bool) -> Result<Vec<String>, Failure> {
    let session = app.state::<Session>();
    let open = |url: &str| {
        // 시험용 앱은 화면에 브라우저를 띄우지 않고 가짜 구글의 답을 직접 따라간다.
        if cfg!(feature = "drive") && std::env::var_os("DW_GOOGLE_URL").is_some() {
            let url = url.to_string();
            tauri::async_runtime::spawn(async move { reqwest::get(url).await.map(drop) });
            return Ok(());
        }
        crate::home::open_url(url).map_err(|_| failed("io", "browser"))
    };
    let (tokens, picked) = authorize(&google()?, pick, open, session.cancel.notified()).await?;
    keep(&app, tokens);
    Ok(picked)
}

/// 브라우저를 기다리는 것을 그만둔다.
#[tauri::command]
pub fn google_cancel(app: AppHandle) {
    app.state::<Session>().cancel.notify_waiters();
}

#[tauri::command]
pub async fn google_fetch(app: AppHandle, id: String) -> Result<Fetched, Failure> {
    let google = google()?;
    let access = access(&app, &google).await?;
    let (file, bytes) = fetch(&google, &access, &id).await?;
    Ok(Fetched { file, b64: STANDARD.encode(bytes) })
}

/// 올린다. `id`와 `stamp`를 주면 그 문서에 덮어쓰고, 없으면 새로 만든다.
#[tauri::command]
pub async fn google_upload(
    app: AppHandle,
    name: String,
    format: String,
    id: Option<String>,
    stamp: Option<String>,
    b64: String,
) -> Result<Linked, Failure> {
    let google = google()?;
    let bytes = STANDARD.decode(b64).map_err(|e| failed("io", e))?;
    let over = match (&id, &stamp) {
        (Some(id), Some(stamp)) => Some((id.as_str(), stamp.as_str())),
        (None, None) => None,
        _ => return Err(failed("refused", "id without stamp")),
    };
    let access = access(&app, &google).await?;
    upload(&google, &access, &name, &format, over, bytes).await
}

/// 이 컴퓨터에 둔 로그인을 지운다. 지울 로그인이 있었는지를 돌려준다.
#[tauri::command]
pub fn google_sign_out(app: AppHandle) -> Result<bool, Failure> {
    let held = app.state::<Session>().access.lock().unwrap().take().is_some();
    let stored = kept::get().map_err(|e| failed("io", e))?.is_some();
    kept::remove().map_err(|e| failed("io", e))?;
    Ok(held || stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::Arc;

    /// 구글을 흉내 내는 서버: 문서 하나를 들고 있고, 받은 요청을 적어 둔다.
    struct Fake {
        base: String,
        seen: Arc<Mutex<Vec<String>>>,
        file: Arc<Mutex<(String, Vec<u8>)>>,
    }

    fn fake() -> Fake {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let file = Arc::new(Mutex::new(("t1".to_string(), b"PK-first".to_vec())));
        let (log, held, address) = (seen.clone(), file.clone(), base.clone());
        std::thread::spawn(move || {
            let mut creating = false;
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let (mut length, mut bearer) = (0, String::new());
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let lower = header.to_ascii_lowercase();
                    if let Some(n) = lower.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if lower.starts_with("authorization:") {
                        bearer = header.trim().rsplit(' ').next().unwrap().into();
                    }
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                let line = line.trim_end().trim_end_matches(" HTTP/1.1").to_string();
                log.lock().unwrap().push(format!("{line} | {}", String::from_utf8_lossy(&sent)));
                let about = |stamp: &str| {
                    json!({ "id": "doc_1", "name": "매출 보고", "mimeType": KINDS[0].1, "modifiedTime": stamp,
                            "capabilities": { "canEdit": true } })
                    .to_string()
                    .into_bytes()
                };
                let (mut status, mut extra) = ("200 OK", String::new());
                let reply = if line.starts_with("POST /token") {
                    br#"{"access_token":"good","expires_in":3600,"refresh_token":"again"}"#.to_vec()
                } else if line.starts_with("PUT /session") {
                    // 새로 만든 문서는 답을 준 뒤에 바뀐 때가 한 번 더 바뀐다.
                    *held.lock().unwrap() = (if creating { "t2b" } else { "t2" }.into(), sent);
                    about("t2")
                } else if bearer != "good" {
                    status = "401 Unauthorized";
                    b"{}".to_vec()
                } else if line.contains("/upload/") {
                    creating = line.starts_with("POST");
                    extra = format!("location: {address}/session\r\n");
                    Vec::new()
                } else if line.contains("huge") {
                    status = "403 Forbidden";
                    br#"{"error":{"errors":[{"reason":"exportSizeLimitExceeded"}]}}"#.to_vec()
                } else if line.contains("/export") {
                    held.lock().unwrap().1.clone()
                } else {
                    about(&held.lock().unwrap().0)
                };
                let head = format!("HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n", reply.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&reply).unwrap();
            }
        });
        Fake { base, seen, file }
    }

    fn parameter(url: &str, key: &str) -> String {
        let query = url.split_once('?').unwrap().1;
        query.split('&').find_map(|p| p.strip_prefix(&format!("{key}="))).map(decoded).unwrap_or_default()
    }

    /// 브라우저가 앱으로 돌아오는 요청.
    fn come_back(url: &str, query: String) {
        let address = parameter(url, "redirect_uri").replace("http://", "");
        std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            write!(stream, "GET /?{query} HTTP/1.1\r\nhost: x\r\n\r\n").unwrap();
            let _ = stream.read_to_end(&mut Vec::new());
        });
    }

    #[tokio::test]
    async fn picking_returns_the_files_and_proves_who_asked() {
        let fake = fake();
        let google = Google::at(&fake.base);
        let mut asked = String::new();
        let open = |url: &str| {
            asked = url.to_string();
            // 남이 보낸 요청은 지나가고, 우리 state를 단 것만 답이 된다.
            come_back(url, "state=wrong&code=stolen".into());
            let state = parameter(url, "state");
            let url = url.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                come_back(&url, format!("state={state}&code=c%2F1&picked_file_ids=doc_1,doc-2,../x"));
            });
            Ok(())
        };
        let (tokens, picked) = authorize(&google, true, open, std::future::pending()).await.unwrap();
        assert_eq!(picked, ["doc_1", "doc-2"]);
        assert_eq!((tokens.access.as_str(), tokens.refresh.as_deref()), ("good", Some("again")));
        assert_eq!(parameter(&asked, "scope"), SCOPE);
        assert_eq!(parameter(&asked, "trigger_onepick"), "true");
        let sent = format!("?{}", fake.seen.lock().unwrap()[0].split(" | ").nth(1).unwrap());
        assert_eq!(parameter(&sent, "code"), "c/1");
        let proof = URL_SAFE_NO_PAD.encode(Sha256::digest(parameter(&sent, "code_verifier").as_bytes()));
        assert_eq!(proof, parameter(&asked, "code_challenge"));
    }

    #[tokio::test]
    async fn refusing_or_cancelling_ends_the_wait() {
        let google = Google::at("http://127.0.0.1:9");
        let refuse = |url: &str| {
            come_back(url, format!("state={}&error=access_denied", parameter(url, "state")));
            Ok(())
        };
        let refused = authorize(&google, true, refuse, std::future::pending()).await;
        assert_eq!(refused.err(), Some("cancelled"));
        let stopped = authorize(&google, true, |_| Ok(()), async {}).await;
        assert_eq!(stopped.err(), Some("cancelled"));
    }

    #[tokio::test]
    async fn a_file_goes_out_and_back() {
        let fake = fake();
        let google = Google::at(&fake.base);
        let (file, bytes) = fetch(&google, "good", "doc_1").await.unwrap();
        assert_eq!((file.format.as_str(), file.stamp.as_str(), bytes.as_slice()), ("docx", "t1", &b"PK-first"[..]));
        let new = upload(&google, "good", "새 보고", "docx", None, b"PK-new".to_vec()).await.unwrap();
        assert_eq!(new.stamp, "t2b");
        assert_eq!(fake.file.lock().unwrap().1, b"PK-new");
        upload(&google, "good", "", "docx", Some((&new.id, &new.stamp)), b"PK-again".to_vec()).await.unwrap();
        assert!(fake.seen.lock().unwrap().iter().any(|s| s.starts_with("POST /upload/") && s.contains("새 보고") && s.contains(KINDS[0].1)));
    }

    #[tokio::test]
    async fn someone_elses_edit_is_never_overwritten() {
        let fake = fake();
        let google = Google::at(&fake.base);
        let (file, _) = fetch(&google, "good", "doc_1").await.unwrap();
        fake.file.lock().unwrap().0 = "t1b".into();
        let refused = upload(&google, "good", "", "docx", Some((&file.id, &file.stamp)), b"PK-mine".to_vec()).await;
        assert_eq!(refused.err(), Some("changed"));
        assert_eq!(fake.file.lock().unwrap().1, b"PK-first");
        let done = upload(&google, "good", "", "docx", Some((&file.id, "t1b")), b"PK-mine".to_vec()).await.unwrap();
        assert_eq!((done.stamp.as_str(), fake.file.lock().unwrap().1.as_slice()), ("t2", &b"PK-mine"[..]));
    }

    #[tokio::test]
    async fn failures_say_what_to_do() {
        let fake = fake();
        let google = Google::at(&fake.base);
        assert_eq!(about(&google, "old", "doc_1").await.err(), Some("signed_out"));
        assert_eq!(about(&google, "good", "huge").await.err(), Some("too_large"));
        assert_eq!(about(&google, "good", "../secret").await.err(), Some("not_found"));
        assert_eq!(about(&Google::at("http://127.0.0.1:9"), "good", "doc_1").await.err(), Some("network"));
    }
}
