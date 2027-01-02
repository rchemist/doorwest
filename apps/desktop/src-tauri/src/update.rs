//! 새 버전 확인과 설치. 화면 흐름은 update.ts가 맡는다.
//!
//! 확인은 공개 저장소의 작은 파일(`updates/mac.json`·`updates/windows.json`) 하나를 읽는 것뿐이고 문서나
//! 사용자 정보는 보내지 않는다. 받은 파일은 tauri.conf.json의 공개 키로 서명을 확인해야 설치된다. 서명에는
//! 버전도 묶여 있어 옛 판을 새 버전이라고 속일 수 없다(requireSignedVersion).

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::log_dw;

const MANIFEST: &str = if cfg!(windows) {
    "https://raw.githubusercontent.com/rchemist/doorwest/main/updates/windows.json"
} else {
    "https://raw.githubusercontent.com/rchemist/doorwest/main/updates/mac.json"
};
const PROGRESS: &str = "update-progress";

/// 확인한 새 버전과, 받아서 서명까지 확인한 내용.
#[derive(Default)]
pub struct Found(Mutex<(Option<Update>, Option<Vec<u8>>)>);

#[derive(Serialize, Clone)]
struct Progress {
    done: u64,
    total: Option<u64>,
}

fn failed(step: &str, error: impl std::fmt::Display) -> String {
    log_dw(&format!("update {step} failed: {error}"));
    step.to_string()
}

/// 시험용 앱은 확인할 주소와 공개 키를 환경 변수로 받는다. 배포 빌드에는 없다.
fn test_override(name: &str) -> Option<String> {
    if cfg!(feature = "drive") {
        std::env::var(name).ok()
    } else {
        None
    }
}

/// 새 버전이 있으면 그 번호.
#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Option<String>, String> {
    let url = test_override("DW_UPDATE_URL").unwrap_or_else(|| MANIFEST.into());
    let handle = app.clone();
    let mut builder = app
        .updater_builder()
        .endpoints(vec![url.parse().map_err(|e| failed("check", e))?])
        .map_err(|e| failed("check", e))?
        .timeout(Duration::from_secs(20))
        // Windows는 설치 파일을 띄우고 이 프로세스를 곧장 끝내 RunEvent::Exit가 오지 않는다.
        .on_before_exit(move || crate::stop_helpers(&handle));
    if let Some(key) = test_override("DW_UPDATE_KEY") {
        builder = builder.pubkey(key);
    }
    let update = builder
        .build()
        .map_err(|e| failed("check", e))?
        .check()
        .await
        .map_err(|e| failed("check", e))?;
    let version = update.as_ref().map(|u| u.version.clone());
    log_dw(&format!("update check found={version:?}"));
    let state = app.state::<Found>();
    let mut found = state.0.lock().unwrap();
    // 서명까지 확인해 받아 둔 것과 같은 버전이면 그대로 쓴다. 아니면 늘 방금 읽은 주소와 서명으로 바꾼다.
    let same = found.0.as_ref().map(|u| &u.version) == version.as_ref();
    if !(same && found.1.is_some()) {
        *found = (update, None);
    }
    Ok(version)
}

/// 새 버전을 받고 서명을 확인해 둔다. 진행은 `update-progress`로 알린다.
#[tauri::command]
pub async fn update_download(app: AppHandle) -> Result<(), String> {
    let state = app.state::<Found>();
    let update = {
        let found = state.0.lock().unwrap();
        if found.1.is_some() {
            return Ok(());
        }
        found.0.clone().ok_or_else(|| failed("download", "nothing found"))?
    };
    let (mut done, mut told) = (0u64, 0u64);
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                // 1MB마다 한 번만 알린다.
                if done - told >= 1 << 20 || Some(done) == total {
                    told = done;
                    let _ = app.emit(PROGRESS, Progress { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| failed("download", e))?;
    log_dw(&format!("update downloaded bytes={}", bytes.len()));
    let mut found = state.0.lock().unwrap();
    if found.0.as_ref().map(|u| &u.version) == Some(&update.version) {
        found.1 = Some(bytes);
    }
    Ok(())
}

/// 받아 둔 새 버전을 설치하고 다시 켠다. 저장할지는 화면이 먼저 묻는다. 성공하면 돌아오지 않는다.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    let (update, bytes) = {
        let state = app.state::<Found>();
        let found = state.0.lock().unwrap();
        match &*found {
            (Some(update), Some(bytes)) => (update.clone(), bytes.clone()),
            _ => return Err(failed("install", "nothing downloaded")),
        }
    };
    log_dw(&format!("update install version={}", update.version));
    // 관리자 암호를 물을 수 있어 메인 스레드를 막지 않는 곳에서 한다.
    tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| failed("install", e))?
        .map_err(|e| failed("install", e))?;
    app.restart()
}
