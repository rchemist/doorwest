#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 바깥 에이전트가 띄우는 MCP 중계: 창을 만들기 전에 가른다.
    if std::env::args().nth(1).as_deref() == Some("--mcp-stdio") {
        std::process::exit(doorwest_desktop_lib::run_mcp_stdio());
    }
    // 앱이 띄우는 로컬 LLM 에이전트.
    if std::env::args().nth(1).as_deref() == Some(doorwest_desktop_lib::LOCAL_AGENT_ARG) {
        std::process::exit(doorwest_desktop_lib::run_local_agent());
    }
    // 앱이 띄우는 문서 엔진 도우미: 창 없이 LibreOfficeKit만 올린다.
    if std::env::args().nth(1).as_deref() == Some(doorwest_desktop_lib::LOK_HELPER_ARG) {
        std::process::exit(doorwest_desktop_lib::run_lok_helper(
            std::env::args_os().skip(2),
        ));
    }
    doorwest_desktop_lib::run()
}
