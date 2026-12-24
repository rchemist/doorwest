//! 네이티브 껍데기: 메뉴(한국어·영어 따라 감), 파일 열기 길(Finder·끌어 놓기·열기 패널),
//! 웹뷰가 뜨기 전에 온 열기 요청의 대기 줄.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::json;
#[cfg(not(windows))]
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
#[cfg(target_os = "macos")]
use tauri::Url;
use tauri::{App, AppHandle, Emitter};
use tauri_plugin_dialog::DialogExt;

use crate::log_dw;

/// 지원 형식(열기 패널 걸러기). DocRecord.kind와 맞춘다.
const SUPPORTED_EXTS: [&str; 12] = [
    "hwp", "hwpx", "pdf", "docx", "doc", "xlsx", "xls", "pptx", "ppt", "odt", "ods", "odp",
];

/// 명령(open_dialog·save_dialog)이 쓰는 걸러기 목록.
pub fn supported_exts() -> &'static [&'static str] {
    &SUPPORTED_EXTS
}

/// 시스템 언어가 한국어인가(GUI 프로세스는 LANG이 비어 있으므로 시스템 로케일을 본다).
pub fn is_ko() -> bool {
    sys_locale::get_locale()
        .map(|l| l.to_ascii_lowercase().starts_with("ko"))
        .unwrap_or(false)
}

/// 두 언어 문구를 고른다.
pub(crate) fn l(ko: &'static str, en: &'static str) -> &'static str {
    if is_ko() {
        ko
    } else {
        en
    }
}

// ── 열기 요청 대기 줄 ───────────────────────────────────────
// 웹뷰가 부팅 전(Finder로 곧장 열기 등)에 온 요청은 여기에 쌓고,
// 웹 화면이 `pending_open_paths`를 부르면 몰아 준다.
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WEB_READY: AtomicBool = AtomicBool::new(false);

/// 열 경로를 웹뷰로 보내거나(뜬 뒤) 대기 줄에 쌓는다(뜨기 전).
pub fn deliver_open_paths(app: &AppHandle, mut paths: Vec<PathBuf>) {
    paths.retain(|p| p.is_file());
    if paths.is_empty() {
        return;
    }
    let str_paths: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    log_dw(&format!("open-paths n={} ready={}", str_paths.len(), WEB_READY.load(Ordering::Relaxed)));
    if WEB_READY.load(Ordering::Relaxed) {
        if let Err(e) = app.emit("open-paths", &str_paths) {
            log_dw(&format!("emit open-paths failed: {e}"));
            PENDING.lock().unwrap().extend(str_paths);
        }
    } else {
        PENDING.lock().unwrap().extend(str_paths);
    }
}

/// 웹 화면 부팅 명령: 줄에 쌓인 열기 요청을 몰아 주고, 이제부터는 곧장 이벤트로 보낸다.
pub fn take_pending_open_paths() -> Vec<String> {
    WEB_READY.store(true, Ordering::Relaxed);
    std::mem::take(&mut PENDING.lock().unwrap())
}

/// 탐색기에서 두 번 클릭한 파일(실행 인자 가운데 있는 파일만).
#[cfg(windows)]
pub fn on_launched_with(app: &AppHandle, args: impl Iterator<Item = std::ffi::OsString>) {
    deliver_open_paths(app, args.map(PathBuf::from).filter(|p| p.is_file()).collect());
}

/// Finder "다음으로 열기"·더블클릭(`RunEvent::Opened`, 앱 뜰 때도 온다).
#[cfg(target_os = "macos")]
pub fn on_opened(app: &AppHandle, urls: &[Url]) {
    let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
    deliver_open_paths(app, paths);
}

/// 창에 끌어 놓기(`WindowEvent::DragDrop`의 Drop). 어디에 놓았는지(macOS는 창 기준 논리
/// 좌표)에 따라 할 일이 다르므로 뜬 뒤에는 웹뷰가 가른다.
pub fn on_dropped(app: &AppHandle, paths: &[PathBuf], (x, y): (f64, f64)) {
    let files: Vec<String> = paths
        .iter()
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if files.is_empty() {
        return;
    }
    let dropped = json!({ "paths": files, "x": x, "y": y });
    if !WEB_READY.load(Ordering::Relaxed) || app.emit("files-dropped", dropped).is_err() {
        deliver_open_paths(app, paths.to_vec());
    }
}

// ── 메뉴 ───────────────────────────────────────────────────
/// 웹 화면(menu-model.ts)이 만든 메뉴 한 줄. 구분선은 null로 온다.
#[derive(serde::Deserialize)]
#[cfg_attr(windows, allow(dead_code))]
pub struct MenuNode {
    id: String,
    label: String,
    enabled: bool,
    #[serde(default)]
    checked: bool,
    accel: Option<String>,
    system: Option<String>,
    children: Option<Vec<Option<MenuNode>>>,
}

#[derive(serde::Deserialize)]
#[cfg_attr(windows, allow(dead_code))]
pub struct MenuSpec {
    label: String,
    items: Vec<Option<MenuNode>>,
}

/// Windows에는 네이티브 메뉴를 두지 않는다. 웹뷰에 초점이 있으면 그 단축키가 오지 않고, 제목
/// 막대의 메뉴와 두 줄이 된다. 메뉴와 단축키는 웹 화면(win-menu.ts)이 같은 `menu` 이벤트로 낸다.
#[cfg(windows)]
pub fn build_menu(_app: &App) -> tauri::Result<()> {
    Ok(())
}

/// 뜰 때는 앱·창·도움말 메뉴만 얹는다. 문서 메뉴는 웹 화면이 `menu_set`으로 채운다.
#[cfg(not(windows))]
pub fn build_menu(app: &App) -> tauri::Result<()> {
    set_menu(app.handle(), &[])
}

/// 앞 탭의 메뉴를 시스템 메뉴에 얹는다(맥). 내용과 병합 규칙은 menu-model.ts에 있다.
#[tauri::command]
pub fn menu_set(app: AppHandle, menus: Vec<MenuSpec>) -> Result<(), String> {
    #[cfg(not(windows))]
    set_menu(&app, &menus).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let _ = (app, menus);
    Ok(())
}

#[cfg(not(windows))]
fn fill<'m>(
    app: &'m AppHandle,
    mut menu: SubmenuBuilder<'m, tauri::Wry, AppHandle>,
    items: &[Option<MenuNode>],
) -> tauri::Result<SubmenuBuilder<'m, tauri::Wry, AppHandle>> {
    for item in items {
        let Some(node) = item else {
            menu = menu.separator();
            continue;
        };
        if let Some(system) = node.system.as_deref() {
            // 시스템 항목의 기본 이름은 영어라 화면 문구를 넘긴다.
            let label = node.label.as_str();
            menu = match system {
                "cut" => menu.cut_with_text(label),
                "copy" => menu.copy_with_text(label),
                "paste" => menu.paste_with_text(label),
                _ => menu.select_all_with_text(label),
            };
        } else if let Some(children) = &node.children {
            let sub = SubmenuBuilder::new(app, &node.label).enabled(node.enabled);
            menu = menu.item(&fill(app, sub, children)?.build()?);
        } else if node.checked {
            let mut b = CheckMenuItemBuilder::with_id(&node.id, &node.label)
                .checked(true)
                .enabled(node.enabled);
            if let Some(accel) = &node.accel {
                b = b.accelerator(accel);
            }
            menu = menu.item(&b.build(app)?);
        } else {
            let mut b = MenuItemBuilder::with_id(&node.id, &node.label).enabled(node.enabled);
            if let Some(accel) = &node.accel {
                b = b.accelerator(accel);
            }
            menu = menu.item(&b.build(app)?);
        }
    }
    Ok(menu)
}

#[cfg(not(windows))]
fn set_menu(app: &AppHandle, menus: &[MenuSpec]) -> tauri::Result<()> {
    let item = |id: &str, ko: &'static str, en: &'static str| MenuItemBuilder::with_id(id, l(ko, en));
    let app_menu = SubmenuBuilder::new(app, "도어웨스트")
        .item(&item("about", "도어웨스트에 관하여", "About DoorWest").build(app)?)
        .separator()
        .item(&item("settings", "설정…", "Settings…").accelerator("CmdOrCtrl+,").build(app)?)
        .item(&item("connect-agents", "다른 AI 앱에 연결…", "Connect Other AI Apps…").build(app)?)
        .separator()
        .item(&PredefinedMenuItem::quit(app, Some(l("도어웨스트 종료", "Quit DoorWest")))?)
        .build()?;
    let mut bar = MenuBuilder::new(app).item(&app_menu);
    for menu in menus {
        // 편집기가 뜨는 중이면 studio 메뉴(쪽·표·도구)는 꺼 둔다.
        let sub = SubmenuBuilder::new(app, &menu.label).enabled(!menu.items.is_empty());
        bar = bar.item(&fill(app, sub, &menu.items)?.build()?);
    }
    let window_menu = SubmenuBuilder::new(app, l("창", "Window"))
        .minimize()
        .item(&PredefinedMenuItem::zoom(app, None)?)
        .separator()
        .bring_all_to_front()
        .build()?;
    let help_menu = SubmenuBuilder::new(app, l("도움말", "Help"))
        .item(&item("licenses", "오픈소스 라이선스…", "Open-Source Licenses…").build(app)?)
        .build()?;
    bar.item(&window_menu).item(&help_menu).build().and_then(|menu| app.set_menu(menu))?;
    Ok(())
}

/// 메뉴 이벤트: 열기는 네이티브 패널을 곧장 띄우고, 나머지는 {id}로 웹뷰에 전한다.
pub fn handle_menu(app: &AppHandle, event: tauri::menu::MenuEvent) {
    let id = event.id().0.clone();
    log_dw(&format!("menu id={id}"));
    if id == "open" {
        open_dialog_from_menu(app);
        return;
    }
    if let Err(e) = app.emit("menu", json!({ "id": id })) {
        log_dw(&format!("emit menu failed: {e}"));
    }
}

/// 지원 형식만 걸러 보여 주는 열기 패널. 고른 파일은 열기 길(대기 줄)로 돌려 보낸다.
fn open_dialog_from_menu(app: &AppHandle) {
    let filter_name = l("문서", "Documents");
    let app = app.clone();
    app.dialog()
        .file()
        .add_filter(filter_name, &SUPPORTED_EXTS)
        .pick_files(move |picked| {
            let paths: Vec<PathBuf> = picked
                .unwrap_or_default()
                .into_iter()
                .filter_map(|p| p.into_path().ok())
                .collect();
            if !paths.is_empty() {
                deliver_open_paths(&app, paths);
            }
        });
}
