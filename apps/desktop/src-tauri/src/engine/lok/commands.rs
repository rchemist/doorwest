//! Office 탭의 Tauri 명령. LOK은 엔진 도우미 프로세스(`helper.rs`)에만 올리고, 여기서는 요청을
//! 넘기고 답을 받는다(`client.rs`). 도우미는 예열하거나 첫 Office 문서를 열 때 띄운다.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager};

use super::client::{self, error_code, Client, Launch, Notice};
use super::office::{library, LokError, LokResult};
use super::profile;
use super::wire::{self, Input};

/// 개발 때 쓰는 설치본 자리(마지막 후보).
#[cfg(not(windows))]
pub(super) const DEFAULT_APP: &str = "/Applications/LibreOffice.app";
#[cfg(windows)]
pub(super) const DEFAULT_APP: &str = r"C:\Program Files\LibreOffice";
/// 앱에 담은 LibreOffice(배포 빌드가 넣는다): 맥은 `Contents/Resources` 아래, Windows는 실행 파일 곁.
#[cfg(not(windows))]
const BUNDLED_APP: &str = "../Resources/LibreOffice.app";
#[cfg(windows)]
const BUNDLED_APP: &str = "LibreOffice";
/// 다른 자리를 가리키는 환경 변수.
const APP_ENV: &str = "DOORWEST_LIBREOFFICE";

/// 웹뷰에 보내는 무효 영역·크기 변화 이벤트.
const EVENT: &str = "office-doc";
/// 엔진 도우미가 죽었다.
const STOPPED: &str = "office-engine-stopped";
/// 자료 폴더 아래, 띄운 도우미의 번호를 적는 폴더.
const PID_DIR: &str = "lok-helpers";

static CLIENT: OnceLock<Client> = OnceLock::new();

/// LibreOffice.app을 찾는 순서: 환경 변수 → `office.json` → 앱 번들 안 → 설치본.
fn app_path(data: &Path) -> PathBuf {
    resolve_app(
        std::env::var_os(APP_ENV).map(PathBuf::from),
        std::fs::read(data.join("office.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v["libreOfficeApp"].as_str().map(PathBuf::from)),
        bundled_app(),
    )
}

/// 앱에 LibreOffice가 담겨 있으면 그 자리.
fn bundled_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut app = exe.parent()?.to_path_buf();
    for part in Path::new(BUNDLED_APP) {
        if part == ".." {
            app.pop();
        } else {
            app.push(part);
        }
    }
    library(&app).exists().then_some(app)
}

fn resolve_app(env: Option<PathBuf>, config: Option<PathBuf>, bundled: Option<PathBuf>) -> PathBuf {
    env.or(config)
        .or(bundled)
        .unwrap_or_else(|| DEFAULT_APP.into())
}

/// 앱을 띄울 때(다른 스레드가 환경 변수를 읽기 전) 글꼴 설정을 지정하고(도우미가 물려받는다)
/// 지난 실행이 남긴 도우미를 치운다.
pub fn prepare_env(data: &Path) {
    client::clean_stale(&data.join(PID_DIR));
    let app = app_path(data);
    crate::log_dw(&format!("office app={}", app.display()));
    // Windows의 엔진은 시스템 글꼴을 바로 쓴다(fontconfig 없음).
    #[cfg(not(windows))]
    set_font_config(data, &app);
}

#[cfg(not(windows))]
fn set_font_config(data: &Path, app: &Path) {
    if std::env::var_os("FONTCONFIG_FILE").is_some() {
        return;
    }
    match profile::write_font_config(data, app, profile::own_fonts().as_deref()) {
        Ok(config) => std::env::set_var("FONTCONFIG_FILE", config),
        Err(e) => crate::log_dw(&format!("office font config failed: {e}")),
    }
}

/// 앱을 끝낼 때 도우미도 끝낸다.
pub fn shutdown() {
    if let Some(client) = CLIENT.get() {
        client.shutdown();
    }
}

fn client(app: &AppHandle) -> LokResult<&'static Client> {
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let data = app
        .path()
        .app_data_dir()
        .map_err(|_| LokError("io"))?
        .join("desktop");
    let launch = Launch {
        program: std::env::current_exe().map_err(|_| LokError("io"))?,
        args: vec![
            client::HELPER_ARG.into(),
            app_path(&data).into(),
            data.clone().into(),
        ],
        envs: profile::ENVS
            .iter()
            .map(|&(name, value)| (name.into(), value.into()))
            .collect(),
        pid_dir: data.join(PID_DIR),
    };
    let emitter = app.clone();
    Ok(CLIENT.get_or_init(|| {
        Client::new(launch, move |notice| {
            let sent = match notice {
                Notice::Doc(event) => emitter.emit(EVENT, event),
                Notice::Stopped { below } => {
                    emitter.emit(STOPPED, serde_json::json!({ "below": below }))
                }
            };
            if let Err(e) = sent {
                crate::log_dw(&format!("office event not sent: {e}"));
            }
        })
    }))
}

#[tauri::command]
pub async fn office_warm(app: AppHandle, formats: Vec<String>) {
    let mut modules = Vec::new();
    for format in formats {
        if !matches!(format.as_str(), "docx" | "xlsx" | "pptx") {
            crate::log_dw("office warm invalid format");
            return;
        }
        if !modules.contains(&format) {
            modules.push(format);
        }
    }
    if modules.is_empty() {
        return;
    }
    let start = std::time::Instant::now();
    let result = async {
        let data = app.path().app_data_dir().map_err(|e| e.to_string())?.join("desktop");
        if !library(&app_path(&data)).is_file() {
            return Ok(());
        }
        let connection = client(&app)
            .and_then(Client::connect)
            .map_err(|e| e.to_string())?;
        connection.warm(modules).await
    }
    .await;
    if let Err(error) = result {
        crate::log_dw(&format!("office warm failed: {error}"));
    }
    crate::log_dw(&format!("office warm ms={}", start.elapsed().as_millis()));
}

/// 열린 문서가 하나도 없었으면 `closed`.
fn running() -> LokResult<&'static Client> {
    CLIENT.get().ok_or(LokError("closed"))
}

/// 그 문서를 가진 도우미에게 요청하고 답을 기다린다.
async fn ask(
    key: u64,
    request: impl FnOnce(u64) -> wire::Request,
    data: Vec<u8>,
) -> Result<(Value, Vec<u8>), String> {
    let (connection, inner) = running()
        .and_then(|client| client.document(key))
        .map_err(|e| e.to_string())?;
    connection.request(&request(inner), data).wait().await
}

async fn value(key: u64, request: impl FnOnce(u64) -> wire::Request) -> LokResult<Value> {
    let (value, _) = ask(key, request, Vec::new())
        .await
        .map_err(|e| error_code(&e))?;
    Ok(value)
}

async fn bytes(key: u64, request: impl FnOnce(u64) -> wire::Request) -> LokResult<Response> {
    let (_, data) = ask(key, request, Vec::new())
        .await
        .map_err(|e| error_code(&e))?;
    Ok(Response::new(data))
}

/// 헤더에 실은 파일 이름(encodeURIComponent)을 되돌린다.
fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(b) = rest.next() {
        if b == b'%' {
            let hex = [rest.next()?, rest.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok()
}

/// 본문은 문서 바이트 그대로, 이름은 `x-name` 헤더. 돌려주는 값은 `{key, info}`.
#[tauri::command]
pub async fn office_open(app: AppHandle, request: Request<'_>) -> LokResult<Value> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err(LokError("bad_argument"));
    };
    let name = request
        .headers()
        .get("x-name")
        .and_then(|v| v.to_str().ok())
        .and_then(percent_decode)
        .ok_or(LokError("bad_argument"))?;
    let connection = client(&app)?.connect()?;
    let (mut opened, _) = connection
        .request(&wire::Request::Open { name }, bytes.clone())
        .wait()
        .await
        .map_err(|e| error_code(&e))?;
    let key = opened["key"].as_u64().ok_or(LokError("load_failed"))?;
    opened["key"] = connection.public_key(key).into();
    Ok(opened)
}

#[tauri::command]
pub async fn office_info(key: u64) -> LokResult<Value> {
    value(key, |key| wire::Request::Info { key }).await
}

#[tauri::command]
pub async fn office_set_part(key: u64, part: i32) -> LokResult<Value> {
    value(key, |key| wire::Request::SetPart { key, part }).await
}

#[tauri::command]
pub async fn office_set_view(key: u64, tile_twips: i32, visible: [i32; 4]) -> LokResult<()> {
    value(key, |key| wire::Request::SetView {
        key,
        tile_twips,
        visible,
    })
    .await?;
    Ok(())
}

/// 256×256 RGBA 원시 바이트.
#[tauri::command]
pub async fn office_tile(key: u64, part: i32, x: i32, y: i32, twips: i32) -> LokResult<Response> {
    bytes(key, |key| wire::Request::Tile {
        key,
        part,
        x,
        y,
        twips,
    })
    .await
}

const FORMATS: [&str; 9] = [
    "docx", "xlsx", "pptx", "odt", "ods", "odp", "csv", "txt", "html",
];

/// 저장 바이트. 화면은 이것을 문서 저장소의 저장·버전 흐름(`doc_save`)에 넘긴다.
#[tauri::command]
pub async fn office_export(key: u64, format: String) -> LokResult<Response> {
    if !FORMATS.contains(&format.as_str()) {
        return Err(LokError("bad_argument"));
    }
    bytes(key, |key| wire::Request::Export { key, format }).await
}

#[tauri::command]
pub async fn office_export_pdf(key: u64, path: String) -> LokResult<()> {
    if !Path::new(&path).is_absolute() {
        return Err(LokError("bad_argument"));
    }
    value(key, |key| wire::Request::ExportPdf { key, path }).await?;
    Ok(())
}

/// 화면에서 부를 수 있는 `.uno:` 명령. 파일 열기·매크로 같은 명령은 받지 않는다.
const UNO_COMMANDS: [&str; 32] = [
    "Undo",
    "Redo",
    "Modified",
    "SelectAll",
    "Copy",
    "Cut",
    "Paste",
    "Bold",
    "Italic",
    "Underline",
    "Strikeout",
    "CharFontName",
    "FontHeight",
    "Grow",
    "Shrink",
    "LeftPara",
    "CenterPara",
    "RightPara",
    "JustifyPara",
    "AlignLeft",
    "AlignHorizontalCenter",
    "AlignRight",
    "AlignBlock",
    "DefaultBullet",
    "DefaultNumbering",
    "IncrementIndent",
    "DecrementIndent",
    "InsertTable",
    "ExecuteSearch",
    "GoToCell",
    "GoToStartOfDoc",
    "Escape",
];

fn allowed(command: &str) -> bool {
    command
        .strip_prefix(".uno:")
        .is_some_and(|name| UNO_COMMANDS.contains(&name))
}

/// 입력을 엔진 줄에 세우고 바로 돌아간다. 동기 명령이라 부른 순서가 그대로 지켜진다.
#[tauri::command]
pub fn office_input(key: u64, inputs: Vec<Input>) -> LokResult<()> {
    if inputs
        .iter()
        .any(|input| matches!(input, Input::Uno { command, .. } if !allowed(command)))
    {
        return Err(LokError("bad_argument"));
    }
    let (connection, key) = running()?.document(key)?;
    connection.post(&wire::Request::Input { key, inputs })
}

#[tauri::command]
pub async fn office_copy(key: u64) -> LokResult<Value> {
    value(key, |key| wire::Request::Copy { key }).await
}

#[tauri::command]
pub async fn office_paste(key: u64, mime: String, data: String) -> LokResult<Value> {
    if mime != "text/html" && mime != "text/plain;charset=utf-8" {
        return Err(LokError("bad_argument"));
    }
    let (pasted, _) = ask(
        key,
        |key| wire::Request::Paste { key, mime },
        data.into_bytes(),
    )
    .await
    .map_err(|e| error_code(&e))?;
    Ok(pasted)
}

/// 글꼴 목록·시트 머리글의 JSON.
#[tauri::command]
pub async fn office_values(key: u64, command: String) -> LokResult<Value> {
    if command != ".uno:CharFontName" && !command.starts_with(".uno:ViewRowColumnHeaders?") {
        return Err(LokError("bad_argument"));
    }
    value(key, |key| wire::Request::Values { key, command }).await
}

/// 에이전트 도구 하나(MCP `doc_*`). `name`·`input`은 HWP studio 도구와 같은 모양이다.
#[tauri::command]
pub async fn office_agent(key: u64, name: String, input: Value, apply: bool) -> LokResult<Value> {
    value(key, |key| wire::Request::Agent {
        key,
        name,
        input,
        apply,
    })
    .await
}

/// 그림 바이트: 너비·높이·쪽·쪽 수(u32 LE 넷) 뒤에 RGBA. 범위 밖 쪽이면 그 까닭을 오류 글로.
#[tauri::command]
pub async fn office_render(key: u64, page: usize) -> Result<Response, String> {
    let (head, rgba) = ask(key, |key| wire::Request::Render { key, page }, Vec::new()).await?;
    let mut out = Vec::with_capacity(16 + rgba.len());
    for at in 0..4 {
        out.extend_from_slice(&(head[at].as_u64().unwrap_or(0) as u32).to_le_bytes());
    }
    out.extend_from_slice(&rgba);
    Ok(Response::new(out))
}

/// 새 빈 DOCX·XLSX·PPTX.
#[tauri::command]
pub async fn office_blank(app: AppHandle, format: String) -> LokResult<Response> {
    let connection = client(&app)?.connect()?;
    let (_, data) = connection
        .request(&wire::Request::Blank { format }, Vec::new())
        .wait()
        .await
        .map_err(|e| error_code(&e))?;
    Ok(Response::new(data))
}

/// 죽은 도우미의 문서는 이미 닫혔다.
#[tauri::command]
pub async fn office_close(key: u64) -> LokResult<()> {
    let _ = value(key, |key| wire::Request::Close { key }).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{allowed, percent_decode, resolve_app, Input, DEFAULT_APP};

    #[test]
    fn inputs_match_the_screen_contract() {
        let inputs: Vec<Input> = serde_json::from_str(
            r#"[{"type":"key","char":97,"code":0},{"type":"text","end":true,"text":"한"},
                {"type":"mouse","kind":0,"x":1,"y":2,"count":1,"buttons":1,"modifier":0},
                {"type":"uno","command":".uno:Bold"}]"#,
        )
        .unwrap();
        assert_eq!(inputs.len(), 4);
        assert!(allowed(".uno:GoToCell") && allowed(".uno:GoToStartOfDoc"));
        assert!(allowed(".uno:Bold") && !allowed(".uno:Open") && !allowed("macro:///x"));
    }

    #[test]
    fn header_names_round_trip() {
        assert_eq!(
            percent_decode("%ED%95%9C%20a.docx").as_deref(),
            Some("한 a.docx")
        );
        assert_eq!(percent_decode("%E"), None);
    }

    #[test]
    fn lookup_order_is_env_config_bundled_installed() {
        let p = |s: &str| Some(PathBuf::from(s));
        assert_eq!(resolve_app(p("/e"), p("/c"), p("/b")), PathBuf::from("/e"));
        assert_eq!(resolve_app(None, p("/c"), p("/b")), PathBuf::from("/c"));
        assert_eq!(resolve_app(None, None, p("/b")), PathBuf::from("/b"));
        assert_eq!(resolve_app(None, None, None), PathBuf::from(DEFAULT_APP));
    }
}
