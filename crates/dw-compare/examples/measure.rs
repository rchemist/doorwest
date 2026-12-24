//! Times the comparison of large synthetic files:
//! `cargo run --release --example measure`

#[path = "../tests/common/mod.rs"]
mod common;

use common::*;
use dw_compare::{compare, Kind};

fn time(label: &str, a: &[u8], b: &[u8], kind: Kind) {
    let start = std::time::Instant::now();
    let report = compare(a, b, kind).unwrap();
    println!(
        "{label}: {} KiB, {} changes, {} ms",
        a.len() / 1024,
        report.changes.len(),
        start.elapsed().as_millis()
    );
}

fn text(i: usize, edited: bool) -> String {
    let tail = if edited && i.is_multiple_of(100) {
        " 고침"
    } else {
        ""
    };
    format!("제{i}조 이 문단은 비교 속도를 재려고 만든 합성 문장입니다.{tail}")
}

fn main() {
    let docs =
        |edited| -> Vec<u8> { docx(&(0..50_000).map(|i| p(&text(i, edited))).collect::<Vec<_>>()) };
    time(
        "docx 50000 paragraphs",
        &docs(false),
        &docs(true),
        Kind::Docx,
    );

    let book = |edited: bool| {
        let rows: Vec<Vec<String>> = (0..20_000usize)
            .map(|r| {
                (0..10)
                    .map(|c| {
                        let extra = usize::from(edited && r.is_multiple_of(100) && c == 3);
                        (r * 10 + c + extra).to_string()
                    })
                    .collect()
            })
            .collect();
        let rows = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        xlsx(&[("s", rows)])
    };
    time("xlsx 200000 cells", &book(false), &book(true), Kind::Xlsx);

    for count in [2000, 8000] {
        let build = |edited| {
            let texts: Vec<String> = (0..count).map(|i| text(i, edited)).collect();
            // One big paste, split by the editor, is much faster than one edit per paragraph.
            let mut core = blank();
            let html: String = texts.iter().map(|t| format!("<p>{t}</p>")).collect();
            core.paste_html_native(0, 0, 0, &html).unwrap();
            (
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            )
        };
        let (a, ax) = build(false);
        let (b, bx) = build(true);
        time(&format!("hwp {count} paragraphs"), &a, &b, Kind::Hwp);
        time(&format!("hwpx {count} paragraphs"), &ax, &bx, Kind::Hwp);
    }
}
