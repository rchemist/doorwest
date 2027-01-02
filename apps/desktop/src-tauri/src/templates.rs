//! 템플릿: 공개 저장소의 목록과 파일을 받아 두고, 고른 것을 채운다.
//!
//! 목록(`templates/catalog.json`)과 파일을 읽기만 하고 문서나 사용자 정보는 보내지 않는다. 파일은 목록에
//! 적힌 SHA-256과 같아야 쓴다. 한 번 받은 것은 앱 자료 폴더에 두어 인터넷이 없어도 쓴다.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dw_template::{Slot, Values};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager};

use crate::{log_dw, AppState};

const SOURCE: &str = "https://raw.githubusercontent.com/rchemist/doorwest/main/templates/";
const CATALOG: &str = "catalog.json";
/// 파일 하나의 크기 상한.
const MAX_BYTES: usize = 20 * 1024 * 1024;

fn failed(step: &str, error: impl std::fmt::Display) -> String {
    log_dw(&format!("templates {step} failed: {error}"));
    step.to_string()
}

/// 시험용 앱은 로컬 폴더에서 읽는다. 배포 빌드에는 없다.
fn test_source() -> Option<PathBuf> {
    if cfg!(feature = "drive") {
        std::env::var_os("DW_TEMPLATES_DIR").map(PathBuf::from)
    } else {
        None
    }
}

fn cache(app: &AppHandle) -> PathBuf {
    app.state::<AppState>().store.root().join("templates")
}

/// 목록이 가리킬 수 있는 이름: 소문자·숫자·`-`·`_`·`.`으로 된 칸을 `/`로 이은 것.
fn valid_path(path: &str) -> bool {
    path.len() <= 200
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
        })
}

async fn fetch(path: &str) -> Result<Vec<u8>, String> {
    if let Some(dir) = test_source() {
        return fs::read(dir.join(path)).map_err(|e| e.to_string());
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let reply = client.get(format!("{SOURCE}{path}")).send().await.map_err(|e| e.to_string())?;
    let mut reply = reply.error_for_status().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Err("too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// 템플릿 목록(JSON 글). 받지 못하면 지난번에 받은 것을 쓴다.
#[tauri::command]
pub async fn templates_catalog(app: AppHandle) -> Result<String, String> {
    let kept = cache(&app).join(CATALOG);
    let fresh = match fetch(CATALOG).await {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) if serde_json::from_str::<serde_json::Value>(&text).is_ok() => Ok(text),
            _ => Err("not json".to_string()),
        },
        Err(e) => Err(e),
    };
    match fresh {
        Ok(text) => {
            if let Err(e) = write(&kept, text.as_bytes()) {
                log_dw(&format!("templates keep failed: {e}"));
            }
            Ok(text)
        }
        Err(e) => fs::read_to_string(&kept).map_err(|_| failed("catalog", e)),
    }
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// 목록에 적힌 파일 하나. 이름이 내용(SHA-256)이라 받아 둔 것이 낡지 않는다.
async fn file(app: &AppHandle, path: &str, sha256: &str) -> Result<Vec<u8>, String> {
    let known = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid_path(path) || !known {
        return Err(failed("file", "bad name"));
    }
    let kept = cache(app).join("files").join(sha256);
    if let Ok(bytes) = fs::read(&kept) {
        if sha(&bytes) == sha256 {
            return Ok(bytes);
        }
    }
    let bytes = fetch(path).await.map_err(|e| failed("file", e))?;
    if sha(&bytes) != sha256 {
        return Err(failed("file", format!("{path} does not match the catalog")));
    }
    if let Err(e) = write(&kept, &bytes) {
        log_dw(&format!("templates keep failed: {e}"));
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn template_file(app: AppHandle, path: String, sha256: String) -> Result<Response, String> {
    file(&app, &path, &sha256).await.map(Response::new)
}

/// 채운 결과: 문서 바이트(base64) 또는 고칠 것.
#[derive(Serialize)]
pub struct Filled {
    b64: Option<String>,
    problems: Vec<String>,
}

/// 템플릿을 채운다. `values`가 없으면 칸마다 무엇을 적을지 적어 둔 빈 양식이다.
/// `format`이 `hwpx`면 채운 DOCX를 HWPX로 바꾼다.
#[tauri::command]
pub async fn template_fill(
    app: AppHandle,
    path: String,
    sha256: String,
    slots: Vec<Slot>,
    values: Option<Values>,
    format: String,
) -> Result<Filled, String> {
    let template = file(&app, &path, &sha256).await?;
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(values) = &values {
            let problems = dw_template::check(&slots, values);
            if !problems.is_empty() {
                return Ok(Filled { b64: None, problems });
            }
        }
        let values = values.unwrap_or_else(|| dw_template::blank(&slots));
        let mut bytes = dw_template::fill(&template, &slots, &values).map_err(|e| failed("fill", e))?;
        if format == "hwpx" {
            bytes = dw_convert::docx_to_hwpx(&bytes).map_err(|e| failed("convert", e))?.0;
        }
        use base64::{engine::general_purpose::STANDARD, Engine};
        Ok(Filled { b64: Some(STANDARD.encode(bytes)), problems: Vec::new() })
    })
    .await
    .map_err(|e| failed("fill", e))?
}

#[cfg(test)]
mod tests {
    use super::valid_path;

    #[test]
    fn names_stay_inside_the_templates_folder() {
        for good in ["deck/night.pptx", "deck/night-1.jpg", "a_b.docx"] {
            assert!(valid_path(good), "{good}");
        }
        for bad in ["", "../x", "a/../b", "/etc/passwd", "a//b", "a\\b", "http://x", ".hidden", "a b", "한"] {
            assert!(!valid_path(bad), "{bad}");
        }
    }
}
