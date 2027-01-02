//! Synthetic DOCX -> HWPX -> reopened in rhwp -> DOCX: the text and the structures stay.

use std::io::{Cursor, Read, Write};

use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 10, b'I', b'D', b'A', b'T',
    0x78, 0x9C, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0D, 0x0A, 0x2D, 0xB4, 0, 0, 0, 0, b'I', b'E', b'N',
    b'D', 0xAE, 0x42, 0x60, 0x82,
];

const NS: &str = concat!(
    r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
    r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" "#,
    r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" "#,
    r#"xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" "#,
    r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" "#,
    r#"xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#
);

/// Every visible string of the fixture.
const TEXTS: &[&str] = &[
    "제목 문단",
    "굵은 글자",
    "목록 하나",
    "합친 칸",
    "왼쪽 아래",
    "오른쪽 아래",
    "안쪽 표",
    "링크 글자",
    "각주 내용",
    "머리말 글",
    "꼬리말 글",
];

fn para(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn docx() -> Vec<u8> {
    let drawing = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="p"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="p"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rImg"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="rect"/></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let table = format!(
        r#"<w:tbl><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8"/><w:left w:val="single" w:sz="8"/><w:bottom w:val="single" w:sz="8"/><w:right w:val="single" w:sz="8"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/></w:tblBorders></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:shd w:val="clear" w:fill="DDEEFF"/></w:tcPr>{}</w:tc></w:tr><w:tr><w:tc>{}</w:tc><w:tc>{}<w:tbl><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc>{}</w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>"#,
        para("합친 칸"),
        para("왼쪽 아래"),
        para("오른쪽 아래"),
        para("안쪽 표"),
    );
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr><w:r><w:t>제목 문단</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/><w:sz w:val="28"/><w:color w:val="FF0000"/></w:rPr><w:t>굵은 글자</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>목록 하나</w:t></w:r></w:p>
<w:p><w:hyperlink r:id="rLink"><w:r><w:t>링크 글자</w:t></w:r></w:hyperlink></w:p>
<w:p><m:oMath><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath></w:p>
{table}{drawing}
<w:sectPr><w:headerReference w:type="default" r:id="rHead"/><w:footerReference w:type="default" r:id="rFoot"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720"/><w:cols w:num="2" w:space="720"/></w:sectPr>"#
    );
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = |items: &str| {
        format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
        )
    };
    let rel = |id: &str, kind: &str, target: &str| {
        format!(r#"<Relationship Id="{id}" Type="{office}/{kind}" Target="{target}"/>"#)
    };
    let parts: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.into()),
        ("_rels/.rels", rels(&rel("rId1", "officeDocument", "word/document.xml"))),
        ("word/_rels/document.xml.rels", rels(&[
            rel("rStyles", "styles", "styles.xml"),
            rel("rNum", "numbering", "numbering.xml"),
            rel("rNotes", "footnotes", "footnotes.xml"),
            rel("rHead", "header", "header1.xml"),
            rel("rFoot", "footer", "footer1.xml"),
            rel("rImg", "image", "media/a.png"),
            format!(r#"<Relationship Id="rLink" Type="{office}/hyperlink" Target="https://example.com/a" TargetMode="External"/>"#),
        ].concat())),
        ("word/document.xml", format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#)),
        ("word/styles.xml", format!(r#"<w:styles {NS}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:sz w:val="32"/></w:rPr></w:style></w:styles>"#)),
        ("word/numbering.xml", format!(r#"<w:numbering {NS}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#)),
        ("word/footnotes.xml", format!(r#"<w:footnotes {NS}><w:footnote w:id="1">{}</w:footnote></w:footnotes>"#, para("각주 내용"))),
        ("word/header1.xml", format!(r#"<w:hdr {NS}>{}</w:hdr>"#, para("머리말 글"))),
        ("word/footer1.xml", format!(r#"<w:ftr {NS}>{}<w:p><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"#, para("꼬리말 글"))),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.start_file("word/media/a.png", options).unwrap();
    zip.write_all(PNG).unwrap();
    zip.finish().unwrap().into_inner()
}

#[derive(Default)]
struct Seen {
    text: String,
    tables: usize,
    pictures: usize,
    equations: usize,
    footnotes: usize,
    headers: usize,
    footers: usize,
}

fn walk(paragraphs: &[Paragraph], seen: &mut Seen) {
    for paragraph in paragraphs {
        seen.text.push_str(&paragraph.text);
        seen.text.push('\n');
        for control in &paragraph.controls {
            match control {
                Control::Table(table) => {
                    seen.tables += 1;
                    for cell in &table.cells {
                        walk(&cell.paragraphs, seen);
                    }
                }
                Control::Picture(_) => seen.pictures += 1,
                Control::Equation(_) => seen.equations += 1,
                Control::Footnote(note) => {
                    seen.footnotes += 1;
                    walk(&note.paragraphs, seen);
                }
                Control::Header(header) => {
                    seen.headers += 1;
                    walk(&header.paragraphs, seen);
                }
                Control::Footer(footer) => {
                    seen.footers += 1;
                    walk(&footer.paragraphs, seen);
                }
                _ => {}
            }
        }
    }
}

fn check(document: &Document) {
    let mut seen = Seen::default();
    for section in &document.sections {
        walk(&section.paragraphs, &mut seen);
    }
    for text in TEXTS {
        assert!(
            seen.text.contains(text),
            "missing {text:?} in:\n{}",
            seen.text
        );
    }
    assert_eq!(
        (seen.tables, seen.pictures, seen.equations, seen.footnotes),
        (2, 1, 1, 1)
    );
    assert_eq!((seen.headers, seen.footers), (1, 1));
}

fn part(docx: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(docx)).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn docx_to_hwpx_and_back() {
    let source = docx();
    assert!(dw_convert::is_docx(&source));

    let (hwpx, report) = dw_convert::docx_to_hwpx(&source).unwrap();
    assert!(report.is_empty(), "{}", report.to_json());
    check(&rhwp::parser::parse_document(&hwpx).unwrap());

    let export = dw_convert::hwp_to_docx(&hwpx).unwrap();
    assert!(export.report.is_empty(), "{}", export.report.to_json());
    let body = part(&export.bytes, "word/document.xml");
    for expected in [
        "w:gridSpan w:val=\"2\"",
        "<m:f>",
        "w:footnoteReference",
        "<w:hyperlink",
        "DDEEFF",
        "w:num=\"2\"",
        "<pic:pic",
    ] {
        assert!(body.contains(expected), "{expected} missing in {body}");
    }

    // The exported file reads back with the same content.
    let (again, _) = dw_convert::import_docx(&export.bytes).unwrap();
    check(&again);
}

#[test]
fn garbage_is_an_error() {
    assert!(!dw_convert::is_docx(b"not a document"));
    assert!(dw_convert::docx_to_hwpx(b"PK\x03\x04broken").is_err());
    assert!(dw_convert::hwp_to_docx(b"not a document").is_err());
}

#[test]
fn table_rows_past_the_limit_are_reported() {
    let rows = "<w:tr><w:tc><w:p/></w:tc></w:tr>".repeat(5002);
    let document = format!(
        r#"<w:document {NS}><w:body><w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{rows}</w:tbl><w:p/></w:body></w:document>"#
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(document.as_bytes()).unwrap();
    let source = zip.finish().unwrap().into_inner();

    let (_, report) = dw_convert::import_docx(&source).unwrap();
    assert_eq!(report.count("table.rows"), 2, "{}", report.to_json());
}

#[test]
fn only_an_exact_row_height_goes_below_one_line() {
    let row = |rule: &str| {
        format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="125"{rule}/></w:trPr><w:tc><w:p/></w:tc></w:tr>"#
        )
    };
    let document = format!(
        r#"<w:document {NS}><w:body><w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>{}{}</w:tbl><w:p/></w:body></w:document>"#,
        row(r#" w:hRule="exact""#),
        row(r#" w:hRule="atLeast""#),
    );
    let source = package(&[("word/document.xml", document)]);

    let (document, _) = dw_convert::import_docx(&source).unwrap();
    let heights: Vec<u32> = document.sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Table(table) => Some(table.cells.iter().map(|c| c.height).collect()),
            _ => None,
        })
        .unwrap();
    assert_eq!(heights, [625, 1600]);
}

/// The height in pixels of a shaded one-cell table row as the engine draws it.
fn drawn_row_height(row: &str, cell: &str) -> f64 {
    let document = format!(
        r#"<w:document {NS}><w:body><w:tbl><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:trPr>{row}</w:trPr><w:tc><w:tcPr><w:shd w:val="clear" w:fill="1F3A5F"/></w:tcPr>{cell}</w:tc></w:tr></w:tbl><w:p/></w:body></w:document>"#
    );
    let source = package(&[("word/document.xml", document)]);
    let (hwpx, _) = dw_convert::docx_to_hwpx(&source).unwrap();
    let core = rhwp::document_core::DocumentCore::from_bytes(&hwpx).unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    let bar = svg
        .split('<')
        .find(|tag| tag.starts_with("rect") && tag.contains("#1f3a5f"))
        .unwrap();
    let height = bar.split(" height=\"").nth(1).unwrap();
    height.split('"').next().unwrap().parse().unwrap()
}

#[test]
fn an_exact_row_without_text_is_drawn_at_its_height() {
    let exact = r#"<w:trHeight w:val="125" w:hRule="exact"/>"#;
    let spaced = r#"<w:p><w:pPr><w:spacing w:before="100" w:after="100" w:line="300" w:lineRule="exact"/></w:pPr></w:p>"#;
    for cell in ["<w:p/>", spaced, "<w:p/><w:p/>"] {
        let height = drawn_row_height(exact, cell);
        assert!((height - 125.0 / 15.0).abs() < 0.1, "{cell}: {height}");
    }
    // Text is not clipped or shrunk, so its row still grows.
    let text = drawn_row_height(exact, "<w:p><w:r><w:t>가</w:t></w:r></w:p>");
    assert!(text > 13.0, "{text}");
}

#[test]
fn formatting_without_a_counterpart_is_reported() {
    let document = format!(
        r#"<w:document {NS}><w:body><w:p><w:r><w:rPr><w:caps/><w:smallCaps w:val="0"/></w:rPr><w:t>a</w:t></w:r></w:p><w:sectPr><w:textDirection w:val="tbRl"/></w:sectPr></w:body></w:document>"#
    );
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(document.as_bytes()).unwrap();
    let source = zip.finish().unwrap().into_inner();

    let (_, report) = dw_convert::import_docx(&source).unwrap();
    assert_eq!(report.count("text.caps"), 1, "{}", report.to_json());
    assert_eq!(
        report.count("section.textDirection"),
        1,
        "{}",
        report.to_json()
    );
}

/// A package of the given parts.
fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn horizontal_text_direction_is_not_a_loss() {
    let document = format!(
        r#"<w:document {NS}><w:body><w:p/><w:sectPr><w:textDirection w:val="lrTb"/></w:sectPr></w:body></w:document>"#
    );
    let source = package(&[("word/document.xml", document)]);

    let (_, report) = dw_convert::import_docx(&source).unwrap();
    assert_eq!(
        report.count("section.textDirection"),
        0,
        "{}",
        report.to_json()
    );
}

#[test]
fn only_the_branch_the_reader_takes_is_reported() {
    let run = r#"<w:r><w:rPr><w:caps/></w:rPr><w:t>a</w:t></w:r>"#;
    let border = r#"<w:r><w:rPr><w:bdr w:val="single"/></w:rPr><w:t>b</w:t></w:r>"#;
    // In a paragraph the reader takes Choice, between paragraphs Fallback.
    let document = format!(
        r#"<w:document {NS}><w:body><w:p><mc:AlternateContent><mc:Choice>{run}</mc:Choice><mc:Fallback>{run}{border}</mc:Fallback></mc:AlternateContent></w:p><mc:AlternateContent><mc:Choice><w:p>{border}</w:p></mc:Choice><mc:Fallback><w:p>{run}</w:p></mc:Fallback></mc:AlternateContent></w:body></w:document>"#
    );
    let source = package(&[("word/document.xml", document)]);

    let (_, report) = dw_convert::import_docx(&source).unwrap();
    assert_eq!(report.count("text.caps"), 2, "{}", report.to_json());
    assert_eq!(report.count("text.border"), 0, "{}", report.to_json());
}

#[test]
fn formatting_in_styles_headers_and_notes_is_reported() {
    let document = format!(
        r#"<w:document {NS}><w:body><w:p><w:pPr><w:pStyle w:val="Head"/></w:pPr><w:r><w:footnoteReference w:id="1"/></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="h"/></w:sectPr></w:body></w:document>"#
    );
    // `Base` counts through `Head`; `Unused` does not.
    let styles = format!(
        r#"<w:styles {NS}><w:style w:type="paragraph" w:styleId="Base"><w:rPr><w:caps/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Head"><w:basedOn w:val="Base"/><w:rPr><w:rtl/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Unused"><w:rPr><w:effect w:val="shimmer"/></w:rPr></w:style></w:styles>"#
    );
    let header = format!(
        r#"<w:hdr {NS}><w:p><w:r><w:rPr><w:bdr w:val="single"/></w:rPr><w:t>h</w:t></w:r></w:p></w:hdr>"#
    );
    let footnotes = format!(
        r#"<w:footnotes {NS}><w:footnote w:id="1"><w:p><w:pPr><w:framePr w:dropCap="drop"/></w:pPr></w:p></w:footnote></w:footnotes>"#
    );
    let relations = concat!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="h" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/>"#,
        r#"</Relationships>"#
    );
    let source = package(&[
        ("word/document.xml", document),
        ("word/styles.xml", styles),
        ("word/header1.xml", header),
        ("word/footnotes.xml", footnotes),
        ("word/_rels/document.xml.rels", relations.to_string()),
    ]);

    let (_, report) = dw_convert::import_docx(&source).unwrap();
    for code in [
        "text.caps",
        "text.rightToLeft",
        "text.border",
        "paragraph.frame",
    ] {
        assert_eq!(report.count(code), 1, "{code}: {}", report.to_json());
    }
    assert_eq!(report.count("text.effect"), 0, "{}", report.to_json());
}
