mod common;

use common::*;
use dw_compare::{compare, Area, ChangeKind::*, ErrorCode, Kind, Report, Version};

fn diff(a: &[String], b: &[String]) -> Report {
    compare(&docx(a), &docx(b), Kind::Docx).unwrap()
}

#[test]
fn insert_delete_edit_with_places() {
    let a = [
        p("계약서"),
        p("제1조 목적"),
        p("지울 문단"),
        p("제3조 기간은 1년"),
    ];
    let b = [
        p("계약서"),
        p("새로 넣은 문단"),
        p("제1조 목적"),
        p("제3조 기간은 2년"),
    ];
    let report = diff(&a, &b);
    assert_eq!(
        lines(&report),
        [
            line(Added, "", "새로 넣은 문단"),
            line(Removed, "지울 문단", ""),
            line(Changed, "제3조 기간은 1년", "제3조 기간은 2년"),
        ]
    );
    let edit = &report.changes[2];
    assert_eq!(
        (edit.place.section, edit.place.paragraph),
        (Some(1), Some(4))
    );
    let new = edit.new.as_ref().unwrap();
    assert_eq!(new.spans, [(8, 9)]);
    assert_eq!(
        (
            report.counts.added,
            report.counts.removed,
            report.counts.changed
        ),
        (1, 1, 1)
    );
    assert!(!report.identical && !report.formatting_only && !report.truncated);
}

#[test]
fn table_cell_and_inserted_row() {
    let a = [table(&[&["품목", "수량"], &["연필", "10"]])];
    let b = [table(&[
        &["품목", "수량"],
        &["지우개", "3"],
        &["연필", "12"],
    ])];
    let report = diff(&a, &b);
    assert_eq!(
        lines(&report),
        [
            line(Added, "", "지우개"),
            line(Added, "", "3"),
            line(Changed, "10", "12"),
        ]
    );
    let cell = &report.changes[2].place;
    assert_eq!(
        (cell.table, cell.row, cell.column),
        (Some(1), Some(3), Some(2))
    );
}

#[test]
fn moved_paragraph() {
    let a = [p("첫째 조항"), p("둘째 조항"), p("셋째 조항")];
    let b = [p("셋째 조항"), p("첫째 조항"), p("둘째 조항")];
    let report = diff(&a, &b);
    assert_eq!(lines(&report), [line(Moved, "셋째 조항", "셋째 조항")]);
    assert_eq!(
        report.changes[0].old_place.as_ref().unwrap().paragraph,
        Some(3)
    );
    assert_eq!(report.changes[0].place.paragraph, Some(1));
}

#[test]
fn formatting_only_identical_and_properties() {
    let a = docx(&[p("같은 글")]);
    let report = compare(&a, &docx(&[bold("같은 글")]), Kind::Docx).unwrap();
    assert!(report.formatting_only && !report.identical && report.changes.is_empty());

    assert!(compare(&a, &a, Kind::Docx).unwrap().identical);
    // Only the saved-by properties differ.
    let props = |author: &str| {
        zip(&[
            (
                "word/document.xml",
                "<w:document><w:body/></w:document>".to_string(),
            ),
            ("docProps/core.xml", format!("<c>{author}</c>")),
        ])
    };
    assert!(
        compare(&props("a"), &props("b"), Kind::Docx)
            .unwrap()
            .identical
    );
}

#[test]
fn headers_footnotes_and_text_boxes() {
    let boxed = |t: &str| {
        format!(
            "<w:p><w:r><mc:AlternateContent><mc:Choice><w:txbxContent>{}</w:txbxContent></mc:Choice>\
             <mc:Fallback><w:txbxContent>{}</w:txbxContent></mc:Fallback></mc:AlternateContent></w:r></w:p>",
            p(t),
            p(t)
        )
    };
    let make = |h: &str, f: &str, b: &str| {
        docx_with(
            &[p("본문"), boxed(b)],
            &[
                ("header", "header1.xml", p(h)),
                (
                    "footnotes",
                    "footnotes.xml",
                    format!("<w:footnote>{}</w:footnote>", p(f)),
                ),
            ],
        )
    };
    let report = compare(
        &make("머리말 갑", "각주 갑", "상자 갑"),
        &make("머리말 을", "각주 을", "상자 을"),
        Kind::Docx,
    )
    .unwrap();
    let areas: Vec<Area> = report.changes.iter().map(|c| c.place.area).collect();
    assert_eq!(areas, [Area::Header, Area::TextBox, Area::Footnote]);
}

#[test]
fn deleted_tracked_text_is_not_part_of_the_document() {
    let tracked =
        "<w:p><w:r><w:t>남는 </w:t></w:r><w:del><w:r><w:delText>지운 </w:delText></w:r></w:del>\
                   <w:ins><w:r><w:t>글</w:t></w:r></w:ins></w:p>";
    let report = diff(&[p("남는 글")], &[tracked.to_string()]);
    assert!(report.formatting_only);
}

#[test]
fn limits_on_the_report() {
    let a: Vec<String> = (0..50).map(|i| p(&format!("문단 {i} 가"))).collect();
    let b: Vec<String> = (0..50).map(|i| p(&format!("문단 {i} 나"))).collect();
    let options = dw_compare::Options {
        max_changes: 10,
        ..Default::default()
    };
    let report = dw_compare::compare_with(&docx(&a), &docx(&b), Kind::Docx, options).unwrap();
    assert!(report.truncated);
    assert_eq!((report.changes.len(), report.counts.changed), (10, 50));
}

#[test]
fn broken_input() {
    let good = docx(&[p("글")]);
    let code = |bad: &[u8]| {
        let error = compare(&good, bad, Kind::Docx).unwrap_err();
        assert_eq!(error.version, Some(Version::New));
        error.code
    };
    assert_eq!(code(b"not a document"), ErrorCode::Broken);
    assert_eq!(code(&good[..good.len() / 2]), ErrorCode::Broken);
    assert_eq!(code(&zip(&[("a.txt", "a".into())])), ErrorCode::WrongKind);
    assert_eq!(
        code(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0]),
        ErrorCode::Encrypted
    );
    assert_eq!(
        code(&zip(&[(
            "word/document.xml",
            "<w:document><w:body>".into()
        )])),
        ErrorCode::Broken
    );
    assert_eq!(
        code(&zip(&[("word/document.xml", "<a>".repeat(100_000))])),
        ErrorCode::TooLarge
    );
}

#[test]
fn report_is_json() {
    let report = diff(&[p("가나다")], &[p("가라다")]);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["changes"][0]["kind"], "changed");
    assert_eq!(json["changes"][0]["place"]["area"], "body");
    assert_eq!(json["changes"][0]["new"]["spans"], serde_json::json!([[0, 3]]));
    assert_eq!(json["formattingOnly"], false);
}
