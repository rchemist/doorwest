//! LibreOfficeKit 엔진: 함수표(`ffi`)·감싸기(`office`)·에이전트 도구(`agent`·`odf`)·
//! Tauri 명령(`commands`). LOK은 별도 프로세스(`helper`)에만 올리고 앱은 `client`로 부른다(`wire`).

mod agent;
#[cfg(windows)]
mod apartment;
mod client;
mod commands;
mod ffi;
mod helper;
mod odf;
mod office;
#[cfg(windows)]
mod pipe;
mod profile;
mod wire;

pub use client::HELPER_ARG;
pub use commands::*;

/// `--lok-helper <LibreOffice.app> <자료 폴더>`: 창과 Tauri 없이 엔진만 돈다.
pub fn run_helper(app: std::path::PathBuf, data: std::path::PathBuf) -> ! {
    helper::run(helper::Paths { app, data })
}

#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod helper_tests;
