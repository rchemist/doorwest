//! HWP/HWPX to DOCX, and DOCX to HWPX. rhwp reads and writes HWP and HWPX; the
//! conversion between its document model and DOCX lives here.
//!
//! Bytes go in, bytes and a [`LossReport`] come out: everything that is not carried
//! over is counted there.

mod compat;
mod omml;
mod read;
mod report;
mod write;

pub use read::{docx_to_hwpx, import_docx, is_docx};
pub use report::{DocxExport, LossReport};
pub use write::export_docx;

/// Error of a conversion.
#[derive(Debug)]
pub struct DocxError(pub String);

impl std::fmt::Display for DocxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DOCX: {}", self.0)
    }
}

impl std::error::Error for DocxError {}

/// Opens an HWP or HWPX file and writes it as DOCX.
pub fn hwp_to_docx(data: &[u8]) -> Result<DocxExport, DocxError> {
    let document = rhwp::parser::parse_document(data)
        .map_err(|e| DocxError(format!("cannot open the document: {e}")))?;
    export_docx(&document)
}
