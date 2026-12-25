mod common;

use common::*;
use dw_compare::{compare, Area, ChangeKind::*, ErrorCode, Kind, Report};
use rhwp::document_core::DocumentCore;

fn diff(a: &[u8], b: &[u8]) -> Report {
    compare(a, b, Kind::Hwp).unwrap()
}

fn hwpx(paragraphs: &[&str]) -> Vec<u8> {
    hwp_core(paragraphs).export_hwpx_native().unwrap()
}

#[test]
fn insert_delete_edit_move_in_both_formats() {
    let a = [
        "계약서",
        "옮길 조항입니다",
        "제1조 목적",
        "지울 문단",
        "기간은 1년으로 한다",
    ];
    let b = [
        "계약서",
        "제1조 목적",
        "새 문단",
        "기간은 2년으로 한다",
        "옮길 조항입니다",
    ];
    for make in [hwp as fn(&[&str]) -> Vec<u8>, hwpx] {
        let report = diff(&make(&a), &make(&b));
        assert_eq!(
            (
                report.counts.added,
                report.counts.removed,
                report.counts.changed,
                report.counts.moved
            ),
            (0, 0, 2, 1),
            "{:?}",
            lines(&report)
        );
        assert_eq!(
            lines(&report),
            [
                line(Changed, "지울 문단", "새 문단"),
                line(Changed, "기간은 1년으로 한다", "기간은 2년으로 한다"),
                line(Moved, "옮길 조항입니다", "옮길 조항입니다"),
            ]
        );
        let place = &report.changes[1].place;
        assert_eq!(
            (place.section, place.paragraph, place.page),
            (Some(1), Some(4), Some(1))
        );
    }
}

#[test]
fn added_and_removed_paragraphs() {
    let a = hwp(&["가나다라", "마바사아"]);
    let b = hwp(&["가나다라", "새로 넣음", "마바사아"]);
    assert_eq!(lines(&diff(&a, &b)), [line(Added, "", "새로 넣음")]);
    assert_eq!(lines(&diff(&b, &a)), [line(Removed, "새로 넣음", "")]);
}

#[test]
fn hwp_against_hwpx_of_the_same_document() {
    let core = rich("칸", "머리말", "각주", "상자");
    let binary = core.export_hwp_native().unwrap();
    let xml = core.export_hwpx_native().unwrap();
    let report = diff(&binary, &xml);
    assert!(report.changes.is_empty(), "{:?}", lines(&report));
    assert!(report.formatting_only && !report.identical);
}

#[test]
fn identical_and_formatting_only() {
    let core = hwp_core(&["굵게 바뀔 글"]);
    let plain = core.export_hwp_native().unwrap();
    assert!(diff(&plain, &plain).identical);
    let again = core.export_hwp_native().unwrap();
    assert!(diff(&plain, &again).identical);
    let package = core.export_hwpx_native().unwrap();
    assert!(diff(&package, &core.export_hwpx_native().unwrap()).identical);

    let mut styled = hwp_core(&["굵게 바뀔 글"]);
    styled
        .apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
        .unwrap();
    let report = diff(&plain, &styled.export_hwp_native().unwrap());
    assert!(report.changes.is_empty());
    assert!(report.formatting_only && !report.identical);
    let report = diff(
        &core.export_hwpx_native().unwrap(),
        &styled.export_hwpx_native().unwrap(),
    );
    assert!(report.formatting_only && !report.identical);
}

/// A table, a header, a footnote and a text box, each holding the given word.
fn rich(cell: &str, header: &str, note: &str, boxed: &str) -> DocumentCore {
    let mut core = hwp_core(&["본문 첫 문단", "", ""]);
    let table = core.create_table_native(0, 1, 0, 2, 2).unwrap();
    let (para, control) = (
        json_number(&table, "paraIdx"),
        json_number(&table, "controlIdx"),
    );
    core.insert_text_in_cell_native(0, para, control, 3, 0, 0, cell)
        .unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, header)
        .unwrap();
    let noted = core.insert_footnote_native(0, 0, 0).unwrap();
    core.insert_text_in_footnote_native(
        0,
        json_number(&noted, "paraIdx"),
        json_number(&noted, "controlIdx"),
        0,
        0,
        note,
    )
    .unwrap();
    let last = core.document().sections[0].paragraphs.len() - 1;
    let shape = core
        .create_shape_control_native(
            0,
            last,
            0,
            20000,
            6000,
            0,
            0,
            true,
            "Square",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();
    core.insert_text_in_cell_native(
        0,
        json_number(&shape, "paraIdx"),
        json_number(&shape, "controlIdx"),
        0,
        0,
        0,
        boxed,
    )
    .unwrap();
    core
}

#[test]
fn table_cell_header_footnote_and_text_box() {
    let a = rich("열", "머리말 갑", "각주 갑", "상자 갑");
    let b = rich("스물", "머리말 을", "각주 을", "상자 을");
    for (x, y) in [
        (
            a.export_hwp_native().unwrap(),
            b.export_hwp_native().unwrap(),
        ),
        (
            a.export_hwpx_native().unwrap(),
            b.export_hwpx_native().unwrap(),
        ),
    ] {
        let report = diff(&x, &y);
        let mut areas: Vec<Area> = report.changes.iter().map(|c| c.place.area).collect();
        areas.sort_by_key(|a| *a as u8);
        assert_eq!(
            areas,
            [Area::Body, Area::Header, Area::Footnote, Area::TextBox],
            "{:?}",
            lines(&report)
        );
        assert_eq!(report.counts.changed, 4);
        let cell = report
            .changes
            .iter()
            .find(|c| c.place.table.is_some())
            .unwrap();
        assert_eq!((cell.place.row, cell.place.column), (Some(2), Some(2)));
    }
}

#[test]
fn broken_input() {
    let good = hwp(&["글"]);
    let code = |bad: &[u8]| compare(&good, bad, Kind::Hwp).unwrap_err().code;
    assert_eq!(code(b"nonsense"), ErrorCode::Broken);
    assert_eq!(code(b""), ErrorCode::Broken);
    assert_eq!(code(&good[..600]), ErrorCode::Broken);
    let package = hwpx(&["글"]);
    assert_eq!(code(&package[..package.len() / 2]), ErrorCode::Broken);
    assert_eq!(code(&zip(&[("a.txt", "a".into())])), ErrorCode::WrongKind);
    // Damaged bytes anywhere end in a report or an error, never in a panic of the caller.
    for at in (512..good.len()).step_by(997) {
        let mut bad = good.clone();
        for byte in bad.iter_mut().skip(at).take(64) {
            *byte ^= 0x5a;
        }
        let _ = compare(&good, &bad, Kind::Hwp);
    }
}

#[test]
fn a_locked_document_is_compared_only_with_its_password() {
    let lock = |text: &str| {
        hwp_core(&[text])
            .export_hwpx_native_with_password(b"fixture-1234")
            .unwrap()
    };
    let (old, new) = (lock("처음 문장"), lock("고친 문장"));
    assert_eq!(
        compare(&old, &new, Kind::Hwpx).unwrap_err().code,
        ErrorCode::Encrypted
    );
    let report = dw_compare::compare_unlocking(&old, &new, Kind::Hwpx, "fixture-1234").unwrap();
    assert_eq!(report.counts.changed, 1);
    assert!(dw_compare::compare_unlocking(&old, &new, Kind::Hwpx, "wrong-password").is_err());
}
