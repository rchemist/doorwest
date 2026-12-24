//! Synthetic documents built in memory.
#![allow(dead_code)]

use std::io::{Cursor, Write};

use dw_compare::{ChangeKind, Report};
use rhwp::document_core::DocumentCore;

pub fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, body) in parts {
        writer.start_file(*name, options).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn rels(items: &[(&str, &str, &str)]) -> String {
    let items: String = items
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="x/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!("<Relationships>{items}</Relationships>")
}

// DOCX

pub fn p(text: &str) -> String {
    format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
        esc(text)
    )
}

pub fn bold(text: &str) -> String {
    format!(
        "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>{}</w:t></w:r></w:p>",
        esc(text)
    )
}

pub fn table(rows: &[&[&str]]) -> String {
    let rows: String = rows
        .iter()
        .map(|row| {
            let cells: String = row
                .iter()
                .map(|c| format!("<w:tc>{}</w:tc>", p(c)))
                .collect();
            format!("<w:tr>{cells}</w:tr>")
        })
        .collect();
    format!("<w:tbl>{rows}</w:tbl>")
}

pub fn docx(body: &[String]) -> Vec<u8> {
    docx_with(body, &[])
}

/// `stories`: (relationship type, part name, content).
pub fn docx_with(body: &[String], stories: &[(&str, &str, String)]) -> Vec<u8> {
    let mut parts = vec![(
        "word/document.xml",
        format!(
            "<w:document><w:body>{}</w:body></w:document>",
            body.concat()
        ),
    )];
    let names: Vec<String> = stories.iter().map(|s| format!("word/{}", s.1)).collect();
    let items: Vec<(&str, &str, &str)> = stories.iter().map(|s| (s.1, s.0, s.1)).collect();
    parts.push(("word/_rels/document.xml.rels", rels(&items)));
    for (name, story) in names.iter().zip(stories) {
        parts.push((name, format!("<w:root>{}</w:root>", story.2)));
    }
    zip(&parts)
}

// XLSX

/// A sheet: name and rows of cells. `=…` is a formula with cached value 0; numbers are
/// numbers; anything else an inline string; empty is no cell.
pub fn xlsx(sheets: &[(&str, Vec<Vec<&str>>)]) -> Vec<u8> {
    let names: Vec<String> = (1..=sheets.len())
        .map(|i| format!("xl/worksheets/sheet{i}.xml"))
        .collect();
    let ids: Vec<(String, String)> = (1..=sheets.len())
        .map(|i| (format!("r{i}"), format!("worksheets/sheet{i}.xml")))
        .collect();
    let list: String = sheets
        .iter()
        .enumerate()
        .map(|(i, s)| format!(r#"<sheet name="{}" r:id="r{}"/>"#, esc(s.0), i + 1))
        .collect();
    let items: Vec<(&str, &str, &str)> = ids
        .iter()
        .map(|(id, target)| (id.as_str(), "worksheet", target.as_str()))
        .collect();
    let mut parts = vec![
        (
            "xl/workbook.xml",
            format!("<workbook><sheets>{list}</sheets></workbook>"),
        ),
        ("xl/_rels/workbook.xml.rels", rels(&items)),
    ];
    for (name, (_, rows)) in names.iter().zip(sheets) {
        let rows: String = rows
            .iter()
            .enumerate()
            .map(|(r, row)| {
                let cells: String = row
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(c, v)| {
                        let at = format!("{}{}", (b'A' + c as u8) as char, r + 1);
                        if let Some(f) = v.strip_prefix('=') {
                            format!(r#"<c r="{at}"><f>{}</f><v>0</v></c>"#, esc(f))
                        } else if v.parse::<f64>().is_ok() {
                            format!(r#"<c r="{at}"><v>{v}</v></c>"#)
                        } else {
                            format!(
                                r#"<c r="{at}" t="inlineStr"><is><t>{}</t></is></c>"#,
                                esc(v)
                            )
                        }
                    })
                    .collect();
                format!(r#"<row r="{}">{cells}</row>"#, r + 1)
            })
            .collect();
        parts.push((
            name,
            format!("<worksheet><sheetData>{rows}</sheetData></worksheet>"),
        ));
    }
    zip(&parts)
}

// PPTX

pub fn ap(text: &str) -> String {
    format!("<a:p><a:r><a:t>{}</a:t></a:r></a:p>", esc(text))
}

pub fn text_shape(paragraphs: &[&str]) -> String {
    let body: String = paragraphs.iter().map(|t| ap(t)).collect();
    format!("<p:sp><p:txBody>{body}</p:txBody></p:sp>")
}

pub fn slide_table(rows: &[&[&str]]) -> String {
    let rows: String = rows
        .iter()
        .map(|row| {
            let cells: String = row
                .iter()
                .map(|c| format!("<a:tc><a:txBody>{}</a:txBody></a:tc>", ap(c)))
                .collect();
            format!("<a:tr>{cells}</a:tr>")
        })
        .collect();
    format!("<p:graphicFrame><a:graphic><a:graphicData><a:tbl>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>")
}

/// Slides as (shapes, notes).
pub fn pptx(slides: &[(String, &str)]) -> Vec<u8> {
    let mut owned: Vec<(String, String)> = Vec::new();
    let mut list = String::new();
    let mut items = Vec::new();
    for (i, (shapes, notes)) in slides.iter().enumerate() {
        let n = i + 1;
        list += &format!(r#"<p:sldId id="{}" r:id="r{n}"/>"#, 255 + n);
        items.push((format!("r{n}"), format!("slides/slide{n}.xml")));
        owned.push((
            format!("ppt/slides/slide{n}.xml"),
            format!("<p:sld><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"),
        ));
        owned.push((
            format!("ppt/slides/_rels/slide{n}.xml.rels"),
            rels(&[(
                "n",
                "notesSlide",
                &format!("../notesSlides/notesSlide{n}.xml"),
            )]),
        ));
        owned.push((
            format!("ppt/notesSlides/notesSlide{n}.xml"),
            format!("<p:notes>{}</p:notes>", text_shape(&[notes])),
        ));
    }
    let items: Vec<(&str, &str, &str)> = items
        .iter()
        .map(|(id, target)| (id.as_str(), "slide", target.as_str()))
        .collect();
    owned.push((
        "ppt/presentation.xml".into(),
        format!("<p:presentation><p:sldIdLst>{list}</p:sldIdLst></p:presentation>"),
    ));
    owned.push(("ppt/_rels/presentation.xml.rels".into(), rels(&items)));
    let parts: Vec<(&str, String)> = owned.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    zip(&parts)
}

// HWP

pub fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

/// A blank document with these paragraphs.
pub fn hwp_core(paragraphs: &[&str]) -> DocumentCore {
    let mut core = blank();
    for (i, text) in paragraphs.iter().enumerate() {
        if i > 0 {
            let end = paragraphs[i - 1].chars().count();
            core.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        core.insert_text_native(0, i, 0, text).unwrap();
    }
    core
}

pub fn hwp(paragraphs: &[&str]) -> Vec<u8> {
    hwp_core(paragraphs).export_hwp_native().unwrap()
}

pub fn json_number(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    value[key].as_u64().unwrap() as usize
}

// Reading a report

pub fn lines(report: &Report) -> Vec<(ChangeKind, String, String)> {
    report
        .changes
        .iter()
        .map(|c| {
            let text = |s: &Option<dw_compare::Side>| {
                s.as_ref().map(|s| s.text.clone()).unwrap_or_default()
            };
            (c.kind, text(&c.old), text(&c.new))
        })
        .collect()
}

pub fn line(kind: ChangeKind, old: &str, new: &str) -> (ChangeKind, String, String) {
    (kind, old.into(), new.into())
}
