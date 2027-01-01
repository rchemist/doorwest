//! 사용자가 더한 모델 목록: `<app_data>/local/servers.json`. 키는 파일에 두지 않고 키체인(Windows는
//! 자격 증명 관리자)에만 둔다.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use super::chat::Target;
use super::find::{self, Model};
use super::Kind;

const SERVICE: &str = "io.rchemist.doorwest.local";
/// 이보다 짧으면 도구 설명과 문서 한 쪽이 함께 들어가지 않는다.
pub const MIN_CONTEXT: u64 = 16_384;
/// Ollama에 부탁하는 기본 길이. 길수록 메모리를 더 쓴다.
const OLLAMA_CONTEXT: u64 = 32_768;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    /// 고르는 칸에 보이는 이름.
    pub name: String,
    pub kind: Kind,
    pub url: String,
    pub model: String,
    pub context: u64,
    pub vision: bool,
    #[serde(default)]
    pub has_key: bool,
}

fn file(app_data: &Path) -> PathBuf {
    app_data.join("local").join("servers.json")
}

pub fn list(app_data: &Path) -> Vec<Server> {
    std::fs::read(file(app_data))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(app_data: &Path, servers: &[Server]) -> Result<(), String> {
    let path = file(app_data);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(app_data))?;
        crate::agent::write_private(&path, &serde_json::to_vec(servers)?)
    };
    write().map_err(|_| "io".into())
}

pub fn find(app_data: &Path, id: &str) -> Option<Server> {
    list(app_data).into_iter().find(|s| s.id == id)
}

/// 키 보관(service `io.rchemist.doorwest.local`, 계정 = 모델의 id).
#[cfg(any(target_os = "macos", windows))]
mod keys {
    use crate::glm::{KeyStore, Keychain};

    fn store() -> Keychain {
        Keychain {
            service: super::SERVICE.into(),
        }
    }

    pub fn get(id: &str) -> Result<Option<String>, String> {
        let all = store().load()?;
        Ok(all.into_iter().find(|(a, _)| a == id).map(|(_, key)| key))
    }

    pub fn put(id: &str, key: &str) -> Result<(), String> {
        store().put(id, key)
    }

    pub fn remove(id: &str) -> Result<(), String> {
        store().remove(id)
    }
}

/// 이 OS에는 키를 둘 곳이 없다.
#[cfg(not(any(target_os = "macos", windows)))]
mod keys {
    pub fn get(_id: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    pub fn put(_id: &str, _key: &str) -> Result<(), String> {
        Err(super::SERVICE.into())
    }

    pub fn remove(_id: &str) -> Result<(), String> {
        Ok(())
    }
}

/// 이 모델로 이야기할 때 쓸 값. 키는 여기서만 읽는다.
pub fn target(server: &Server) -> Result<Target, String> {
    let key = if server.has_key {
        let key = keys::get(&server.id).ok().flatten();
        Some(key.ok_or("local-key")?)
    } else {
        None
    };
    Ok(Target {
        kind: server.kind,
        url: server.url.clone(),
        model: server.model.clone(),
        key,
        context: server.context,
        vision: server.vision,
    })
}

/// 문서가 이 컴퓨터를 떠나지 않는 주소인가.
pub fn on_this_computer(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// 화면에 줄 모양.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    #[serde(flatten)]
    server: Server,
    /// 이 컴퓨터 안의 서버.
    here: bool,
    /// 문서가 가는 곳(호스트와 포트).
    host: String,
    /// 이 컴퓨터 밖으로 암호화 없이 나간다.
    plain: bool,
}

pub fn host(url: &str) -> String {
    let Ok(url) = reqwest::Url::parse(url) else {
        return String::new();
    };
    match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        _ => String::new(),
    }
}

fn shown(server: Server) -> Shown {
    let here = on_this_computer(&server.url);
    Shown {
        here,
        host: host(&server.url),
        plain: !here && server.url.starts_with("http://"),
        server,
    }
}

fn app_data(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|_| "io".into())
}

#[tauri::command]
pub async fn local_models(app: AppHandle) -> Result<Vec<Shown>, String> {
    Ok(list(&app_data(&app)?).into_iter().map(shown).collect())
}

/// 이 컴퓨터에서 돌고 있는 Ollama·LM Studio와 그 모델들.
#[tauri::command]
pub async fn local_models_found() -> Result<Vec<find::Found>, String> {
    Ok(find::running().await)
}

/// 적은 주소의 모델들. 오류는 화면이 아는 종류: `address` · `local-off` · `local-denied` · `local-no-model` · `failed`.
#[tauri::command]
pub async fn local_models_at(url: String, key: String) -> Result<find::Found, String> {
    find::at(&url, Some(key.trim()).filter(|k| !k.is_empty())).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    name: String,
    kind: Kind,
    url: String,
    model: Model,
    /// 사용자가 적은 길이(0이면 알아낸 값).
    context: u64,
    key: String,
}

/// 더하려는 값의 검사. 오류는 화면이 아는 종류.
pub fn check(kind: Kind, model: &Model, asked: u64) -> Result<u64, &'static str> {
    if model.id.trim().is_empty() {
        return Err("model");
    }
    if model.remote {
        return Err("remote");
    }
    if model.tools == Some(false) {
        return Err("local-no-tools");
    }
    let most = model.context;
    let context = match (asked, kind) {
        (0, Kind::Ollama) if most == 0 => OLLAMA_CONTEXT,
        (0, Kind::Ollama) => most.min(OLLAMA_CONTEXT),
        (0, Kind::Openai) => most,
        (n, _) if most > 0 => n.min(most),
        (n, _) => n,
    };
    if context > 0 && context < MIN_CONTEXT {
        return Err("context");
    }
    Ok(context)
}

#[tauri::command]
pub async fn local_model_add(app: AppHandle, added: Added) -> Result<Shown, String> {
    let dir = app_data(&app)?;
    let url = find::address(&added.url).ok_or("address")?;
    let context = check(added.kind, &added.model, added.context)?;
    let name = match added.name.trim() {
        "" => added.model.name.trim(),
        name => name,
    };
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) {
        return Err("name".into());
    }
    let id = crate::agent::uuid().map_err(|_| "io")?;
    let key = added.key.trim();
    if !key.is_empty() {
        keys::put(&id, key).map_err(|_| "local-key")?;
    }
    let server = Server {
        id,
        name: name.to_string(),
        kind: added.kind,
        url,
        model: added.model.id.trim().to_string(),
        context,
        vision: added.model.vision,
        has_key: !key.is_empty(),
    };
    let mut servers = list(&dir);
    servers.push(server.clone());
    save(&dir, &servers)?;
    Ok(shown(server))
}

#[tauri::command]
pub async fn local_model_remove(app: AppHandle, id: String) -> Result<(), String> {
    let dir = app_data(&app)?;
    let mut servers = list(&dir);
    let Some(at) = servers.iter().position(|s| s.id == id) else {
        return Ok(());
    };
    if servers[at].has_key {
        keys::remove(&id).map_err(|_| "local-key")?;
    }
    servers.remove(at);
    save(&dir, &servers)
}
