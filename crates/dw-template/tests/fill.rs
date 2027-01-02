//! 저장소의 템플릿(templates/) 전부와 손으로 만든 작은 틀로 채우기를 확인한다.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;

use dw_template::{blank, check, fill, Error, Slot, Values};
use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn pack(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

fn slots(value: Value) -> Vec<Slot> {
    serde_json::from_value(value).unwrap()
}

fn values(value: Value) -> Values {
    serde_json::from_value(value).unwrap()
}

#[test]
fn text_emphasis_lists_and_rows() {
    let doc = pack(&[(
        "ppt/slides/slide1.xml",
        concat!(
            "<?xml version=\"1.0\"?><p:sld><a:p><a:r><a:rPr b=\"0\"/><a:t>{{title}}</a:t></a:r>",
            "<a:r><a:rPr b=\"1\"/><a:t>{{title!}}</a:t></a:r></a:p>",
            "<a:p><a:r><a:t>{{todo[]}}</a:t></a:r></a:p>",
            "<a:tr h=\"300\"><a:tc><a:p><a:r><a:t>{{rows.0}}</a:t></a:r></a:p></a:tc>",
            "<a:tc><a:p><a:r><a:t>{{rows.1}}</a:t></a:r></a:p></a:tc></a:tr></p:sld>"
        ),
    )]);
    let slots = slots(json!([
        { "name": "title", "label": "제목", "type": "text", "max": 20 },
        { "name": "todo", "label": "할 일", "type": "lines", "max": 10, "min_items": 1, "max_items": 3 },
        { "name": "rows", "label": "줄", "type": "rows", "min_items": 1, "max_items": 4, "drawn": 2,
          "columns": [{ "label": "품목", "max": 10 }, { "label": "금액", "max": 10 }] }
    ]));
    let out = fill(
        &doc,
        &slots,
        &values(json!({
            "title": "앞 *55억 <원>* 뒤", "todo": ["하나", "둘"],
            "rows": [["가", "1"], ["나", ""], ["다 & 라", "3"]]
        })),
    )
    .unwrap();
    let xml = part(&out, "ppt/slides/slide1.xml");
    assert!(
        xml.contains(concat!(
        "<a:rPr b=\"0\"/><a:t>앞 </a:t></a:r><a:r><a:rPr b=\"1\"/><a:t>55억 &lt;원&gt;</a:t></a:r>",
        "<a:r><a:rPr b=\"0\"/><a:t> 뒤</a:t>"
    )),
        "{xml}"
    );
    assert!(
        xml.contains("<a:t>하나</a:t></a:r></a:p><a:p><a:r><a:t>둘</a:t>"),
        "{xml}"
    );
    // 두 줄로 그린 표에 세 줄이 들어와도 표의 높이는 그대로다.
    assert_eq!(xml.matches("<a:tr h=\"200\">").count(), 3, "{xml}");
    assert!(xml.contains("다 &amp; 라"), "{xml}");
}

#[test]
fn nothing_is_written_until_every_value_fits() {
    let slots = slots(json!([
        { "name": "a", "label": "가", "type": "text", "max": 5, "sample": "견본" },
        { "name": "wide", "label": "숫자", "type": "text", "max": 9, "width": 3.0 },
        { "name": "long", "label": "글", "type": "text", "max": 40, "sample": "견본에 적힌 *긴 문장*을 그대로 베낌" },
        { "name": "c", "label": "차트", "type": "chart", "part": "ppt/charts/chart1.xml", "series": 1, "min_items": 2, "max_items": 3 },
        { "name": "free", "label": "비워도 됨", "type": "text", "max": 5, "optional": true }
    ]));
    let given = values(json!({
        "a": "여섯 글자다", "wide": "가나다라", "long": "견본에 적힌 긴 문장을 그대로 베낌",
        "c": { "categories": ["1월", "2월"], "series": [{ "name": "매출", "values": [1, "둘"] }] },
        "other": "x"
    }));
    let bad = check(&slots, &given).join("\n");
    for want in [
        "a: 6 characters, at most 5",
        "wide: too wide",
        "long: repeats the sample",
        "c: series 매출: needs 2 numbers",
        "other: no such slot",
    ] {
        assert!(bad.contains(want), "{want} is not in\n{bad}");
    }
    assert!(!bad.contains("free"), "{bad}");
    assert!(check(&slots, &Values::new())
        .iter()
        .any(|p| p.starts_with("a: is missing")));
    assert!(matches!(
        fill(b"not read", &slots, &given),
        Err(Error::Values(_))
    ));
}

#[test]
fn stacked_series_share_a_unit() {
    let slots = slots(json!([
        { "name": "c", "label": "차트", "type": "chart", "part": "ppt/charts/chart1.xml", "series": 2, "min_items": 2, "max_items": 3 }
    ]));
    let chart = |second: Value| {
        values(json!({ "c": { "categories": ["4월", "9월"], "series": [
            { "name": "처리량", "values": [8000, 14000] }, { "name": "둘째", "values": second }] } }))
    };
    assert!(check(&slots, &chart(json!([9, 3])))[0].contains("same unit"));
    assert!(check(&slots, &chart(json!([0, 6000]))).is_empty());
    assert!(check(&slots, &chart(json!([0, 0]))).is_empty());
}

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates")
}

/// 저장소의 템플릿은 모두 견본 값과 빈 양식으로 채워지고, 칸 이름이 남지 않는다.
#[test]
fn every_template_fills() {
    let root = repository();
    let catalog: Value =
        serde_json::from_slice(&fs::read(root.join("catalog.json")).unwrap()).unwrap();
    let list = catalog["templates"].as_array().unwrap();
    assert!(!list.is_empty());
    for one in list {
        let id = one["id"].as_str().unwrap();
        let read = |key: &str| fs::read(root.join(one[key]["path"].as_str().unwrap())).unwrap();
        let (file, slots): (_, Vec<Slot>) = (
            read("file"),
            serde_json::from_slice(&read("slots")).unwrap(),
        );
        let sample: Values = slots
            .iter()
            .map(|s| (s.name.clone(), s.sample.clone().unwrap()))
            .collect();
        for (what, values) in [("sample", sample), ("blank", blank(&slots))] {
            let out = fill(&file, &slots, &values).unwrap_or_else(|e| panic!("{id} {what}: {e}"));
            let mut zip = ZipArchive::new(Cursor::new(out)).unwrap();
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).unwrap();
                let mut body = Vec::new();
                entry.read_to_end(&mut body).unwrap();
                let xml = entry.name().unwrap().ends_with(".xml");
                assert!(!xml || !body.windows(2).any(|w| w == b"{{"), "{id} {what}");
            }
        }
    }
}

/// 차트는 그려지는 값과 딸린 통합 문서가 함께 바뀐다.
#[test]
fn a_chart_and_its_workbook_agree() {
    let root = repository();
    let file = fs::read(root.join("proposal/startup.pptx")).unwrap();
    let slots: Vec<Slot> =
        serde_json::from_slice(&fs::read(root.join("proposal/startup.json")).unwrap()).unwrap();
    let mut values: Values = slots
        .iter()
        .map(|s| (s.name.clone(), s.sample.clone().unwrap()))
        .collect();
    let chart = slots
        .iter()
        .find(|s| matches!(s.kind, dw_template::Kind::Chart { .. }))
        .unwrap();
    values.insert(
        chart.name.clone(),
        json!({ "categories": ["봄", "여름", "가을"], "series": [
            { "name": "새것", "values": [120, 340.5, 7] }, { "name": "헌것", "values": [1, 2, 3] }] }),
    );
    let out = fill(&file, &slots, &values).unwrap();
    let mut zip = ZipArchive::new(Cursor::new(&out)).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    let xml = part(
        &out,
        names
            .iter()
            .find(|n| n.starts_with("ppt/charts/chart"))
            .unwrap(),
    );
    for want in [
        "<c:v>여름</c:v>",
        "<c:v>340.5</c:v>",
        "<c:ptCount val=\"3\"/>",
        "<c:f>Sheet1!$C$2:$C$4</c:f>",
    ] {
        assert!(xml.contains(want), "{want}");
    }
    assert!(
        !xml.contains("<c:max "),
        "the drawn axis end would cut new values"
    );
    let book = names.iter().find(|n| n.ends_with(".xlsx")).unwrap();
    let mut bytes = Vec::new();
    zip.by_name(book).unwrap().read_to_end(&mut bytes).unwrap();
    let sheet = part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(
        sheet.contains("여름") && sheet.contains("<v>340.5</v>") && sheet.contains("헌것"),
        "{sheet}"
    );
}
