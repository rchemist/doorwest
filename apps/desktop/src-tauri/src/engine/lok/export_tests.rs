//! 형식 바꾸기 시험: 글·표·그림이 든 합성 문서를 각 원본 형식으로 만든 뒤, 앱이 쓰는
//! `Office::export`로 바꿔 다시 열고 글·표·그림이 남았는지 견준다.
//! `DW_EXPORT_DUMP=<폴더>`를 주면 만든 파일을 그곳에도 남긴다.

use std::path::Path;

use super::engine_tests::in_child;
use super::office::Office;

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.3""#;

/// 8×8 빨간 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR42mN4Il+PFTEMLQkAJfFfwRQ5p5wAAAAASUVORK5CYII=";

fn picture(anchor: &str) -> String {
    format!(
        r#"<draw:frame {anchor} svg:width="3cm" svg:height="3cm"><draw:image><office:binary-data>{PNG}</office:binary-data></draw:image></draw:frame>"#
    )
}

fn cell(value: &str) -> String {
    format!(
        r#"<table:table-cell office:value-type="string"><text:p>{value}</text:p></table:table-cell>"#
    )
}

fn table(name: &str) -> String {
    format!(
        r#"<table:table table:name="{name}"><table:table-column table:number-columns-repeated="2"/><table:table-row>{}{}</table:table-row><table:table-row>{}{}</table:table-row></table:table>"#,
        cell("표1가"),
        cell("표1나"),
        cell("표2가"),
        cell("Cell22"),
    )
}

fn flat(kind: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NS} office:mimetype="application/vnd.oasis.opendocument.{kind}"><office:body><office:{kind}>{body}</office:{kind}></office:body></office:document>"#
    )
    .into_bytes()
}

fn source(family: &str) -> (Vec<u8>, &'static str) {
    match family {
        "text" => (
            flat(
                "text",
                &format!(
                    "<text:p>합성 제목 Synthetic</text:p>{}<text:p>{}</text:p>",
                    table("T"),
                    picture(r#"text:anchor-type="as-char""#)
                ),
            ),
            "a.fodt",
        ),
        "sheet" => {
            let second = format!(
                r#"<table:table table:name="둘째"><table:table-row>{}</table:table-row></table:table>"#,
                cell("second sheet")
            );
            let first = table("첫째").replace(
                "<table:table-column",
                &format!(
                    "<table:shapes>{}</table:shapes><table:table-column",
                    picture(r#"svg:x="8cm" svg:y="1cm""#)
                ),
            );
            (flat("spreadsheet", &format!("{first}{second}")), "a.fods")
        }
        _ => {
            let title = r#"<draw:frame svg:x="2cm" svg:y="1cm" svg:width="20cm" svg:height="2cm"><draw:text-box><text:p>합성 제목 Synthetic</text:p></draw:text-box></draw:frame>"#;
            let grid = format!(
                r#"<draw:frame svg:x="2cm" svg:y="4cm" svg:width="12cm" svg:height="3cm">{}</draw:frame>"#,
                table("T")
            );
            let pic = picture(r#"svg:x="16cm" svg:y="4cm""#);
            (
                flat(
                    "presentation",
                    &format!(
                        r#"<draw:page draw:name="p1">{title}{grid}{pic}</draw:page><draw:page draw:name="p2">{title}</draw:page>"#
                    ),
                ),
                "a.fodp",
            )
        }
    }
}

struct Seen {
    words: Vec<&'static str>,
    cells: usize,
    pictures: usize,
}

/// 글꼴이 갈리는 자리마다 span이 나뉜다. 태그를 걷고 글만 견준다.
fn untagged(xml: &str) -> String {
    let mut plain = String::new();
    let mut tag = false;
    for c in xml.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag => plain.push(c),
            _ => {}
        }
    }
    plain
}

/// 다시 연 문서를 평평한 ODF로 떠서 글·칸·그림을 센다.
fn seen(office: &mut Office, bytes: &[u8], name: &str, flat: &str) -> Seen {
    let (key, _) = office.open(bytes, name).expect("reopen");
    let xml = String::from_utf8_lossy(&office.export(key, flat).expect("flat")).into_owned();
    office.close(key);
    let plain = untagged(&xml);
    Seen {
        words: ["합성 제목", "표1가", "Cell22", "second sheet"]
            .into_iter()
            .filter(|w| plain.contains(w))
            .collect(),
        cells: ["표1가", "표1나", "표2가", "Cell22"]
            .into_iter()
            .filter(|w| plain.contains(w))
            .count(),
        pictures: xml.matches("<draw:image").count(),
    }
}

fn run(app: &Path, root: &Path) {
    let mut office =
        Office::init(app, &root.join("profile"), &root.join("work"), |_, _| {}).expect("init");
    let dump = std::env::var_os("DW_EXPORT_DUMP").map(std::path::PathBuf::from);
    let families: [(&str, &[&str], &str, &[&str]); 3] = [
        ("text", &["docx", "odt"], "fodt", &["docx", "odt", "pdf", "txt", "html"]),
        ("sheet", &["xlsx", "ods"], "fods", &["xlsx", "ods", "csv", "pdf", "html"]),
        ("slides", &["pptx", "odp"], "fodp", &["pptx", "odp", "pdf"]),
    ];
    let mut failures = Vec::new();
    for (family, sources, flat_format, targets) in families {
        let (flat_bytes, flat_name) = source(family);
        for from in sources {
            let (key, _) = office.open(&flat_bytes, flat_name).expect("open flat");
            let original = office.export(key, from).expect("make source");
            office.close(key);
            let before = seen(&mut office, &original, &format!("a.{from}"), flat_format);
            for to in targets {
                let (key, _) = office.open(&original, &format!("a.{from}")).expect("open");
                if *to == "csv" {
                    office.set_part(key, 1).expect("second sheet");
                }
                let out = office.export(key, to);
                office.close(key);
                let Ok(out) = out else {
                    failures.push(format!("{from}->{to}: export failed"));
                    continue;
                };
                if let Some(dir) = &dump {
                    std::fs::write(dir.join(format!("{from}.{to}")), &out).unwrap();
                }
                let text = String::from_utf8_lossy(&out);
                let report = match *to {
                    "pdf" => {
                        if !out.starts_with(b"%PDF-") {
                            failures.push(format!("{from}->pdf: not a PDF"));
                        }
                        String::new()
                    }
                    "txt" => {
                        if !out.starts_with(b"\xef\xbb\xbf")
                            || !text.contains("표1가\t표1나")
                            || !text.contains("표2가\tCell22")
                        {
                            failures.push(format!("{from}->txt: {text:?}"));
                        }
                        String::new()
                    }
                    // 지금 보는 시트(둘째) 하나만 나온다.
                    "csv" => {
                        if text != "\u{feff}second sheet\r\n" {
                            failures.push(format!("{from}->csv: {text:?}"));
                        }
                        String::new()
                    }
                    "html" => {
                        let plain = untagged(&text);
                        if !["표1가", "표1나", "표2가", "Cell22"]
                            .iter()
                            .all(|w| plain.contains(w))
                            || !text.contains("<img src=\"data:image/")
                        {
                            failures.push(format!("{from}->html: content differs"));
                        }
                        String::new()
                    }
                    _ => {
                        let after = seen(&mut office, &out, &format!("a.{to}"), flat_format);
                        if after.words != before.words
                            || after.cells != before.cells
                            || after.pictures < before.pictures
                        {
                            failures.push(format!("{from}->{to}: content differs"));
                        }
                        format!(
                            "words={}/{} cells={}/{} pictures={}/{}",
                            after.words.len(),
                            before.words.len(),
                            after.cells,
                            before.cells,
                            after.pictures,
                            before.pictures
                        )
                    }
                };
                println!("lok export {from}->{to} bytes={} {report}", out.len());
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn export_formats_with_installed_libreoffice() {
    in_child("export_tests::export_formats_with_installed_libreoffice", run);
}

/// 옛 형식을 열어 고치고 새 형식으로 저장한 뒤 다시 연다. 이름과 내용이 다른 파일도 본다.
fn old_formats(app: &Path, root: &Path) {
    let mut office =
        Office::init(app, &root.join("profile"), &root.join("work"), |_, _| {}).expect("init");
    let dump = std::env::var_os("DW_EXPORT_DUMP").map(std::path::PathBuf::from);
    for (family, old, new, flat_format) in [
        ("text", "doc", "docx", "fodt"),
        ("sheet", "xls", "xlsx", "fods"),
        ("slides", "ppt", "pptx", "fodp"),
    ] {
        let (flat_bytes, flat_name) = source(family);
        let (key, _) = office.open(&flat_bytes, flat_name).expect("open flat");
        let original = office.export(key, old).expect("make old");
        office.close(key);
        assert!(original.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]), "{old} is an OLE file");
        if let Some(dir) = &dump {
            std::fs::write(dir.join(format!("old.{old}")), &original).unwrap();
        }
        let before = seen(&mut office, &original, &format!("a.{old}"), flat_format);
        assert!(before.words.contains(&"표1가") && before.cells == 4 && before.pictures > 0, "{old}");

        let (key, _) = office.open(&original, &format!("옛 문서.{old}")).expect("open old");
        let edit = super::agent::call(
            &mut office,
            key,
            "replace_all",
            &serde_json::json!({"find": "표1나", "replace": "고침"}),
            true,
        );
        println!("lok old {old} edit={edit:?}");
        let saved = office.export(key, new).expect("save new");
        office.close(key);
        assert!(saved.starts_with(b"PK"), "{new} is a zip package");
        if let Some(dir) = &dump {
            std::fs::write(dir.join(format!("saved.{new}")), &saved).unwrap();
        }
        let after = seen(&mut office, &saved, &format!("a.{new}"), flat_format);
        assert_eq!(after.words, before.words, "{old}->{new}");
        assert_eq!(after.cells, 3, "{old}->{new}: three cells stay and one is edited");
        assert_eq!(after.pictures, before.pictures, "{old}->{new}");
        let (key, _) = office.open(&saved, &format!("a.{new}")).expect("reopen");
        let flat = office.export(key, flat_format).expect("flat");
        office.close(key);
        assert!(untagged(&String::from_utf8_lossy(&flat)).contains("고침"), "{old}->{new}: the edit is saved");
    }
    let html = "<html><head><meta charset=\"utf-8\"></head><body><table><tr><td>표1가</td><td>12</td></tr></table></body></html>";
    for (name, bytes) in [
        ("web.xls", html.as_bytes()),
        ("tab.xls", "가\t나\n1\t2\n".as_bytes()),
        ("rich.doc", br"{\rtf1\ansi Rich text\par}".as_slice()),
        ("broken.doc", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1broken".as_slice()),
    ] {
        match office.open(bytes, name) {
            Ok((key, info)) => {
                println!("lok old {name} type={:?}", serde_json::to_value(&info).unwrap()["docType"]);
                office.close(key);
            }
            Err(e) => println!("lok old {name} error={e}"),
        }
    }
}

#[test]
fn old_office_formats_open_and_save_as_new_ones() {
    in_child("export_tests::old_office_formats_open_and_save_as_new_ones", old_formats);
}
