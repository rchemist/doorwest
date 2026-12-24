mod common;

use common::*;
use dw_compare::{compare, Area, ChangeKind::*, ErrorCode, Kind, Report};

fn sheet(a: Vec<Vec<&str>>, b: Vec<Vec<&str>>) -> Report {
    compare(&xlsx(&[("표", a)]), &xlsx(&[("표", b)]), Kind::Xlsx).unwrap()
}

fn cells(report: &Report) -> Vec<String> {
    report
        .changes
        .iter()
        .map(|c| c.place.cell.clone().unwrap_or_default())
        .collect()
}

#[test]
fn cell_value_and_formula() {
    let report = sheet(
        vec![vec!["이름", "10", "=B1*2"]],
        vec![vec!["이름", "11", "=B1*3"]],
    );
    assert_eq!(
        lines(&report),
        [line(Changed, "10", "11"), line(Changed, "=B1*2", "=B1*3")]
    );
    assert_eq!(cells(&report), ["B1", "C1"]);
    assert_eq!(report.changes[0].place.sheet.as_deref(), Some("표"));
}

#[test]
fn inserted_and_deleted_rows_do_not_cascade() {
    let a = vec![vec!["가", "1"], vec!["나", "2"], vec!["다", "3"]];
    let b = vec![vec!["가", "1"], vec!["새", "9"], vec!["나", "2"]];
    let report = sheet(a, b);
    assert_eq!(
        lines(&report),
        [
            line(Added, "", "새"),
            line(Added, "", "9"),
            line(Removed, "다", ""),
            line(Removed, "3", ""),
        ]
    );
    assert_eq!(cells(&report), ["A2", "B2", "A3", "B3"]);
}

#[test]
fn inserted_column_does_not_cascade() {
    let a = vec![vec!["이름", "점수"], vec!["가", "1"], vec!["나", "2"]];
    let b = vec![
        vec!["번호", "이름", "점수"],
        vec!["100", "가", "1"],
        vec!["200", "나", "2"],
    ];
    let report = sheet(a, b);
    assert_eq!(cells(&report), ["A1", "A2", "A3"]);
    assert_eq!(report.counts.added, 3);
    assert_eq!(report.counts.changed + report.counts.removed, 0);
}

#[test]
fn sheets_added_renamed_identical_formatting() {
    let one = xlsx(&[("첫째", vec![vec!["a"]])]);
    let two = xlsx(&[("첫째", vec![vec!["a"]]), ("둘째", vec![vec!["b"]])]);
    let report = compare(&one, &two, Kind::Xlsx).unwrap();
    assert_eq!(
        lines(&report),
        [line(Added, "", "둘째"), line(Added, "", "b")]
    );
    let renamed = compare(&one, &xlsx(&[("새이름", vec![vec!["a"]])]), Kind::Xlsx).unwrap();
    assert_eq!(lines(&renamed), [line(Changed, "첫째", "새이름")]);
    assert_eq!(renamed.changes[0].place.area, Area::SheetName);
    assert!(compare(&one, &one, Kind::Xlsx).unwrap().identical);
    // The same number written differently.
    let same = sheet(vec![vec!["0.3"]], vec![vec!["0.30000000000000004"]]);
    assert!(same.formatting_only);
}

#[test]
fn shared_strings_shared_formulas_and_dates() {
    let book = |second: &str, day: &str| {
        zip(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="s" r:id="r1"/></sheets></workbook>"#.to_string(),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="r1" Type="x/worksheet" Target="s.xml"/>
                <Relationship Id="r2" Type="x/sharedStrings" Target="str.xml"/>
                <Relationship Id="r3" Type="x/styles" Target="sty.xml"/></Relationships>"#
                    .to_string(),
            ),
            (
                "xl/str.xml",
                "<sst><si><r><t>한</t></r><r><t>국</t></r><rPh><t>x</t></rPh></si></sst>".to_string(),
            ),
            (
                "xl/sty.xml",
                r#"<styleSheet><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#
                    .to_string(),
            ),
            (
                "xl/s.xml",
                format!(
                    r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c>
                    <c r="B1" s="1"><v>{day}</v></c>
                    <c r="C1"><f t="shared" si="0" ref="C1:C2">A1&amp;$B$1</f></c></row>
                    <row r="2"><c r="C2">{second}</c></row></sheetData></worksheet>"#
                ),
            ),
        ])
    };
    let a = book(r#"<f t="shared" si="0"/>"#, "45658");
    let written_out = book("<f>A2&amp;$B$1</f>", "45658");
    assert!(
        compare(&a, &written_out, Kind::Xlsx)
            .unwrap()
            .formatting_only
    );
    let report = compare(&a, &book(r#"<f t="shared" si="0"/>"#, "45659"), Kind::Xlsx).unwrap();
    assert_eq!(lines(&report), [line(Changed, "2025-01-01", "2025-01-02")]);
}

fn deck(slides: &[(&[&str], &str)]) -> Vec<u8> {
    let slides: Vec<(String, &str)> = slides
        .iter()
        .map(|(texts, notes)| (text_shape(texts), *notes))
        .collect();
    pptx(&slides)
}

#[test]
fn slide_text_notes_and_table() {
    let a = deck(&[(&["제목", "내용"], "메모 갑"), (&["둘째 장"], "")]);
    let b = deck(&[
        (&["제목", "새 내용"], "메모 을"),
        (&["둘째 장", "추가 줄"], ""),
    ]);
    let report = compare(&a, &b, Kind::Pptx).unwrap();
    assert_eq!(
        lines(&report),
        [
            line(Changed, "내용", "새 내용"),
            line(Changed, "메모 갑", "메모 을"),
            line(Added, "", "추가 줄"),
        ]
    );
    let at: Vec<_> = report
        .changes
        .iter()
        .map(|c| (c.place.area, c.place.slide))
        .collect();
    assert_eq!(
        at,
        [
            (Area::Slide, Some(1)),
            (Area::Notes, Some(1)),
            (Area::Slide, Some(2))
        ]
    );

    let t = |v: &str| pptx(&[(slide_table(&[&["항목", v]]), "")]);
    let report = compare(&t("하나"), &t("둘"), Kind::Pptx).unwrap();
    assert_eq!(lines(&report), [line(Changed, "하나", "둘")]);
    let cell = &report.changes[0].place;
    assert_eq!(
        (cell.slide, cell.row, cell.column),
        (Some(1), Some(1), Some(2))
    );
}

#[test]
fn slide_removed_moved_formatting_and_broken() {
    let a = deck(&[(&["첫 번째 장"], ""), (&["두 번째 장"], "")]);
    let removed = compare(&a, &deck(&[(&["두 번째 장"], "")]), Kind::Pptx).unwrap();
    assert_eq!(lines(&removed), [line(Removed, "첫 번째 장", "")]);
    let swapped = compare(
        &a,
        &deck(&[(&["두 번째 장"], ""), (&["첫 번째 장"], "")]),
        Kind::Pptx,
    )
    .unwrap();
    assert_eq!(swapped.counts.moved, 1);
    assert_eq!(swapped.changes.len(), 1);

    let styled = |b: &str| {
        pptx(&[(
            format!("<p:sp><p:txBody><a:p><a:r><a:rPr b=\"{b}\"/><a:t>글</a:t></a:r></a:p></p:txBody></p:sp>"),
            "",
        )])
    };
    assert!(
        compare(&styled("0"), &styled("1"), Kind::Pptx)
            .unwrap()
            .formatting_only
    );
    assert!(compare(&a, &a, Kind::Pptx).unwrap().identical);
    assert_eq!(
        compare(&a, &a[..100], Kind::Pptx).unwrap_err().code,
        ErrorCode::Broken
    );
    assert_eq!(
        compare(&a, b"PK\x03\x04junk", Kind::Xlsx).unwrap_err().code,
        ErrorCode::Broken
    );
}

#[test]
fn moved_row_and_korean_text() {
    let rows = |order: [usize; 3]| {
        let all = [["서울", "10"], ["부산", "20"], ["제주", "30"]];
        order.iter().map(|&i| all[i].to_vec()).collect()
    };
    let report = sheet(rows([0, 1, 2]), rows([2, 0, 1]));
    assert_eq!(lines(&report), [line(Moved, "제주\t30", "제주\t30")]);
    assert_eq!(cells(&report), ["A1"]);
}

#[test]
fn a_string_repeated_in_every_cell_is_refused() {
    let relation = |id: &str, kind: &str, target: &str| {
        format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{target}"/>"#)
    };
    let book = |cells: usize| {
        let row = r#"<c t="s"><v>0</v></c>"#.repeat(cells);
        zip(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="a" r:id="r1"/></sheets></workbook>"#.into(),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    "<Relationships>{}{}</Relationships>",
                    relation("r1", "worksheet", "s.xml"),
                    relation("r2", "sharedStrings", "t.xml")
                ),
            ),
            (
                "xl/s.xml",
                format!("<worksheet><sheetData><row>{row}</row></sheetData></worksheet>"),
            ),
            (
                "xl/t.xml",
                format!("<sst><si><t>{}</t></si></sst>", "a".repeat(30 << 20)),
            ),
        ])
    };
    let error = compare(&book(1), &book(1000), Kind::Xlsx).unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
}
