//! GLM 키 보관·로테이션 프록시·사용량.
//! 진짜 키는 키체인(Windows: 자격 증명 관리자)과 이 프로세스의 메모리에만 있고, CLI에는 프록시 주소와 세션 토큰만 간다.

mod keys;
mod pool;
mod proxy;
#[cfg(test)]
mod tests;
mod usage;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde_json::json;
#[cfg(any(target_os = "macos", windows))]
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

use crate::log_dw;
#[cfg(any(target_os = "macos", windows))]
pub(crate) use keys::{KeyStore, Keychain};
use pool::{lock, KeyStatus};
#[cfg(any(target_os = "macos", windows))]
use proxy::Config;
use proxy::Proxy;

const DEFAULT_MODEL: &str = "glm-5.3-flash";

pub struct GlmState {
    proxy: Arc<Proxy>,
    base_url: String,
    /// `<app_data>/glm`
    dir: PathBuf,
}

/// GLM 세션의 Claude Code에 넘길 것: `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`,
/// `CLAUDE_CONFIG_DIR`.
pub struct GlmSession {
    pub base_url: String,
    pub session_token: String,
    pub config_dir: PathBuf,
}

/// 키가 하나라도 있나.
pub async fn has_keys(app: &AppHandle) -> bool {
    let Some(state) = app.try_state::<GlmState>() else {
        return false;
    };
    state.proxy.reload().await;
    let empty = lock(&state.proxy.pool).is_empty();
    !empty
}

/// 새 GLM 세션의 접속값. 키가 하나도 없으면 `"no-key"`.
pub async fn session(app: &AppHandle) -> Result<GlmSession, String> {
    let state = app.try_state::<GlmState>().ok_or("unavailable")?;
    state.proxy.reload().await;
    if lock(&state.proxy.pool).is_empty() {
        return Err("no-key".into());
    }
    let config_dir = state.dir.join("claude");
    fs::create_dir_all(&config_dir).map_err(|_| "io")?;
    Ok(GlmSession {
        base_url: state.base_url.clone(),
        session_token: issue_token(&state.proxy)?,
        config_dir,
    })
}

fn issue_token(proxy: &Proxy) -> Result<String, String> {
    let mut raw = [0u8; 24];
    getrandom::fill(&mut raw).map_err(|_| "random")?;
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    proxy
        .tokens
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(token.clone());
    Ok(token)
}

/// 쉼표·줄바꿈으로 나뉜 모델 이름을 다듬는다. 비면 기본 모델.
fn clean_models<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for name in names.into_iter().map(str::trim) {
        let valid = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.:[]".contains(c));
        if valid && !list.iter().any(|m| m == name) {
            list.push(name.to_string());
        }
    }
    if list.is_empty() {
        list.push(DEFAULT_MODEL.to_string());
    }
    list
}

/// 별칭은 로그에 남으므로 키를 잘못 붙여 넣은 값이 들어오지 않게 짧게 제한한다.
fn check_new_key(alias: &str, secret: &str) -> Result<(), &'static str> {
    if alias.is_empty()
        || alias.chars().count() > 32
        || alias.chars().any(char::is_control)
        || alias == secret
    {
        return Err("alias");
    }
    if secret.is_empty() || !secret.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("key");
    }
    Ok(())
}

/// 앱 setup에서 부른다.
#[cfg(any(target_os = "macos", windows))]
pub fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let dir = app.path().app_data_dir()?.join("glm");
    let saved: Value = fs::read(dir.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let names = saved["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    let store = Arc::new(keys::Keychain {
        service: keys::SERVICE.into(),
    });
    let proxy = Proxy::new(Config::default(), store, clean_models(names))?;
    let (listener, port) = proxy::bind()?;
    let serving = proxy.clone();
    tauri::async_runtime::spawn(async move {
        tauri::async_runtime::spawn(proxy::serve(serving.clone(), listener));
        serving.reload().await;
        usage::poll_forever(serving).await;
    });
    app.manage(GlmState {
        proxy,
        base_url: format!("http://127.0.0.1:{port}"),
        dir,
    });
    log_dw(&format!("glm proxy port={port}"));
    Ok(())
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn start(_app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    Err("GLM keys need the macOS Keychain or the Windows Credential Manager".into())
}

// ── 명령: 설정의 GLM 키 목록 ───────────────────────────────
#[derive(Serialize)]
pub struct GlmSettings {
    keys: Vec<KeyStatus>,
    models: Vec<String>,
}

fn settings(proxy: &Proxy) -> GlmSettings {
    GlmSettings {
        keys: lock(&proxy.pool).status(proxy::now()),
        models: proxy
            .models
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    }
}

/// 별칭·한도만 돌려준다. 키 값은 어떤 명령도 돌려주지 않는다.
#[tauri::command]
pub async fn glm_settings(state: State<'_, GlmState>) -> Result<GlmSettings, String> {
    Ok(settings(&state.proxy))
}

/// 오류는 화면이 아는 종류: `alias` · `key` · `exists` · `keychain`.
#[tauri::command]
pub async fn glm_key_add(
    state: State<'_, GlmState>,
    alias: String,
    key: String,
) -> Result<(), String> {
    let (alias, key) = (alias.trim().to_string(), key.trim().to_string());
    check_new_key(&alias, &key)?;
    state.proxy.reload().await;
    if lock(&state.proxy.pool)
        .secrets()
        .iter()
        .any(|(a, _)| *a == alias)
    {
        return Err("exists".into());
    }
    let store = state.proxy.store();
    tauri::async_runtime::spawn_blocking(move || store.put(&alias, &key))
        .await
        .map_err(|_| "keychain")?
        .map_err(|e| {
            log_dw(&format!("glm key add failed: {e}"));
            "keychain"
        })?;
    state.proxy.reload().await;
    state.proxy.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn glm_key_remove(state: State<'_, GlmState>, alias: String) -> Result<(), String> {
    let store = state.proxy.store();
    tauri::async_runtime::spawn_blocking(move || store.remove(&alias))
        .await
        .map_err(|_| "keychain")?
        .map_err(|e| {
            log_dw(&format!("glm key remove failed: {e}"));
            "keychain"
        })?;
    state.proxy.reload().await;
    Ok(())
}

#[tauri::command]
pub async fn glm_models_set(state: State<'_, GlmState>, models: String) -> Result<(), String> {
    let list = clean_models(models.split([',', '\n']));
    fs::create_dir_all(&state.dir).map_err(|_| "io")?;
    let body = json!({ "models": list }).to_string();
    fs::write(state.dir.join("settings.json"), body).map_err(|_| "io")?;
    *state
        .proxy
        .models
        .write()
        .unwrap_or_else(|e| e.into_inner()) = list;
    Ok(())
}
