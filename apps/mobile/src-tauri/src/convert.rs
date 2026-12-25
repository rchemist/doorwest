//! HWP/HWPX ↔ DOCX 변환 명령. 변환은 crates/dw-convert가 하고 여기서는 바이트를 옮긴다.

use base64::{engine::general_purpose::STANDARD, Engine};

/// 변환 결과: 새 파일 바이트(base64)와 옮기지 못한 것의 목록(LossReport JSON).
#[derive(serde::Serialize)]
pub(crate) struct Converted {
    b64: String,
    report: String,
}

type Output = Result<(Vec<u8>, dw_convert::LossReport), dw_convert::DocxError>;

async fn run(b64: String, convert: fn(&[u8]) -> Output) -> Result<Converted, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let data = STANDARD.decode(b64).map_err(|e| e.to_string())?;
        let (bytes, report) = convert(&data).map_err(|e| e.to_string())?;
        Ok(Converted {
            b64: STANDARD.encode(bytes),
            report: report.to_json(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// HWP·HWPX 바이트를 DOCX로 바꾼다.
#[tauri::command]
pub(crate) async fn convert_hwp_to_docx(b64: String) -> Result<Converted, String> {
    run(b64, |data| {
        dw_convert::hwp_to_docx(data).map(|out| (out.bytes, out.report))
    })
    .await
}

/// DOCX 바이트를 HWPX로 바꾼다.
#[tauri::command]
pub(crate) async fn convert_docx_to_hwpx(b64: String) -> Result<Converted, String> {
    run(b64, dw_convert::docx_to_hwpx).await
}
