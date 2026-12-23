//! AI 연결의 네이티브 층 — iOS에서는 이 파일이 전부다.
//!
//! 순수 로직(주소 정규화·요청 본문 만들기·답 파싱·오류 분류)은 플랫폼과 상관 없는
//! 함수로 여기 두어 macOS 호스트에서도 `cargo test --lib`로 시험한다. 플랫폼 일
//! (Keychain 저장, ureq HTTP)은 `imp`(cfg iOS) 안에만 있다. Android는 웹 화면의
//! DoorWestAi 다리(AiBridge.kt)가 같은 규칙을 Kotlin으로 옮겨 쓴다.
//!
//! 키는 저장할 때 한 번 넘어오고 다시
//! JS로 나가지 않는다(ai_config는 hasKey만). 대화·모델 목록 요청은 저장된 base로만
//! 간다. 로그에 키·본문을 남기지 않는다(글자 수·상태 코드만).

#![allow(dead_code)] // Android·호스트 빌드에서는 imp만 빠져 순수 함수 몫이 안 쓰인다.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

/// anthropic 형식이 요구하는 버전 헤더 값.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// 모델 목록 경로. 둘 형식 모두 `GET {base}/models`다.
pub const MODELS_PATH: &str = "/models";
/// 답 본문 한도(10MB). 정상 답을 훨씬 넘는다 — 제공자가 이상한 것을 돌려주면 잘라 낸다.
const MAX_BODY: u64 = 10 * 1024 * 1024;
/// 첨부 PDF 한도(20MB). 넘으면 올리지 않고 file_too_big 오류다.
pub const MAX_ATTACH_BYTES: u64 = 20 * 1024 * 1024;
/// 첨부 호출의 읽기 타임아웃(초). 파일이 붙으면 답이 늦어지므로 120초로 둔다.
const READ_TIMEOUT_ATTACH_SECS: u64 = 120;
/// 오류 분류에 쓰는 오류 답 읽기 한도(64KB). 분류에만 쓰고 로그에는 남기지 않는다.
const MAX_ERR_BODY: u64 = 64 * 1024;

// ── 오류(error.kind) ──────────────────────────────────────

/// `error` 객체. `http`만 상태 코드를 동봉한다. 본문·주소·키는 담지 않는다.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AiError {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

impl AiError {
    /// 저장 묶음이 없거나 허용 안 되는 주소·형식·인수일 때.
    pub fn config() -> Self {
        Self { kind: "config", status: None }
    }
    /// 연결 실패·시간 초과.
    pub fn network() -> Self {
        Self { kind: "network", status: None }
    }
    /// 그 밖의 HTTP 오류(status 포함).
    pub fn http(status: u16) -> Self {
        Self { kind: "http", status: Some(status) }
    }
    /// 모델·제공자가 파일을 받지 못할 때(첨부 호출에서만 낸다).
    pub fn file_unsupported() -> Self {
        Self { kind: "file_unsupported", status: None }
    }
    /// 첨부 파일이 너무 클 때. 보낸 쪽 한도 초과도, 제공자의 413·"too large"도 여기다.
    pub fn file_too_big() -> Self {
        Self { kind: "file_too_big", status: None }
    }
    /// 상태 코드를 종류로 분류한다: 401·403 auth, 429 rate, 그 밖 http.
    pub fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => Self { kind: "auth", status: None },
            429 => Self { kind: "rate", status: None },
            _ => Self::http(status),
        }
    }
}

// ── 웹에 돌려줄 결과 봉투(Android 콜백 JSON과 바이트까지 같은 모양) ──

#[derive(Serialize, Debug)]
pub struct AiBoolOutcome {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AiError>,
}

impl AiBoolOutcome {
    pub fn ok() -> Self {
        Self { ok: true, error: None }
    }
    pub fn err(e: AiError) -> Self {
        Self { ok: false, error: Some(e) }
    }
}

#[derive(Serialize, Debug)]
pub struct AiConfigOutcome {
    pub ok: bool,
    pub config: Option<AiConfigView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AiError>,
}

#[derive(Serialize, Debug)]
pub struct AiModelsOutcome {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AiError>,
}

#[derive(Serialize, Debug)]
pub struct AiChatOutcome {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AiError>,
}

/// `ai_config`가 돌려주는 연결 상태. 키는 hasKey 한 조각뿐이다.
#[derive(Serialize, Debug)]
pub struct AiConfigView {
    pub provider: String,
    pub format: String,
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    pub model: String,
    #[serde(rename = "hasKey")]
    pub has_key: bool,
}

/// 대화 메시지 한 조각. role은 `user`·`assistant`만 받는다.
#[derive(Deserialize, Debug, Clone)]
pub struct AiMessage {
    pub role: String,
    pub content: String,
}

/// 파일 첨부 한 조각. 웹은 앱 저장소 안의 PDF 경로만 넘기고 바이트는
/// 네이티브가 직접 읽는다(JS 다리로 base64를 넘기지 않는다).
#[derive(Deserialize, Debug, Clone)]
pub struct AiAttachment {
    pub path: String,
    pub name: String,
}

/// 첨부 호출의 HTTP 오류를 종류로 나눈다. 첨부 호출에서만 쓴다 — 첨부 없는
/// 호출의 400은 그대로 http다.
/// - 413, 또는 본문에 "too large"·"too many pages"가 있으면 file_too_big.
/// - 400·415·422이면서 본문이 파일·문서·PDF·이미지·multimodal·content type·unsupported를
///   말하면 file_unsupported(모델·제공자가 파일을 받지 못한다).
/// - 그 밖은 from_status 그대로.
pub fn classify_file_error(status: u16, err_body: &str) -> AiError {
    if status == 413 {
        return AiError::file_too_big();
    }
    let lower = err_body.to_lowercase();
    if lower.contains("too large") || lower.contains("too many pages") {
        return AiError::file_too_big();
    }
    if matches!(status, 400 | 415 | 422) {
        let file_word = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| matches!(w, "file" | "document" | "pdf" | "image" | "multimodal" | "unsupported"));
        if file_word || lower.contains("content type") || lower.contains("content-type") {
            return AiError::file_unsupported();
        }
    }
    AiError::from_status(status)
}

/// 사용자가 적은 base를 저장 모양으로 정규화한다. scheme은 https만이고(평문 http는
/// 받지 않는다), userinfo·query·fragment는 받지 않는다. 끝 슬래시는 정리한다.
/// 어느 쪽이든 어긋나면 config 오류다.
pub fn normalize_base(raw: &str) -> Result<String, AiError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(AiError::config());
    }
    let url = Url::parse(s).map_err(|_| AiError::config())?;
    if url.scheme() != "https" {
        return Err(AiError::config());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(AiError::config());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(AiError::config());
    }
    let mut out = url.to_string();
    while out.ends_with('/') {
        out.pop();
    }
    Ok(out)
}

// ── 요청 만들기·답 파싱 ─────────────────────────────────

/// 형식별 요청 경로. base 뒤에 그대로 붙인다.
pub fn chat_path(format: &str) -> Result<&'static str, AiError> {
    match format {
        "openai" => Ok("/chat/completions"),
        "anthropic" => Ok("/messages"),
        _ => Err(AiError::config()),
    }
}

/// 형식별 인증·버전 헤더. 키가 비면 인증 헤더를 아예 뺀다(내 컴퓨터 모델).
pub fn auth_headers(format: &str, key: &str) -> Vec<(&'static str, String)> {
    match format {
        "anthropic" => {
            let mut h = vec![("anthropic-version", ANTHROPIC_VERSION.to_string())];
            if !key.is_empty() {
                h.push(("x-api-key", key.to_string()));
            }
            h
        }
        _ => {
            if key.is_empty() {
                Vec::new()
            } else {
                vec![("Authorization", format!("Bearer {key}"))]
            }
        }
    }
}

fn validate_messages(messages: &[AiMessage]) -> Result<(), AiError> {
    if messages.is_empty() {
        return Err(AiError::config());
    }
    for m in messages {
        if m.role != "user" && m.role != "assistant" {
            return Err(AiError::config());
        }
    }
    Ok(())
}

/// 형식별로 대화 본문을 만든다. system은 openai는 맨 앞 role:"system" 메시지로,
/// anthropic은 본문 맨 위 system 필드로 옮겨 담는다. 빈 system은 아예 뺀다.
pub fn build_chat_body(
    format: &str,
    model: &str,
    system: Option<&str>,
    messages: &[AiMessage],
    max_tokens: u32,
) -> Result<String, AiError> {
    let model = model.trim();
    if !matches!(format, "openai" | "anthropic") || model.is_empty() {
        return Err(AiError::config());
    }
    validate_messages(messages)?;
    let system = system.map(str::trim).filter(|s| !s.is_empty());
    let pairs: Vec<Value> = messages
        .iter()
        .map(|m| json!({ "role": m.role, "content": m.content }))
        .collect();
    Ok(match format {
        "openai" => {
            let mut msgs = Vec::with_capacity(pairs.len() + 1);
            if let Some(sys) = system {
                msgs.push(json!({ "role": "system", "content": sys }));
            }
            msgs.extend(pairs);
            json!({ "model": model, "messages": msgs, "max_tokens": max_tokens }).to_string()
        }
        _ => {
            let mut body = json!({ "model": model, "max_tokens": max_tokens, "messages": pairs });
            if let Some(sys) = system {
                body["system"] = json!(sys);
            }
            body.to_string()
        }
    })
}

/// 첨부 경로가 앱 저장소 안을 가리키는지 본다. 바깥·없는 길·폴더는
/// config 오류다. 이름은 PDF만 받는다(가짜 다리가 관대한 탓에 진짜 검사를 놓친
/// 예전 실수를 되풀이하지 않게 여기·Android·가짜가 같은 규칙이다).
fn check_attachment_path(root: &std::path::Path, att: &AiAttachment) -> Result<std::path::PathBuf, AiError> {
    if att.path.trim().is_empty() || att.name.trim().is_empty() {
        return Err(AiError::config());
    }
    if !att.name.trim().to_lowercase().ends_with(".pdf") || !att.path.trim().to_lowercase().ends_with(".pdf") {
        return Err(AiError::config());
    }
    let root = root.canonicalize().map_err(|_| AiError::config())?;
    let file = std::path::Path::new(att.path.trim())
        .canonicalize()
        .map_err(|_| AiError::config())?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(AiError::config());
    }
    Ok(file)
}

/// 첨부 PDF를 읽어 (보낼 파일 이름, base64)으로 돌려준다. 20MB 넘으면 올리지 않고
/// file_too_big 오류다. 키·바이트는 로그에 남기지 않는다(크기만).
pub fn read_attachment(att: &AiAttachment) -> Result<(String, String), AiError> {
    read_attachment_in(crate::files_dir(), att)
}

/// 시험용: 저장소 뿌리를 지정해 첨부 PDF를 읽는다. 규칙은 read_attachment과 같다.
pub fn read_attachment_in(root: &std::path::Path, att: &AiAttachment) -> Result<(String, String), AiError> {
    let file = check_attachment_path(root, att)?;
    let len = file.metadata().map_err(|_| AiError::config())?.len();
    if len > MAX_ATTACH_BYTES {
        crate::log_s0(&format!("ai attach too big bytes={len}"));
        return Err(AiError::file_too_big());
    }
    let bytes = std::fs::read(&file).map_err(|_| AiError::config())?;
    if bytes.len() as u64 > MAX_ATTACH_BYTES {
        crate::log_s0(&format!("ai attach too big bytes={}", bytes.len()));
        return Err(AiError::file_too_big());
    }
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let shown = std::path::Path::new(att.name.trim())
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .ok_or_else(AiError::config)?;
    crate::log_s0(&format!("ai attach bytes={len}"));
    Ok((shown, b64))
}

/// 형식별로 첨부 딸린 대화 본문을 만든다. 첨부는 마지막 사용자 메시지에 붙는다:
/// - anthropic: content=[{type:"document", source:{type:"base64", media_type:"application/pdf", data}}, {type:"text", text}]
/// - openai: content=[{type:"file", file:{filename, file_data:"data:application/pdf;base64,..."}}, {type:"text", text}]
pub fn build_chat_body_with_file(
    format: &str,
    model: &str,
    system: Option<&str>,
    messages: &[AiMessage],
    max_tokens: u32,
    filename: &str,
    b64: &str,
) -> Result<String, AiError> {
    let model = model.trim();
    if !matches!(format, "openai" | "anthropic") || model.is_empty() {
        return Err(AiError::config());
    }
    validate_messages(messages)?;
    if filename.trim().is_empty() || b64.is_empty() {
        return Err(AiError::config());
    }
    let last_user = messages
        .iter()
        .rposition(|m| m.role == "user")
        .ok_or_else(AiError::config)?;
    let system = system.map(str::trim).filter(|s| !s.is_empty());
    let file_block = if format == "anthropic" {
        json!({ "type": "document", "source": { "type": "base64", "media_type": "application/pdf", "data": b64 } })
    } else {
        json!({ "type": "file", "file": { "filename": filename, "file_data": format!("data:application/pdf;base64,{b64}") } })
    };
    let pairs: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if i == last_user {
                json!({ "role": m.role, "content": [file_block.clone(), json!({ "type": "text", "text": m.content })] })
            } else {
                json!({ "role": m.role, "content": m.content })
            }
        })
        .collect();
    Ok(match format {
        "openai" => {
            let mut msgs = Vec::with_capacity(pairs.len() + 1);
            if let Some(sys) = system {
                msgs.push(json!({ "role": "system", "content": sys }));
            }
            msgs.extend(pairs);
            json!({ "model": model, "messages": msgs, "max_tokens": max_tokens }).to_string()
        }
        _ => {
            let mut body = json!({ "model": model, "max_tokens": max_tokens, "messages": pairs });
            if let Some(sys) = system {
                body["system"] = json!(sys);
            }
            body.to_string()
        }
    })
}

/// 2xx 대화 답을 화면 글로 바꾼다: openai는 choices[0].message.content,
/// anthropic은 content[] 중 type:"text" 블록의 text를 이어 붙인다.
/// 모양이 어긋나면 http 오류(상태 코드 동봉)다.
pub fn parse_chat(format: &str, body: &str, status: u16) -> Result<String, AiError> {
    let v: Value = serde_json::from_str(body).map_err(|_| AiError::http(status))?;
    match format {
        "openai" => {
            let choice = v
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .ok_or_else(|| AiError::http(status))?;
            match choice.get("message").and_then(|m| m.get("content")) {
                Some(Value::String(s)) => Ok(s.clone()),
                Some(Value::Null) => Ok(String::new()),
                _ => Err(AiError::http(status)),
            }
        }
        "anthropic" => {
            let blocks = v
                .get("content")
                .and_then(Value::as_array)
                .ok_or_else(|| AiError::http(status))?;
            let mut text = String::new();
            for b in blocks {
                if b.get("type").and_then(Value::as_str) == Some("text") {
                    match b.get("text").and_then(Value::as_str) {
                        Some(t) => text.push_str(t),
                        None => return Err(AiError::http(status)),
                    }
                }
            }
            Ok(text)
        }
        _ => Err(AiError::config()),
    }
}

/// `GET {base}/models`의 답에서 모델 id를 뽑는다. 둘 형식 모두 data[].id다.
/// id가 문자열이 아닌 항목은 걸러 내고 순서는 그대로 둔다.
pub fn parse_models(body: &str, status: u16) -> Result<Vec<String>, AiError> {
    let v: Value = serde_json::from_str(body).map_err(|_| AiError::http(status))?;
    let data = v
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::http(status))?;
    Ok(data
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
        .collect())
}

// ── iOS 명령 본체(lib.rs의 ai_* 명령이 부른다) ───────────────

/// 저장 묶음. 주소·형식·모델·키를 한 묶음으로 네이티브 저장소에 둔다. JS로는 나가지 않는다.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct StoredBundle {
    provider: String,
    format: String,
    base_url: String,
    model: String,
    key: String,
}

/// ai_save. `key`가 None이거나 빈 문자열이면 기존 키를 유지한다.
pub async fn save(provider: &str, format: &str, base_url: &str, model: &str, key: Option<&str>) -> AiBoolOutcome {
    let provider = provider.trim();
    let model = model.trim();
    // 모델은 비어도 저장한다: [연결 확인]은 주소·키만 먼저 저장해 모델 목록을 받고,
    // 고른 모델은 그다음 저장에서 채운다. 빈 모델로 대화하면 ai_chat이 config 오류를 낸다.
    if provider.is_empty() {
        return AiBoolOutcome::err(AiError::config());
    }
    let base = match normalize_base(base_url) {
        Ok(b) => b,
        Err(e) => return AiBoolOutcome::err(e),
    };
    if !matches!(format, "openai" | "anthropic") {
        return AiBoolOutcome::err(AiError::config());
    }
    let new_key = key.map(str::trim).unwrap_or("").to_string();
    #[cfg(target_os = "ios")]
    {
        let bundle = StoredBundle {
            provider: provider.to_string(),
            format: format.to_string(),
            base_url: base.clone(),
            model: model.to_string(),
            key: new_key.clone(),
        };
        // 키 유지(빈 key)면 저장된 키를 그대로 이어 쓴다.
        let done = if new_key.is_empty() {
            tauri::async_runtime::spawn_blocking(move || imp::update_keep_key(bundle)).await
        } else {
            tauri::async_runtime::spawn_blocking(move || imp::store_bundle(bundle)).await
        };
        return match done {
            Ok(Ok(())) => {
                crate::log_s0(&format!("ai saved base_len={} model_len={} key={}", base.len(), model.len(), !new_key.is_empty()));
                AiBoolOutcome::ok()
            }
            Ok(Err(e)) => {
                crate::log_s0(&format!("ai save failed: {e}"));
                AiBoolOutcome::err(AiError::config())
            }
            Err(e) => {
                crate::log_s0(&format!("ai save join failed: {e}"));
                AiBoolOutcome::err(AiError::config())
            }
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        // Android는 웹 화면의 DoorWestAi 다리(AiBridge.kt)를 쓴다.
        let _ = (provider, format, model, base, new_key);
        AiBoolOutcome::err(AiError::config())
    }
}

/// ai_config. 저장된 게 없으면 config가 null이다. 읽기 실패도 null로 본다 —
/// 화면이 "연결 안 됨"으로 보이는 쪽이 잘못된 연결을 쓰게 하는 것보다 낫다.
pub async fn config() -> AiConfigOutcome {
    #[cfg(target_os = "ios")]
    {
        let got = tauri::async_runtime::spawn_blocking(imp::load_bundle).await;
        return match got {
            Ok(Ok(Some(b))) => AiConfigOutcome {
                ok: true,
                config: Some(AiConfigView {
                    provider: b.provider,
                    format: b.format,
                    base_url: b.base_url,
                    model: b.model,
                    has_key: !b.key.is_empty(),
                }),
                error: None,
            },
            _ => AiConfigOutcome { ok: true, config: None, error: None },
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        AiConfigOutcome { ok: true, config: None, error: None }
    }
}

/// ai_clear. 저장 묶음을 지운다.
pub async fn clear() -> AiBoolOutcome {
    #[cfg(target_os = "ios")]
    {
        let got = tauri::async_runtime::spawn_blocking(imp::clear_bundle).await;
        return match got {
            Ok(Ok(())) => AiBoolOutcome::ok(),
            _ => AiBoolOutcome::err(AiError::config()),
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        AiBoolOutcome::err(AiError::config())
    }
}

/// 저장 없이 시험할 모델 목록 요청을 만든다(순수 함수, 네트워크 없음): 주소는 https만, 형식은 둘 중 하나.
/// 돌려주는 것은 (주소, 인증 헤더)다. 키는 비어도 된다(키가 필요 없는 내 컴퓨터 모델).
pub fn build_models_request(format: &str, base_url: &str, key: &str) -> Result<(String, Vec<(&'static str, String)>), AiError> {
    if !matches!(format, "openai" | "anthropic") {
        return Err(AiError::config());
    }
    let base = normalize_base(base_url)?;
    Ok((format!("{base}{MODELS_PATH}"), auth_headers(format, key.trim())))
}

/// ai_models_test. 화면이 준 {format, baseUrl, key}로만 모델 목록을 받는다. 저장된 묶음·키체인은 읽지도 쓰지도 않는다.
pub async fn models_test(format: &str, base_url: &str, key: &str) -> AiModelsOutcome {
    let (url, _) = match build_models_request(format, base_url, key) {
        Ok(v) => v,
        Err(e) => return AiModelsOutcome { ok: false, models: None, error: Some(e) },
    };
    #[cfg(target_os = "ios")]
    {
        let (format, key) = (format.to_string(), key.trim().to_string());
        let got = tauri::async_runtime::spawn_blocking(move || imp::fetch_models_with(&url, &format, &key)).await;
        return match got {
            Ok(Ok(list)) => AiModelsOutcome { ok: true, models: Some(list), error: None },
            Ok(Err(e)) => {
                crate::log_s0(&format!("ai models_test failed kind={} status={:?}", e.kind, e.status));
                AiModelsOutcome { ok: false, models: None, error: Some(e) }
            }
            Err(e) => {
                crate::log_s0(&format!("ai models_test join failed: {e}"));
                AiModelsOutcome { ok: false, models: None, error: Some(AiError::network()) }
            }
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = url;
        AiModelsOutcome { ok: false, models: None, error: Some(AiError::config()) }
    }
}

/// ai_models. 저장된 base·키·형식으로 `GET {base}/models`를 부른다(입력 없음).
pub async fn models() -> AiModelsOutcome {
    #[cfg(target_os = "ios")]
    {
        let got = tauri::async_runtime::spawn_blocking(imp::fetch_models).await;
        return match got {
            Ok(Ok(list)) => AiModelsOutcome { ok: true, models: Some(list), error: None },
            Ok(Err(e)) => {
                crate::log_s0(&format!("ai models failed kind={} status={:?}", e.kind, e.status));
                AiModelsOutcome { ok: false, models: None, error: Some(e) }
            }
            Err(e) => {
                crate::log_s0(&format!("ai models join failed: {e}"));
                AiModelsOutcome { ok: false, models: None, error: Some(AiError::network()) }
            }
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        AiModelsOutcome { ok: false, models: None, error: Some(AiError::config()) }
    }
}

/// ai_chat. 요청은 {system, messages, maxTokens, attachment?}만 받고 저장된 base로만 간다.
pub async fn chat(
    system: Option<String>,
    messages: Vec<AiMessage>,
    max_tokens: Option<u32>,
    attachment: Option<AiAttachment>,
) -> AiChatOutcome {
    #[cfg(target_os = "ios")]
    {
        // maxTokens는 양의 정수여야 한다(본문의 max_tokens).
        let Some(max_tokens) = max_tokens.filter(|n| *n > 0) else {
            return AiChatOutcome { ok: false, text: None, error: Some(AiError::config()) };
        };
        if validate_messages(&messages).is_err() {
            return AiChatOutcome { ok: false, text: None, error: Some(AiError::config()) };
        }
        let got = tauri::async_runtime::spawn_blocking(move || imp::chat(system, messages, max_tokens, attachment)).await;
        return match got {
            Ok(Ok(text)) => {
                crate::log_s0(&format!("ai chat ok chars={}", text.len()));
                AiChatOutcome { ok: true, text: Some(text), error: None }
            }
            Ok(Err(e)) => {
                crate::log_s0(&format!("ai chat failed kind={} status={:?}", e.kind, e.status));
                AiChatOutcome { ok: false, text: None, error: Some(e) }
            }
            Err(e) => {
                crate::log_s0(&format!("ai chat join failed: {e}"));
                AiChatOutcome { ok: false, text: None, error: Some(AiError::network()) }
            }
        };
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (system, messages, max_tokens, attachment);
        AiChatOutcome { ok: false, text: None, error: Some(AiError::config()) }
    }
}

// ── HTTP(iOS 앱 + 호스트 시험에서 같은 코드를 쓴다) ───────────

#[cfg(any(target_os = "ios", test))]
mod net {
    use std::io::Read;
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::{AiError, MAX_BODY};

    // ── HTTP(연결 10초·읽기 60초, 스레드에서 돌린다) ──

    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    static ATTACH_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

    /// 연결을 재사용하는 단일 에이전트.
    fn agent() -> &'static ureq::Agent {
        AGENT.get_or_init(|| {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(60))
                // 읽기 제한은 바이트마다 새로 세므로, 천천히 흘리는 서버에 매달리지 않게 전체 상한도 둔다.
                .timeout(Duration::from_secs(180))
                // 리다이렉트를 따르지 않는다: x-api-key는 호스트가 바뀌어도 떼지 않으므로
                // 저장된 주소 밖으로 키가 나갈 수 있다. 3xx는 http 오류로 돌아간다.
                .redirects(0)
                .build()
        })
    }

    /// 첨부 호출용 에이전트. 연결 10초는 그대로, 읽기는 120초다.
    fn attach_agent() -> &'static ureq::Agent {
        ATTACH_AGENT.get_or_init(|| {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout_read(Duration::from_secs(super::READ_TIMEOUT_ATTACH_SECS))
                .timeout(Duration::from_secs(300))
                .redirects(0)
                .build()
        })
    }

    /// 답을 한도 안에서 문자열로 읽는다. 넘기거나 읽다 끊기면 http(상태)·network로 분류한다.
    fn read_limited(resp: ureq::Response, status: u16) -> Result<String, AiError> {
        let mut bytes = Vec::new();
        resp.into_reader()
            .take(MAX_BODY + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| AiError::network())?;
        if bytes.len() as u64 > MAX_BODY {
            return Err(AiError::http(status));
        }
        String::from_utf8(bytes).map_err(|_| AiError::http(status))
    }

    /// 오류 답을 분류용으로만 읽는다(64KB까지). 로그에는 남기지 않는다.
    fn err_body_text(resp: ureq::Response) -> String {
        let mut bytes = Vec::new();
        let _ = resp
            .into_reader()
            .take(super::MAX_ERR_BODY + 1)
            .read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// HTTP 한 번. `file_errors`가 true면 오류 답의 본문을 읽어 첨부 전용 종류로
    /// 나눈다(classify_file_error) — 첨부 호출에서만 쓴다. false면 오늘과 같다.
    fn request_inner(
        method: &str,
        url: &str,
        format: &str,
        key: &str,
        body: Option<&str>,
        file_errors: bool,
    ) -> Result<String, AiError> {
        let picked = if file_errors { attach_agent() } else { agent() };
        let mut req = picked.request(method, url).set("Content-Type", "application/json");
        for (name, value) in super::auth_headers(format, key) {
            req = req.set(name, &value);
        }
        let outcome = match body {
            Some(b) => {
                crate::log_s0(&format!("ai send {method} body_len={}", b.len()));
                req.send_string(b)
            }
            None => {
                crate::log_s0(&format!("ai send {method}"));
                req.call()
            }
        };
        let resp = match outcome {
            Ok(r) => r,
            Err(ureq::Error::Status(code, resp)) => {
                crate::log_s0(&format!("ai http status={code}"));
                // 오류 답은 상태만 본다(본문·주소·키는 로그에 남기지 않는다).
                // 첨부 호출은 본문을 읽어 종류를 나눈다(읽은 값도 로그에 남기지 않는다).
                if file_errors {
                    return Err(super::classify_file_error(code, &err_body_text(resp)));
                }
                return Err(AiError::from_status(code));
            }
            Err(_) => {
                crate::log_s0("ai transport failed");
                return Err(AiError::network());
            }
        };
        let status = resp.status();
        let text = read_limited(resp, status)?;
        if !(200..300).contains(&status) {
            if file_errors {
                return Err(super::classify_file_error(status, &text));
            }
            return Err(AiError::from_status(status));
        }
        Ok(text)
    }

    /// HTTP 한 번. 오류 답은 상태만 본다(본문·주소·키는 로그에 남기지 않는다).
    pub(super) fn request(method: &str, url: &str, format: &str, key: &str, body: Option<&str>) -> Result<String, AiError> {
        request_inner(method, url, format, key, body, false)
    }

    /// 첨부 호출용 HTTP 한 번. 읽기 120초, 오류는 첨부 전용 종류로 나눈다.
    /// 올리는 도중·받는 도중 끊기면 network 그대로다.
    pub(super) fn request_attach(
        method: &str,
        url: &str,
        format: &str,
        key: &str,
        body: Option<&str>,
    ) -> Result<String, AiError> {
        request_inner(method, url, format, key, body, true)
    }

}

// ── iOS 전용 일(Keychain 저장 + ureq HTTP) ───────────────────

#[cfg(target_os = "ios")]
mod imp {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFMutableDictionary;
    use core_foundation::string::CFString;
    use core_foundation_sys::dictionary::CFDictionaryRef;
    use security_framework::base::Error as SfError;
    use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    use security_framework_sys::base::errSecItemNotFound;
    use security_framework_sys::item::{
        kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecValueData,
    };
    use security_framework_sys::keychain_item::SecItemAdd;

    use super::net::{request, request_attach};
    use super::{AiError, StoredBundle, MODELS_PATH};

    /// Keychain 항목 표지. 앱 하나가 자기 샌드박스 Keychain만 보므로 이름 하나면 충분하다.
    const SERVICE: &str = "doorwest-ai";
    const ACCOUNT: &str = "bundle";

    // security-framework-sys가 kSecAttrAccessible 키 상수를 내놓지 않아 여기서 선언한다.
    // 값 쪽(AfterFirstUnlockThisDeviceOnly)은 sys access_control에 있다.
    extern "C" {
        static kSecAttrAccessible: core_foundation_sys::string::CFStringRef;
    }

    /// 시스템 상수(CFStringRef)를 CFString으로. 상수는 시스템이 소유한 프로그램
    /// 내내 살아 있는 정적 문자열이라 get 규칙으로 감싸도 안전하다.
    fn cf_str(raw: core_foundation_sys::string::CFStringRef) -> CFString {
        unsafe { CFString::wrap_under_get_rule(raw) }
    }

    /// generic password 항목을 넣는다. 값은 묶음 JSON 한 덩어리고
    /// kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly로 둔다. 기기 묶음
    /// 백업·동기화에는 따라가지 않는다.
    fn add_bundle(bundle: &StoredBundle) -> Result<(), String> {
        let bytes = serde_json::to_vec(bundle).map_err(|e| e.to_string())?;
        // 시스템 상수 extern static 읽기가 몰려 있어 사전 만들기를 한 블록으로 감쌌다.
        let dict = unsafe {
            CFMutableDictionary::<CFType, CFType>::from_CFType_pairs(&[
                (cf_str(kSecClass).as_CFType(), cf_str(kSecClassGenericPassword).as_CFType()),
                (cf_str(kSecAttrService).as_CFType(), CFString::new(SERVICE).as_CFType()),
                (cf_str(kSecAttrAccount).as_CFType(), CFString::new(ACCOUNT).as_CFType()),
                (cf_str(kSecValueData).as_CFType(), CFData::from_buffer(&bytes).as_CFType()),
                (
                    cf_str(kSecAttrAccessible).as_CFType(),
                    cf_str(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly).as_CFType(),
                ),
            ])
            .to_immutable()
        };
        let status = unsafe { SecItemAdd(dict.as_CFTypeRef() as CFDictionaryRef, std::ptr::null_mut()) };
        if status == 0 {
            Ok(())
        } else {
            Err(SfError::from_code(status).to_string())
        }
    }

    /// 같은 표지의 항목을 지운다. 없던 것도 성공으로 본다.
    fn delete_bundle() -> Result<(), String> {
        let mut opts = ItemSearchOptions::new();
        opts.class(ItemClass::generic_password()).service(SERVICE).account(ACCOUNT);
        match opts.delete() {
            Ok(()) => Ok(()),
            Err(e) if e.code() == errSecItemNotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// 저장된 묶음을 읽는다. 없으면 None.
    pub(super) fn load_bundle() -> Result<Option<StoredBundle>, String> {
        let mut opts = ItemSearchOptions::new();
        opts.class(ItemClass::generic_password()).service(SERVICE).account(ACCOUNT).load_data(true);
        match opts.search() {
            Ok(mut results) => Ok(match results.pop() {
                Some(SearchResult::Data(bytes)) => Some(
                    serde_json::from_slice(&bytes)
                        .map_err(|e| format!("bundle parse failed: {e}"))?,
                ),
                _ => None,
            }),
            Err(e) if e.code() == errSecItemNotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    /// 묶음을 새로 쓴다(키 포함).
    pub(super) fn store_bundle(bundle: StoredBundle) -> Result<(), String> {
        replace_bundle(bundle, load_bundle().ok().flatten())
    }

    /// 옛 묶음을 지우고 새 묶음을 넣는다. 넣기가 실패하면 옛 묶음을 되돌려 키를 잃지 않게 한다.
    fn replace_bundle(bundle: StoredBundle, old: Option<StoredBundle>) -> Result<(), String> {
        delete_bundle()?;
        match add_bundle(&bundle) {
            Ok(()) => Ok(()),
            Err(e) => {
                if let Some(o) = old {
                    let _ = add_bundle(&o);
                }
                Err(e)
            }
        }
    }

    /// 키를 비워 보낸 저장: 새 묶음으로 바꾸되 키는 저장된 것을 이어 쓴다.
    pub(super) fn update_keep_key(mut bundle: StoredBundle) -> Result<(), String> {
        let old = load_bundle()?;
        if let Some(o) = old.as_ref() {
            bundle.key = o.key.clone();
        }
        replace_bundle(bundle, old)
    }

    /// 연결 끊기. 없어도 성공이다.
    pub(super) fn clear_bundle() -> Result<(), String> {
        delete_bundle()
    }

    /// ai_models: 저장된 base·키·형식으로 모델 목록을 받는다(입력 없음).
    pub(super) fn fetch_models() -> Result<Vec<String>, AiError> {
        let b = load_bundle().map_err(|_| AiError::config())?.ok_or_else(AiError::config)?;
        let url = format!("{}{}", b.base_url, MODELS_PATH);
        let text = request("GET", &url, &b.format, &b.key, None)?;
        let list = super::parse_models(&text, 200)?;
        crate::log_s0(&format!("ai models ok count={}", list.len()));
        Ok(list)
    }

    /// 저장하지 않고 받는 모델 목록: 주소·형식·키는 호출자가 준 값만 쓴다(키체인 접근 없음).
    pub(super) fn fetch_models_with(url: &str, format: &str, key: &str) -> Result<Vec<String>, AiError> {
        let text = request("GET", url, format, key, None)?;
        let list = super::parse_models(&text, 200)?;
        crate::log_s0(&format!("ai models_test ok count={}", list.len()));
        Ok(list)
    }

    /// ai_chat: 저장된 base·키·형식·모델로 대화를 보내고 답을 글로 바꿔 돌려준다.
    /// 첨부가 있으면 파일을 읽어 마지막 사용자 메시지에 붙이고 120초·첨부 전용
    /// 오류 나누기로 보낸다. 없으면 오늘과 같다.
    pub(super) fn chat(
        system: Option<String>,
        messages: Vec<super::AiMessage>,
        max_tokens: u32,
        attachment: Option<super::AiAttachment>,
    ) -> Result<String, AiError> {
        let b = load_bundle().map_err(|_| AiError::config())?.ok_or_else(AiError::config)?;
        let url = format!("{}{}", b.base_url, super::chat_path(&b.format)?);
        if let Some(att) = attachment.as_ref() {
            let (filename, b64) = super::read_attachment(att)?;
            let body = super::build_chat_body_with_file(
                &b.format,
                &b.model,
                system.as_deref(),
                &messages,
                max_tokens,
                &filename,
                &b64,
            )?;
            let text = request_attach("POST", &url, &b.format, &b.key, Some(&body))?;
            return super::parse_chat(&b.format, &text, 200);
        }
        let body = super::build_chat_body(&b.format, &b.model, system.as_deref(), &messages, max_tokens)?;
        let text = request("POST", &url, &b.format, &b.key, Some(&body))?;
        super::parse_chat(&b.format, &text, 200)
    }
}

// ── 시험(macOS 호스트에서도 돈다: cargo test --lib) ──────────

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_base(raw: &str) -> String {
        normalize_base(raw).unwrap_or_else(|e| panic!("{raw} → 통과해야 하는데 {e:?}"))
    }
    fn err_base(raw: &str) {
        assert_eq!(normalize_base(raw).unwrap_err(), AiError::config(), "{raw}");
    }

    #[test]
    fn https_base_is_kept_and_trimmed() {
        assert_eq!(ok_base(" https://api.anthropic.com/v1/ "), "https://api.anthropic.com/v1");
        assert_eq!(ok_base("https://api.openai.com"), "https://api.openai.com");
        // 기본 포트는 정리되고 호스트 대소문자는 내려간다.
        assert_eq!(ok_base("HTTPS://API.ANTHROPIC.COM:443/v1"), "https://api.anthropic.com/v1");
    }

    #[test]
    fn plain_http_is_refused() {
        for bad in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:11434/v1",
            "http://192.168.1.10:11434/v1",
            "http://api.openai.com",
        ] {
            err_base(bad);
        }
    }

    #[test]
    fn base_shape_is_checked() {
        // scheme 없음·다른 scheme·userinfo·query·fragment·빈 값은 모두 config 오류다.
        for bad in [
            "",
            "   ",
            "api.anthropic.com",
            "ftp://localhost",
            "file:///tmp",
            "https://user@api.anthropic.com/v1",
            "http://me:pw@localhost",
            "https://api.anthropic.com/v1?x=1",
            "https://api.anthropic.com/#frag",
        ] {
            err_base(bad);
        }
    }

    #[test]
    fn openai_body_puts_system_first() {
        let msgs = [AiMessage { role: "user".into(), content: "안녕".into() }];
        let body = build_chat_body("openai", "g-x", Some(" 너는 요약기다 "), &msgs, 700).unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["model"], "g-x");
        assert_eq!(v["max_tokens"], 700);
        assert_eq!(v["messages"][0]["role"], "system");
        assert_eq!(v["messages"][0]["content"], "너는 요약기다");
        assert_eq!(v["messages"][1], serde_json::json!({"role": "user", "content": "안녕"}));
        // 빈 system은 아예 뺀다.
        let body = build_chat_body("openai", "g-x", Some("  "), &msgs, 700).unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["messages"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn anthropic_body_keeps_system_on_top() {
        let msgs = [
            AiMessage { role: "user".into(), content: "q".into() },
            AiMessage { role: "assistant".into(), content: "a".into() },
        ];
        let body = build_chat_body("anthropic", "c-x", Some("sys"), &msgs, 512).unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["system"], "sys");
        assert_eq!(v["max_tokens"], 512);
        assert_eq!(v["messages"][0]["role"], "user");
        assert_eq!(v["messages"].as_array().unwrap().len(), 2);
        // system이 없으면 system 필드가 없다.
        let body = build_chat_body("anthropic", "c-x", None, &msgs, 512).unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert!(v.get("system").is_none());
    }

    #[test]
    fn chat_body_rejects_bad_input() {
        let msgs = [AiMessage { role: "user".into(), content: "a".into() }];
        // 모르는 형식·빈 모델·빈 메시지·모르는 역할은 모두 config다.
        assert_eq!(build_chat_body("ollama", "m", None, &msgs, 1), Err(AiError::config()));
        assert_eq!(build_chat_body("openai", "  ", None, &msgs, 1), Err(AiError::config()));
        assert_eq!(build_chat_body("openai", "m", None, &[], 1), Err(AiError::config()));
        let tool = [AiMessage { role: "tool".into(), content: "a".into() }];
        assert_eq!(build_chat_body("openai", "m", None, &tool, 1), Err(AiError::config()));
    }

    #[test]
    fn openai_reply_is_content() {
        let reply = r#"{"choices":[{"message":{"role":"assistant","content":"답이다"}}]}"#;
        assert_eq!(parse_chat("openai", reply, 200).unwrap(), "답이다");
        // content가 null이면 빈 답으로 본다.
        let null = r#"{"choices":[{"message":{"role":"assistant","content":null}}]}"#;
        assert_eq!(parse_chat("openai", null, 200).unwrap(), "");
        // choices가 없거나 비었으면 http(200)다.
        assert_eq!(parse_chat("openai", r#"{"error":"x"}"#, 200), Err(AiError::http(200)));
        assert_eq!(parse_chat("openai", r#"{"choices":[]}"#, 200), Err(AiError::http(200)));
        // JSON이 아니어도 같다.
        assert_eq!(parse_chat("openai", "<html>", 200), Err(AiError::http(200)));
    }

    #[test]
    fn anthropic_reply_joins_text_blocks() {
        let reply = r#"{"content":[{"type":"text","text":"세 줄"},{"type":"tool_use","id":"t"},{"type":"text","text":"짜임"}]}"#;
        assert_eq!(parse_chat("anthropic", reply, 200).unwrap(), "세 줄짜임");
        // content가 없으면 http(200)다.
        assert_eq!(parse_chat("anthropic", r#"{"type":"error"}"#, 200), Err(AiError::http(200)));
        // 모르는 형식은 config다.
        assert_eq!(parse_chat("ollama", "{}", 200), Err(AiError::config()));
    }

    #[test]
    fn models_list_is_data_ids() {
        let reply = r#"{"data":[{"id":"m-2"},{"id":"m-1"},{"id":42},{"id":"m-3"}],"object":"list"}"#;
        assert_eq!(parse_models(reply, 200).unwrap(), ["m-2", "m-1", "m-3"]);
        // data가 없거나 JSON이 아니면 http(200)다.
        assert_eq!(parse_models(r#"{"models":["x"]}"#, 200), Err(AiError::http(200)));
        assert_eq!(parse_models("nope", 200), Err(AiError::http(200)));
    }

    #[test]
    fn status_maps_to_kinds() {
        assert_eq!(AiError::from_status(401), AiError { kind: "auth", status: None });
        assert_eq!(AiError::from_status(403), AiError { kind: "auth", status: None });
        assert_eq!(AiError::from_status(429), AiError { kind: "rate", status: None });
        assert_eq!(AiError::from_status(500), AiError { kind: "http", status: Some(500) });
        assert_eq!(AiError::from_status(503), AiError { kind: "http", status: Some(503) });
    }

    #[test]
    fn headers_follow_format_and_key() {
        // anthropic은 버전 헤더가 늘고 키는 x-api-key로 간다.
        let h = auth_headers("anthropic", "k1");
        assert_eq!(
            h,
            vec![
                ("anthropic-version", "2023-06-01".to_string()),
                ("x-api-key", "k1".to_string()),
            ]
        );
        // openai는 Bearer 하나. 키가 비면 인증 헤더를 아예 뺀다(내 컴퓨터 모델).
        assert_eq!(auth_headers("openai", "k2"), vec![("Authorization", "Bearer k2".to_string())]);
        assert!(auth_headers("openai", "").is_empty());
        assert_eq!(auth_headers("anthropic", "").len(), 1);
    }

    #[test]
    fn attach_body_anthropic_is_document_first() {
        let msgs = [AiMessage { role: "user".into(), content: "요약해 줘".into() }];
        let body = build_chat_body_with_file("anthropic", "c-x", Some("sys"), &msgs, 512, "문서.pdf", "QUJD").unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["system"], "sys");
        let c = &v["messages"][0]["content"];
        assert_eq!(c.as_array().unwrap().len(), 2);
        assert_eq!(c[0]["type"], "document");
        assert_eq!(c[0]["source"]["type"], "base64");
        assert_eq!(c[0]["source"]["media_type"], "application/pdf");
        assert_eq!(c[0]["source"]["data"], "QUJD");
        assert_eq!(c[1], serde_json::json!({"type": "text", "text": "요약해 줘"}));
    }

    #[test]
    fn attach_body_openai_is_file_first() {
        let msgs = [
            AiMessage { role: "user".into(), content: "첫 질문".into() },
            AiMessage { role: "assistant".into(), content: "첫 답".into() },
            AiMessage { role: "user".into(), content: "둘째 질문".into() },
        ];
        let body = build_chat_body_with_file("openai", "g-x", None, &msgs, 700, "a.pdf", "QUJD").unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        // 첨부는 마지막 사용자 메시지에만 붙고 앞 메시지는 글 그대로다.
        assert_eq!(v["messages"][0], serde_json::json!({"role": "user", "content": "첫 질문"}));
        assert_eq!(v["messages"][1], serde_json::json!({"role": "assistant", "content": "첫 답"}));
        let c = &v["messages"][2]["content"];
        assert_eq!(c[0]["type"], "file");
        assert_eq!(c[0]["file"]["filename"], "a.pdf");
        assert_eq!(c[0]["file"]["file_data"], "data:application/pdf;base64,QUJD");
        assert_eq!(c[1], serde_json::json!({"type": "text", "text": "둘째 질문"}));
    }

    #[test]
    fn attach_body_rejects_bad_input() {
        let user = [AiMessage { role: "user".into(), content: "a".into() }];
        let asst = [AiMessage { role: "assistant".into(), content: "a".into() }];
        // 모르는 형식·빈 모델·사용자 메시지 없음·빈 파일은 config다.
        assert_eq!(build_chat_body_with_file("ollama", "m", None, &user, 1, "a.pdf", "QUJD"), Err(AiError::config()));
        assert_eq!(build_chat_body_with_file("openai", "  ", None, &user, 1, "a.pdf", "QUJD"), Err(AiError::config()));
        assert_eq!(build_chat_body_with_file("openai", "m", None, &asst, 1, "a.pdf", "QUJD"), Err(AiError::config()));
        assert_eq!(build_chat_body_with_file("openai", "m", None, &user, 1, "", "QUJD"), Err(AiError::config()));
        assert_eq!(build_chat_body_with_file("openai", "m", None, &user, 1, "a.pdf", ""), Err(AiError::config()));
    }

    #[test]
    fn attach_errors_map_only_on_attach_calls() {
        // 첨부 호출: PDF를 못 받는다는 400은 file_unsupported다.
        assert_eq!(classify_file_error(400, r#"{"error":"This model does not support PDF inputs"}"#), AiError::file_unsupported());
        assert_eq!(classify_file_error(415, "Unsupported Media Type"), AiError::file_unsupported());
        assert_eq!(classify_file_error(422, "unsupported content type"), AiError::file_unsupported());
        assert_eq!(classify_file_error(400, "multimodal input is not supported"), AiError::file_unsupported());
        // 첨부 호출: 413·"too large"·"too many pages"는 file_too_big이다.
        assert_eq!(classify_file_error(413, "request too large"), AiError::file_too_big());
        assert_eq!(classify_file_error(400, "file too large"), AiError::file_too_big());
        assert_eq!(classify_file_error(400, "document has too many pages"), AiError::file_too_big());
        // "profile"은 file 토막을 품어도 파일 얘기가 아니다 — http 그대로다.
        assert_eq!(classify_file_error(400, "profile not found"), AiError::http(400));
        assert_eq!(classify_file_error(400, "bad request"), AiError::http(400));
        assert_eq!(classify_file_error(500, "file worker crashed"), AiError::http(500));
        assert_eq!(classify_file_error(429, "file quota exceeded"), AiError { kind: "rate", status: None });
        // 같은 400도 첨부가 없으면 http다(분류는 첨부 호출에서만).
        assert_eq!(AiError::from_status(400), AiError::http(400));
    }

    fn attach_root(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dw-ai-attach-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn attach_path_must_stay_in_storage() {
        let root = attach_root("root");
        let outside = std::env::temp_dir().join(format!("dw-ai-outside-{}.pdf", std::process::id()));
        std::fs::write(&outside, b"%PDF").unwrap();
        let att = |p: &str, n: &str| AiAttachment { path: p.to_string(), name: n.to_string() };
        // 바깥 길·없는 길·빈 길·PDF 아닌 이름은 config다.
        assert_eq!(read_attachment_in(&root, &att(outside.to_str().unwrap(), "a.pdf")), Err(AiError::config()));
        assert_eq!(read_attachment_in(&root, &att(root.join("없음.pdf").to_str().unwrap(), "없음.pdf")), Err(AiError::config()));
        assert_eq!(read_attachment_in(&root, &att("", "a.pdf")), Err(AiError::config()));
        assert_eq!(read_attachment_in(&root, &att(root.join("a.pdf").to_str().unwrap(), "a.hwp")), Err(AiError::config()));
        // ..로 빠져나가는 길도 canonicalize 뒤에 걸린다.
        let tricky = root.join("docs").join("..").join("..").join(outside.file_name().unwrap());
        assert_eq!(read_attachment_in(&root, &att(tricky.to_str().unwrap(), "a.pdf")), Err(AiError::config()));
        let _ = std::fs::remove_file(&outside);
        // 안의 PDF는 (이름, base64)으로 읽힌다.
        std::fs::write(root.join("문서.pdf"), b"%PDF-1.4 mock").unwrap();
        let (name, b64) = read_attachment_in(&root, &att(root.join("문서.pdf").to_str().unwrap(), "문서.pdf")).unwrap();
        assert_eq!(name, "문서.pdf");
        assert_eq!(b64, "JVBERi0xLjQgbW9jaw==");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn attach_path_itself_must_be_pdf() {
        let root = attach_root("ext");
        std::fs::write(root.join("doc.hwp"), b"hwp-bytes").unwrap();
        std::fs::write(root.join("UP.PDF"), b"%PDF").unwrap();
        let att = |p: &str, n: &str| AiAttachment { path: p.to_string(), name: n.to_string() };
        // 이름만 .pdf이고 경로가 HWP면 application/pdf로 올리지 않는다.
        assert_eq!(read_attachment_in(&root, &att(root.join("doc.hwp").to_str().unwrap(), "a.pdf")), Err(AiError::config()));
        // 경로 확장자는 대소문자를 가리지 않는다.
        assert!(read_attachment_in(&root, &att(root.join("UP.PDF").to_str().unwrap(), "up.pdf")).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn attach_size_guard_is_before_upload() {
        let root = attach_root("big");
        // 한도 바로 위는 올리지 않고 file_too_big이다.
        let big = vec![0u8; (MAX_ATTACH_BYTES + 1) as usize];
        std::fs::write(root.join("큰.pdf"), &big).unwrap();
        assert_eq!(
            read_attachment_in(&root, &AiAttachment { path: root.join("큰.pdf").to_str().unwrap().into(), name: "큰.pdf".into() }),
            Err(AiError::file_too_big())
        );
        // 한도 안은 읽힌다.
        std::fs::write(root.join("작은.pdf"), b"%PDF").unwrap();
        assert!(read_attachment_in(&root, &AiAttachment { path: root.join("작은.pdf").to_str().unwrap().into(), name: "작은.pdf".into() }).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn models_test_request_is_built_from_inputs_only() {
        let (url, h) = build_models_request("openai", " https://api.example.com/v1/ ", " sk-x ").unwrap();
        assert_eq!(url, "https://api.example.com/v1/models");
        assert_eq!(h, vec![("Authorization", "Bearer sk-x".to_string())]);
        let (url, h) = build_models_request("anthropic", "https://api.anthropic.com/v1", "k").unwrap();
        assert_eq!(url, "https://api.anthropic.com/v1/models");
        assert!(h.iter().any(|(n, v)| *n == "x-api-key" && v == "k"));
        // 키가 비면 인증 헤더를 뺀다
        assert!(build_models_request("openai", "https://localhost.example/v1", "").unwrap().1.is_empty());
    }

    #[test]
    fn models_test_request_refuses_bad_input() {
        assert!(build_models_request("openai", "http://api.example.com/v1", "k").is_err());
        assert!(build_models_request("gemini", "https://api.example.com/v1", "k").is_err());
        assert!(build_models_request("openai", "", "k").is_err());
    }

    #[test]
    fn chat_and_models_paths_by_format() {
        assert_eq!(chat_path("openai").unwrap(), "/chat/completions");
        assert_eq!(chat_path("anthropic").unwrap(), "/messages");
        assert_eq!(chat_path("ollama"), Err(AiError::config()));
        assert_eq!(MODELS_PATH, "/models");
    }

    #[test]
    fn outcome_envelopes_match_the_contract() {
        // Android 콜백과 같은 모양인지 직렬화로 확인한다.
        let save_err = AiBoolOutcome::err(AiError::http(502));
        let json = serde_json::to_value(save_err).unwrap();
        assert_eq!(json, serde_json::json!({"ok": false, "error": {"kind": "http", "status": 502}}));
        let models = serde_json::to_value(AiModelsOutcome { ok: true, models: Some(vec!["a".into()]), error: None }).unwrap();
        assert_eq!(models, serde_json::json!({"ok": true, "models": ["a"]}));
        let config_null = serde_json::to_value(AiConfigOutcome { ok: true, config: None, error: None }).unwrap();
        assert_eq!(config_null, serde_json::json!({"ok": true, "config": null}));
        let view = AiConfigView { provider: "claude".into(), format: "anthropic".into(), base_url: "https://x/v1".into(), model: "m".into(), has_key: true };
        let config = serde_json::to_value(AiConfigOutcome { ok: true, config: Some(view), error: None }).unwrap();
        assert_eq!(config, serde_json::json!({"ok": true, "config": {"provider": "claude", "format": "anthropic", "baseUrl": "https://x/v1", "model": "m", "hasKey": true}}));
    }

    // ── 실제 제공자 시험(맥 키체인의 키를 씀, 값은 출력하지 않는다) ──
    // cargo test --lib -- --ignored ai_live --nocapture
    // 키체인 항목: service rchemist-anthropic-api-key, account kunner.

    fn live_key() -> String {
        let out = std::process::Command::new("security")
            .args(["find-generic-password", "-s", "rchemist-anthropic-api-key", "-a", "kunner", "-w"])
            .output()
            .expect("security 실행");
        assert!(out.status.success(), "키체인에 rchemist-anthropic-api-key가 없다");
        String::from_utf8(out.stdout).unwrap().trim_end_matches('\n').to_string()
    }

    const LIVE_BASE: &str = "https://api.anthropic.com/v1";

    #[test]
    #[ignore]
    fn ai_live_anthropic_models_and_chat() {
        let key = live_key();
        let base = normalize_base(LIVE_BASE).unwrap();
        let text = super::net::request("GET", &format!("{base}{MODELS_PATH}"), "anthropic", &key, None)
            .expect("모델 목록");
        let models = parse_models(&text, 200).unwrap();
        assert!(!models.is_empty());
        eprintln!("models: {} (first {:?})", models.len(), &models[..models.len().min(5)]);
        let model = models
            .iter()
            .find(|m| m.contains("haiku"))
            .unwrap_or(&models[0])
            .clone();
        let msgs = [AiMessage { role: "user".into(), content: "다음 글을 한 줄로 요약해 줘: 12월 5일까지 체험학습 신청서를 담임 선생님께 내 주세요.".into() }];
        let body = build_chat_body("anthropic", &model, Some("한국어로 짧게 답한다."), &msgs, 200).unwrap();
        let text = super::net::request("POST", &format!("{base}{}", chat_path("anthropic").unwrap()), "anthropic", &key, Some(&body))
            .expect("대화");
        let reply = parse_chat("anthropic", &text, 200).unwrap();
        assert!(!reply.trim().is_empty());
        eprintln!("model {model} reply chars={} : {reply}", reply.chars().count());
    }

    #[test]
    #[ignore]
    fn ai_live_anthropic_pdf_attachment() {
        // 합성 견본 PDF(src/samples/sample-form-en.pdf)를 첨부해 실제로 요약을 받는다.
        let key = live_key();
        let base = normalize_base(LIVE_BASE).unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/samples");
        let (name, b64) = read_attachment_in(&root, &AiAttachment { path: root.join("sample-form-en.pdf").to_string_lossy().into_owned(), name: "sample-form-en.pdf".into() })
            .expect("견본 PDF 읽기");
        let msgs = [AiMessage { role: "user".into(), content: "Summarize the attached document in one sentence.".into() }];
        let listed = super::net::request("GET", &format!("{base}{MODELS_PATH}"), "anthropic", &key, None).expect("모델 목록");
        let models = parse_models(&listed, 200).unwrap();
        let model = models.iter().find(|m| m.contains("haiku")).unwrap_or(&models[0]).clone();
        let body = build_chat_body_with_file("anthropic", &model, None, &msgs, 200, &name, &b64).unwrap();
        let text = super::net::request_attach("POST", &format!("{base}{}", chat_path("anthropic").unwrap()), "anthropic", &key, Some(&body))
            .expect("첨부 대화");
        let reply = parse_chat("anthropic", &text, 200).unwrap();
        assert!(!reply.trim().is_empty());
        eprintln!("pdf reply chars={} : {reply}", reply.chars().count());
    }

    #[test]
    #[ignore]
    fn ai_live_bad_key_is_auth() {
        let base = normalize_base(LIVE_BASE).unwrap();
        let err = super::net::request("GET", &format!("{base}{MODELS_PATH}"), "anthropic", "sk-ant-wrong", None)
            .unwrap_err();
        assert_eq!(err.kind, "auth");
    }

    #[test]
    #[ignore]
    fn ai_live_redirect_is_not_followed() {
        // http→https로 돌려보내는 주소: 따라가지 않고 3xx는 http 오류여야 한다.
        let err = super::net::request("GET", "https://httpbin.org/redirect-to?url=https%3A%2F%2Fexample.com", "anthropic", "sk-ant-dummy", None)
            .unwrap_err();
        assert_eq!(err.kind, "http");
        eprintln!("redirect status={:?}", err.status);
    }
}
