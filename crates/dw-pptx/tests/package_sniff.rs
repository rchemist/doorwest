use dw_pptx::{pkg::looks_like_zip, version};

#[test]
fn reports_crate_version() {
    assert_eq!(version(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn rejects_non_zip_inputs() {
    assert!(!looks_like_zip(b"not a zip"));
    assert!(looks_like_zip(b"PK\x03\x04rest"));
}
