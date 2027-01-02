//! 도어웨스트 맥 작업대(W0): 창·메뉴·문서 저장소·⌘S 원본 저장·버전.
//!
//! 문서 저장 로직은 store.rs(순수 Rust, cargo test), 네이티브 껍데기는 shell.rs(메뉴·열기 길),
//! 이 파일은 앱 조립과 웹뷰 명령만 둔다.

mod agent;
mod convert;
mod drafts;
#[cfg(feature = "drive")]
mod drive;
mod engine;
mod glm;
mod google;
mod home;
mod local;
mod mcp;
mod print;
mod proc;
#[cfg(target_os = "macos")]
mod quit;
#[cfg(windows)]
mod session_end;
mod shell;
mod store;
mod templates;
mod update;
mod webview;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use tauri::ipc::Response;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::DialogExt;

use engine::lok;
use store::{DocRecord, Entry, Store, StoreError, StoreResult};

/// 앱 상태: 문서 저장소(공유)와 "저장하지 않은 탭이 있나" 표시.
pub struct AppState {
    pub store: Arc<Store>,
    pub unsaved: AtomicBool,
    /// 같은 실행 안에서 여러 명령이 recent.json을 동시에 쓰지 않게 줄 세운다.
    pub recent_lock: Arc<Mutex<()>>,
}

/// 스모크 시험·진단용 표준 오류 로그(DW 접두어).
pub fn log_dw(msg: &str) {
    eprintln!("DW {}", msg);
}

/// 무거운 파일 입출력은 spawn_blocking으로 백그라운드 스레드에서 돌린다.
async fn run_io<T, F>(app: AppHandle, f: F) -> Result<T, StoreError>
where
    F: FnOnce(&Store) -> StoreResult<T> + Send + 'static,
    T: Send + 'static,
{
    let store = app.state::<AppState>().store.clone();
    let recent_lock = app.state::<AppState>().recent_lock.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = recent_lock.lock().unwrap();
        f(&store)
    })
    .await
    .map_err(|_| StoreError("io"))?
}

// ── 명령: 문서 ─────────────────────────────────────────────
#[tauri::command]
async fn doc_open_path(app: AppHandle, path: String) -> Result<DocRecord, StoreError> {
    let rec = run_io(app.clone(), move |store| store.open_path(&path)).await?;
    log_dw(&format!("doc_open path={} id={}", rec.path, rec.id));
    Ok(rec)
}

/// 원시 바이트로 돌려준다(웹뷰에서 ArrayBuffer로 받는다).
#[tauri::command]
async fn doc_read(app: AppHandle, id: String) -> Result<Response, StoreError> {
    let bytes = run_io(app, move |store| store.read(&id)).await?;
    Ok(Response::new(bytes))
}

/// 도움말 > 오픈소스 라이선스. 번들에 든 NOTICE, LibreOffice 고지(출처·판), Rust 크레이트 고지를 이어 돌려준다.
#[tauri::command]
fn licenses_text(app: AppHandle) -> Result<String, String> {
    let dir = app
        .path()
        .resource_dir()
        .map_err(|_| "io".to_string())?
        .join("licenses");
    let mut text = std::fs::read_to_string(dir.join("NOTICE.txt")).map_err(|_| "missing".to_string())?;
    if let Ok(lo) = std::fs::read_to_string(dir.join("LibreOffice/SOURCE.txt")) {
        text.push_str("\n\n");
        text.push_str(&lo);
        text.push_str(&format!("\n{}\n", dir.join("LibreOffice").display()));
    }
    if let Ok(crates) = std::fs::read_to_string(dir.join("rust.md")) {
        text.push_str("\n\n");
        text.push_str(&crates);
    }
    Ok(text)
}

/// 저장(source: save·ai·restore). 원본 경로에 원자적으로 쓰고 버전을 더한다.
#[tauri::command]
async fn doc_save(
    app: AppHandle,
    id: String,
    source: String,
    b64: String,
) -> Result<(), StoreError> {
    let bytes = decode_b64(&b64)?;
    run_io(app, move |store| store.save(&id, &bytes, &source)).await
}

/// 연 파일이 밖에서 바뀌었는지(창을 다시 볼 때).
#[tauri::command]
async fn doc_check(app: AppHandle, id: String) -> Result<(), StoreError> {
    run_io(app, move |store| store.check(&id)).await
}

/// 내 내용을 버전에만 남긴다(바뀐 파일을 다시 열기 전).
#[tauri::command]
async fn doc_keep(app: AppHandle, id: String, b64: String) -> Result<(), StoreError> {
    let bytes = decode_b64(&b64)?;
    run_io(app, move |store| store.keep(&id, &bytes)).await
}

/// 방금 저장이 받은 원본을 새로 보관했는지(한 번만 true).
#[tauri::command]
async fn original_news(app: AppHandle, id: String) -> Result<bool, StoreError> {
    run_io(app, move |store| Ok(store.original_news(&id))).await
}

/// 받은 원본에는 암호가 있었는데 지금 파일에는 없어 다시 걸기를 권할 문서인지.
#[tauri::command]
async fn doc_relock_offer(app: AppHandle, id: String) -> Result<bool, StoreError> {
    run_io(app, move |store| store.relock_offer(&id)).await
}

/// 그 권유를 이 문서에는 다시 하지 않는다.
#[tauri::command]
async fn doc_relock_dismiss(app: AppHandle, id: String) -> Result<(), StoreError> {
    run_io(app, move |store| store.relock_dismiss(&id)).await
}

#[tauri::command]
async fn doc_save_as(
    app: AppHandle,
    id: String,
    new_path: String,
    source: String,
    b64: String,
) -> Result<DocRecord, StoreError> {
    let bytes = decode_b64(&b64)?;
    run_io(app, move |store| store.save_as(&id, &new_path, &bytes, &source)).await
}

/// 경로가 없던 새 문서의 첫 저장.
#[tauri::command]
async fn doc_save_new(
    app: AppHandle,
    new_path: String,
    source: String,
    b64: String,
) -> Result<DocRecord, StoreError> {
    let bytes = decode_b64(&b64)?;
    run_io(app, move |store| store.save_new(&new_path, &bytes, &source)).await
}

// ── 명령: 버전 ─────────────────────────────────────────────
#[tauri::command]
async fn history_list(app: AppHandle, id: String) -> Result<Vec<Entry>, StoreError> {
    run_io(app, move |store| store.history(&id)).await
}

#[tauri::command]
async fn history_read(app: AppHandle, id: String, entry: String) -> Result<Response, StoreError> {
    let bytes = run_io(app, move |store| store.entry_read(&id, &entry)).await?;
    Ok(Response::new(bytes))
}

#[tauri::command]
async fn history_save(app: AppHandle, id: String, entry: String, new_path: String) -> Result<(), StoreError> {
    run_io(app, move |store| store.entry_save(&id, &entry, &new_path)).await
}

#[tauri::command]
async fn history_name(app: AppHandle, id: String, entry: String, name: String) -> Result<(), StoreError> {
    run_io(app, move |store| store.set_name(&id, &entry, &name)).await
}

/// `b64`가 없으면 파일 내용에 이름을 붙인다.
#[tauri::command]
async fn history_name_current(app: AppHandle, id: String, name: String, b64: Option<String>) -> Result<(), StoreError> {
    let bytes = b64.map(|b| decode_b64(&b)).transpose()?;
    run_io(app, move |store| store.name_current(&id, bytes.as_deref(), &name)).await
}

/// 되돌리기. 돌려주는 id는 되돌리기 전 내용이다.
#[tauri::command]
async fn history_restore(app: AppHandle, id: String, entry: String, b64: Option<String>) -> Result<String, StoreError> {
    let bytes = b64.map(|b| decode_b64(&b)).transpose()?;
    run_io(app, move |store| store.restore(&id, &entry, bytes.as_deref())).await
}

/// 그 버전과 지금 문서를 견준다. 실패는 `{code}`(dw-compare의 것, 저장소 실패는 저장소의 것)다.
/// 견주는 일은 최근 목록 잠금 밖의 별도 스레드에서 한다.
#[tauri::command]
async fn history_compare(
    app: AppHandle,
    id: String,
    entry: String,
    b64: Option<String>,
    // 암호 문서를 읽을 때만 쓴다. 기록하지 않는다.
    password: Option<String>,
) -> Result<dw_compare::Report, serde_json::Value> {
    let failed = |code: &str| serde_json::json!({ "code": code });
    let bytes = b64.map(|b| decode_b64(&b)).transpose().map_err(|e| failed(e.0))?;
    let (old, new, kind) = run_io(app, move |store| store.compare_pair(&id, &entry, bytes.as_deref()))
        .await
        .map_err(|e| failed(e.0))?;
    let kind = match kind.as_str() {
        "hwp" => dw_compare::Kind::Hwp,
        "hwpx" => dw_compare::Kind::Hwpx,
        "docx" => dw_compare::Kind::Docx,
        "xlsx" => dw_compare::Kind::Xlsx,
        "pptx" => dw_compare::Kind::Pptx,
        _ => return Err(failed("wrongKind")),
    };
    tauri::async_runtime::spawn_blocking(move || match password {
        Some(password) => dw_compare::compare_unlocking(&old, &new, kind, &password),
        None => dw_compare::compare(&old, &new, kind),
    })
    .await
    .map_err(|_| failed("internal"))?
    .map_err(|e| {
        log_dw(&format!("compare failed: {:?} {}", e.code, e.detail));
        serde_json::to_value(&e).unwrap_or_else(|_| failed("internal"))
    })
}

#[tauri::command]
async fn history_delete(app: AppHandle, id: String, entries: Vec<String>) -> Result<(), StoreError> {
    run_io(app, move |store| store.delete_entries(&id, &entries)).await
}

// ── 명령: 최근 목록 ────────────────────────────────────────
#[tauri::command]
async fn recent_list(app: AppHandle) -> Result<Vec<DocRecord>, StoreError> {
    let list = run_io(app, |store| Ok(store.recent_list())).await?;
    log_dw(&format!("recent_list n={}", list.len()));
    Ok(list)
}

#[tauri::command]
async fn recent_remove(app: AppHandle, id: String) -> Result<(), StoreError> {
    run_io(app, move |store| store.recent_remove(&id)).await
}

// ── 명령: 껍데기 ───────────────────────────────────────────
/// 웹뷰가 뜨기 전에 도착한 열기 요청(Finder·끌어 놓기)을 몰아 준다.
#[tauri::command]
async fn pending_open_paths() -> Vec<String> {
    shell::take_pending_open_paths()
}

/// 사이드바 열기 단추용 시스템 패널(지원 형식 걸러기). 고른 파일 경로들.
#[tauri::command]
async fn open_dialog(app: AppHandle) -> Result<Vec<String>, StoreError> {
    // 시험용 빌드: 사람의 화면에 패널을 띄우지 않고 정해 둔 파일을 고른 것으로 한다.
    #[cfg(feature = "drive")]
    if let Ok(path) = std::env::var("DW_DRIVE_PICK") {
        return Ok(vec![path]);
    }
    let filter_name = if shell::is_ko() {
        "문서"
    } else {
        "Documents"
    };
    tauri::async_runtime::spawn_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .add_filter(filter_name, &shell::supported_exts())
            .blocking_pick_files();
        Ok(picked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect())
    })
    .await
    .map_err(|_| StoreError("io"))?
}

/// 내보낸 사본 쓰기. 열린 문서의 기록·버전·최근 목록은 건드리지 않는다.
#[tauri::command]
async fn export_write(app: AppHandle, path: String, b64: String) -> Result<(), StoreError> {
    let bytes = decode_b64(&b64)?;
    run_io(app, move |store| store.export(&path, &bytes)).await
}

// ── 명령: 저장 패널 ────────────────────────────────────────
/// 다른 이름으로 저장 패널. 고른 자리(취소면 None). `dir` 은 처음 열 폴더(문서 폴더).
#[tauri::command]
async fn save_dialog(
    app: AppHandle,
    name: String,
    dir: Option<String>,
    ext: Option<String>,
) -> Result<Option<String>, StoreError> {
    let filter_name = if shell::is_ko() {
        "문서"
    } else {
        "Documents"
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .set_file_name(&name);
        // 형식을 골랐으면 그 확장자만 받는다.
        dialog = match &ext {
            Some(ext) => dialog.add_filter(ext.to_uppercase(), &[ext.as_str()]),
            None => dialog.add_filter(filter_name, shell::supported_exts()),
        };
        if let Some(dir) = start_dir(&dir) {
            dialog = dialog.set_directory(dir);
        }
        Ok(dialog
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| typed_path(p).to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| StoreError("io"))?
}

/// 웹뷰의 진단 한 줄(로딩 시간 등)을 같은 DW 로그로 남긴다.
#[tauri::command]
fn dw_log(msg: String) {
    log_dw(&msg);
}

/// 저장 패널의 이름 칸에 전체 경로(`/a/b/x.pdf`)를 치면 macOS가 `/`를 `:`로 바꿔 `:a:b:x.pdf`라는
/// 이름의 파일이 생긴다(시스템 패널의 동작). 이름이 `:`로 시작하면 쓴 사람이 절대 경로를 친 것이므로
/// `:`를 `/`로 되돌려 그 경로로 쓴다.
fn typed_path(picked: std::path::PathBuf) -> std::path::PathBuf {
    let name = picked
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.starts_with(':') {
        return std::path::PathBuf::from(name.replace(':', "/"));
    }
    picked
}

/// 패널이 처음 열 폴더: 문서가 있는 폴더(없으면 패널 기본값).
fn start_dir(dir: &Option<String>) -> Option<std::path::PathBuf> {
    dir.as_deref()
        .map(std::path::PathBuf::from)
        .filter(|d| d.is_dir())
}

/// PDF로 내보낼 경로를 묻는다(취소면 None). `dir` 은 처음 열 폴더(문서 폴더).
#[tauri::command]
async fn pdf_save_dialog(
    app: AppHandle,
    name: String,
    dir: Option<String>,
) -> Result<Option<String>, StoreError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .add_filter("PDF", &["pdf"])
            .set_file_name(&name);
        if let Some(dir) = start_dir(&dir) {
            dialog = dialog.set_directory(dir);
        }
        Ok(dialog
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| typed_path(p).to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| StoreError("io"))?
}

/// 탭 더티 상태 변화를 네이티브에 알린다(창 닫기 물음 판정에 쓴다).
#[tauri::command]
async fn set_unsaved(app: AppHandle, any: bool) -> Result<(), StoreError> {
    app.state::<AppState>()
        .unsaved
        .store(any, Ordering::Relaxed);
    Ok(())
}

/// 저장 여부를 이미 정했을 때(웹 확인 창에서 고른 뒤) 창을 그대로 닫는다.
#[tauri::command]
async fn close_window(app: AppHandle) -> Result<(), StoreError> {
    if let Some(window) = app.get_webview_window("main") {
        window.destroy().map_err(|_| StoreError("io"))?;
    }
    Ok(())
}

fn decode_b64(b64: &str) -> Result<Vec<u8>, StoreError> {
    base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| StoreError("io"))
}

/// 앱이 띄운 것들을 끝낸다(앱이 끝나기 바로 앞).
fn stop_helpers(app: &AppHandle) {
    agent::stop(app);
    mcp::stop(app);
    lok::shutdown();
}

// ── 조립 ───────────────────────────────────────────────────
/// `--mcp-stdio`: 창과 Tauri 없이 MCP stdio를 실행 중인 앱에 잇는다(src/mcp/relay.rs).
pub fn run_mcp_stdio() -> i32 {
    mcp::relay::run()
}

/// `--lok-helper`: 문서 엔진 도우미(src/engine/lok/helper.rs).
pub fn run_lok_helper(args: impl IntoIterator<Item = std::ffi::OsString>) -> i32 {
    let mut args = args.into_iter().map(std::path::PathBuf::from);
    let (Some(app), Some(data)) = (args.next(), args.next()) else {
        return 2;
    };
    lok::run_helper(app, data)
}

pub const LOK_HELPER_ARG: &str = lok::HELPER_ARG;
pub const LOCAL_AGENT_ARG: &str = local::AGENT_ARG;

/// `--local-agent`: 모델 서버와 이야기하는 에이전트(src/local).
pub fn run_local_agent() -> i32 {
    local::run_agent()
}

fn context() -> tauri::Context {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(feature = "drive")]
    drive::separate(&mut context);
    context
}

pub fn run() {
    webview::prepare_env();
    let builder = tauri::Builder::default();
    // 하나만 띄운다. 첫 플러그인이어야 두 번째 실행이 아무것도 만들기 전에 끝난다.
    // `--mcp-stdio`·`--lok-helper`는 main.rs가 먼저 갈라 여기까지 오지 않는다.
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        shell::on_launched_with(
            app,
            args.into_iter()
                .skip(1)
                .map(|a| std::path::Path::new(&cwd).join(a).into_os_string()),
        );
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Found::default())
        .manage(google::Session::default())
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                webview::keep_running_when_hidden(&window);
                // 개발 빌드에서만: 밝은·어두운 화면을 시스템 설정과 무관하게 확인한다(DW_THEME=light|dark).
                #[cfg(debug_assertions)]
                match std::env::var("DW_THEME").as_deref() {
                    Ok("light") => drop(window.set_theme(Some(tauri::Theme::Light))),
                    Ok("dark") => drop(window.set_theme(Some(tauri::Theme::Dark))),
                    _ => {}
                }
            }
            let root = app.path().app_data_dir()?.join("desktop");
            lok::prepare_env(&root);
            let store = Store::new(root.clone());
            home::forget_old_thumbs(&root);
            app.manage(drafts::Drafts::new(&root));
            log_dw(&format!(
                "boot data_root={} recent={}",
                root.display(),
                store.recent_list().len()
            ));
            app.manage(AppState {
                store: Arc::new(store),
                unsaved: AtomicBool::new(false),
                recent_lock: Arc::new(Mutex::new(())),
            });
            #[cfg(target_os = "macos")]
            quit::guard(app.handle());
            #[cfg(windows)]
            session_end::guard(app.handle());
            // 탐색기에서 연 파일은 실행 인자로 온다.
            #[cfg(windows)]
            shell::on_launched_with(app.handle(), std::env::args_os().skip(1));
            shell::build_menu(app)?;
            app.on_menu_event(|app, event| shell::handle_menu(app, event));
            // MCP가 뜨지 못해도 편집기는 그대로 쓴다.
            if let Err(e) = mcp::start(app.handle()) {
                log_dw(&format!("mcp start failed: {e}"));
            }
            if let Err(e) = agent::start(app.handle()) {
                log_dw(&format!("agent start failed: {e}"));
            }
            if let Err(e) = glm::start(app.handle()) {
                log_dw(&format!("glm start failed: {e}"));
            }
            #[cfg(feature = "drive")]
            drive::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            convert::convert_hwp_to_docx,
            convert::convert_docx_to_hwpx,
            templates::templates_catalog,
            templates::template_file,
            templates::template_fill,
            google::google_ready,
            google::google_sign_in,
            google::google_cancel,
            google::google_fetch,
            google::google_upload,
            google::google_sign_out,
            doc_open_path,
            licenses_text,
            doc_read,
            doc_save,
            doc_check,
            doc_keep,
            original_news,
            doc_relock_offer,
            doc_relock_dismiss,
            doc_save_as,
            export_write,
            drafts::draft_write,
            drafts::draft_import,
            drafts::draft_list,
            drafts::draft_read,
            drafts::draft_claim,
            drafts::draft_release,
            drafts::draft_remove,
            history_list,
            history_read,
            history_save,
            history_name,
            history_name_current,
            history_restore,
            history_compare,
            history_delete,
            recent_list,
            recent_remove,
            pending_open_paths,
            open_dialog,
            save_dialog,
            pdf_save_dialog,
            doc_save_new,
            dw_log,
            home::home_thumb_save,
            home::home_thumb_read,
            home::home_thumb_lock,
            home::home_view_set,
            home::home_facts,
            home::home_exists,
            home::home_reveal,
            home::open_link,
            home::about_info,
            home::default_handler_status,
            home::default_handler_set,
            print::print_document,
            print::print_office,
            print::print_pdf_bytes,
            webview::native_paste,
            shell::menu_set,
            set_unsaved,
            close_window,
            mcp::mcp_ready,
            mcp::mcp_reply,
            mcp::mcp_permission_answer,
            mcp::mcp_existing_path,
            mcp::mail_thread,
            mcp::mail_bind,
            mcp::mcp_agents_status,
            mcp::mcp_agent_connect,
            mcp::mcp_agent_disconnect,
            agent::agent_status,
            agent::agent_send,
            agent::agent_attach_pick,
            agent::agent_attach_inspect,
            agent::agent_interrupt,
            agent::agent_answer,
            agent::agent_stop,
            agent::agent_open_terminal,
            agent::agent_profiles,
            agent::agent_profile_add,
            agent::agent_profile_remove,
            agent::agent_journal,
            agent::agent_trust_status,
            agent::agent_trust_set,
            agent::term::term_start,
            agent::term::term_write,
            agent::term::term_resize,
            agent::term::term_stop,
            glm::glm_settings,
            glm::glm_key_add,
            glm::glm_key_remove,
            glm::glm_models_set,
            local::servers::local_models,
            local::servers::local_models_found,
            local::servers::local_models_at,
            local::servers::local_model_add,
            local::servers::local_model_remove,
            lok::office_open,
            lok::office_info,
            lok::office_set_part,
            lok::office_set_view,
            lok::office_tile,
            lok::office_export,
            lok::office_export_pdf,
            lok::office_input,
            lok::office_copy,
            lok::office_paste,
            lok::office_values,
            lok::office_close,
            lok::office_agent,
            lok::office_render,
            lok::office_warm,
            lok::office_blank,
            update::update_check,
            update::update_download,
            update::update_install,
            #[cfg(feature = "drive")]
            drive::drive_out
        ])
        .build(context())
        .expect("error while building tauri application")
        .run(|_app, event| match &event {
            RunEvent::Exit => stop_helpers(_app),
            // Finder 열기·더블클릭(앱 뜰 때 포함).
            #[cfg(target_os = "macos")]
            RunEvent::Opened { urls } => shell::on_opened(_app, urls),
            // 창에 끌어 놓은 파일.
            RunEvent::WindowEvent {
                event: WindowEvent::DragDrop(DragDropEvent::Drop { paths, position }),
                ..
            } => shell::on_dropped(_app, paths, (position.x, position.y)),
            // 저장하지 않은 탭이 있으면 웹뷰에 물어본다(웹 확인 창: 저장/저장 안 함/취소).
            RunEvent::WindowEvent {
                event: WindowEvent::CloseRequested { api, .. },
                ..
            } => {
                if _app.state::<AppState>().unsaved.load(Ordering::Relaxed) {
                    api.prevent_close();
                    log_dw("close requested with unsaved tabs — asking webview");
                    if let Err(e) = _app.emit("close-request", ()) {
                        log_dw(&format!("emit close-request failed: {e}"));
                    }
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod dialog_tests {
    use super::*;
    #[cfg(unix)]
    use std::path::PathBuf;

    #[cfg(unix)]
    #[test]
    fn a_path_typed_into_the_name_field_is_restored() {
        let typed = PathBuf::from("/Users/a/Documents/:var:folders:ab:T:out:proposal.pdf");
        assert_eq!(
            typed_path(typed),
            PathBuf::from("/var/folders/ab/T/out/proposal.pdf")
        );
        let plain = PathBuf::from("/Users/a/Documents/proposal.pdf");
        assert_eq!(typed_path(plain.clone()), plain);
    }

    #[test]
    fn the_panel_opens_in_an_existing_folder_only() {
        assert_eq!(start_dir(&None), None);
        assert_eq!(start_dir(&Some("/definitely/not/here".into())), None);
        let tmp = std::env::temp_dir();
        assert_eq!(start_dir(&Some(tmp.to_string_lossy().into_owned())), Some(tmp));
    }
}

#[cfg(test)]
mod permission_tests {
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
    use tauri::webview::InvokeRequest;

    /// 제목 막대를 끌면 Tauri가 이 명령을 부른다. 권한 파일이 막으면 창이 움직이지 않는다.
    #[test]
    fn the_main_window_may_be_dragged() {
        let mut context = tauri::generate_context!(test = true);
        context.config_mut().app.windows.clear();
        let app = mock_builder().build(context).unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let url = if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" };
        let answer = get_ipc_response(
            &window,
            InvokeRequest {
                cmd: "plugin:window|start_dragging".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        );
        assert!(answer.is_ok(), "{answer:?}");
    }
}
