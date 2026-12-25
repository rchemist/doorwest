//! DOCX reader: package, sections, headers and footers.

mod body;
mod styles;
mod unsupported;
pub(crate) mod xml;

use std::collections::HashMap;
use std::io::{Cursor, Read};

use self::body::{Reader, Story};
use self::styles::{hu, number, val};
use self::xml::Element;
use crate::report::LossReport;
use crate::DocxError;
use rhwp::model::control::Control;
use rhwp::model::document::{Document, Section};
use rhwp::model::header_footer::{Footer, Header, HeaderFooterApply};
use rhwp::model::page::{ColumnDef, PageDef};
use rhwp::model::paragraph::{ColumnBreakType, Paragraph};

/// Limits on what is unpacked, against archives that expand without bound.
const MAX_ENTRY: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;
const MAX_TOTAL: u64 = 384 * 1024 * 1024;

/// Whether `data` is a DOCX package.
pub fn is_docx(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
        && zip::ZipArchive::new(Cursor::new(data))
            .is_ok_and(|mut archive| archive.by_name("word/document.xml").is_ok())
}

/// The unpacked package.
pub(crate) struct Package {
    entries: HashMap<String, Vec<u8>>,
}

/// A relationship of one part: target path (or URL) and whether it is external.
pub(crate) type Relations = HashMap<String, (String, String, bool)>;

impl Package {
    fn open(data: &[u8]) -> Result<Self, DocxError> {
        let failed = |e: &dyn std::fmt::Display| DocxError(format!("cannot read the package: {e}"));
        let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| failed(&e))?;
        let mut entries = HashMap::new();
        let mut total = 0u64;
        if archive.len() > MAX_ENTRIES {
            return Err(DocxError("the package has too many parts".into()));
        }
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(|e| failed(&e))?;
            let name = file
                .name()
                .map_err(|e| failed(&e))?
                .trim_start_matches('/')
                .to_string();
            let mut bytes = Vec::new();
            file.take(MAX_ENTRY + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| failed(&e))?;
            total += bytes.len() as u64;
            if bytes.len() as u64 > MAX_ENTRY || total > MAX_TOTAL {
                return Err(DocxError("the document expands beyond the limit".into()));
            }
            entries.insert(name, bytes);
        }
        Ok(Self { entries })
    }

    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        self.entries.get(name).map(Vec::as_slice)
    }

    pub fn part(&self, name: &str) -> Result<Option<Element>, DocxError> {
        self.bytes(name).map(xml::parse).transpose()
    }

    /// Relationships of the part `name`, with targets resolved to package paths.
    pub fn relations(&self, name: &str) -> Result<Relations, DocxError> {
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        let path = if folder.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{folder}/_rels/{file}.rels")
        };
        let mut out = Relations::new();
        let Some(root) = self.part(&path)? else {
            return Ok(out);
        };
        for item in root.children_named("Relationship") {
            let (Some(id), Some(target)) = (item.attribute("Id"), item.attribute("Target")) else {
                continue;
            };
            let external = item.attribute("TargetMode") == Some("External");
            let kind = item.attribute("Type").unwrap_or_default();
            let kind = kind.rsplit('/').next().unwrap_or_default().to_string();
            let target = if external {
                target.to_string()
            } else {
                resolve(folder, target)
            };
            out.insert(id.to_string(), (kind, target, external));
        }
        Ok(out)
    }
}

fn resolve(folder: &str, target: &str) -> String {
    let joined = match target.strip_prefix('/') {
        Some(absolute) => absolute.to_string(),
        None => format!("{folder}/{target}"),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Theme font names by the values of `asciiTheme` and `eastAsiaTheme`.
fn theme(root: Option<&Element>) -> styles::Theme {
    let mut out = styles::Theme::new();
    let Some(scheme) = root.and_then(|r| r.find("fontScheme")) else {
        return out;
    };
    for (element, prefix) in [("majorFont", "major"), ("minorFont", "minor")] {
        let Some(fonts) = scheme.child(element) else {
            continue;
        };
        let face = |name: &str| {
            fonts
                .child(name)
                .and_then(|f| f.attribute("typeface"))
                .filter(|f| !f.is_empty())
                .map(str::to_string)
        };
        let latin = face("latin");
        let korean = fonts
            .children_named("font")
            .find(|f| f.attribute("script") == Some("Hang"))
            .and_then(|f| f.attribute("typeface"))
            .map(str::to_string);
        for (key, value) in [
            ("Ascii", latin.clone()),
            ("HAnsi", latin.clone()),
            ("EastAsia", korean.or_else(|| face("ea"))),
            ("Bidi", face("cs")),
        ] {
            if let Some(value) = value {
                out.insert(format!("{prefix}{key}"), value);
            }
        }
    }
    out
}

/// Page geometry of a `w:sectPr`.
fn page_def(section: &Element) -> PageDef {
    let mut page = PageDef::a4_default();
    let at = |element: &Element, name: &str, fallback: i64| {
        number(element, name).map_or(fallback, hu).unsigned_abs() as u32
    };
    if let Some(size) = section.child("pgSz") {
        let width = at(size, "w", i64::from(page.width));
        let height = at(size, "h", i64::from(page.height));
        page.landscape = width > height;
        page.width = width.min(height).max(1000);
        page.height = width.max(height).max(1000);
    }
    if let Some(margin) = section.child("pgMar") {
        let top = at(margin, "top", 7200);
        let bottom = at(margin, "bottom", 7200);
        // Word's margin includes the header area; HWP stores the two apart.
        let header = at(margin, "header", 3600).min(top);
        let footer = at(margin, "footer", 3600).min(bottom);
        page.margin_top = header;
        page.margin_header = top - header;
        page.margin_bottom = footer;
        page.margin_footer = bottom - footer;
        page.margin_left = at(margin, "left", 7200);
        page.margin_right = at(margin, "right", 7200);
        page.margin_gutter = at(margin, "gutter", 0);
    }
    page
}

fn column_def(section: &Element) -> ColumnDef {
    let mut columns = ColumnDef {
        column_count: 1,
        same_width: true,
        ..Default::default()
    };
    let Some(element) = section.child("cols") else {
        return columns;
    };
    let explicit: Vec<&Element> = element.children_named("col").collect();
    let count = number(element, "num")
        .unwrap_or(explicit.len().max(1) as i64)
        .clamp(1, 16);
    columns.column_count = count as u16;
    let space = number(element, "space").unwrap_or(720);
    columns.spacing = hu(space).clamp(0, 30_000) as _;
    let unequal = matches!(element.attribute("equalWidth"), Some("0" | "false"));
    if unequal && explicit.len() == count as usize {
        columns.same_width = false;
        for column in explicit {
            columns
                .widths
                .push(hu(number(column, "w").unwrap_or(0)).clamp(0, 60_000) as _);
            columns
                .gaps
                .push(hu(number(column, "space").unwrap_or(0)).clamp(0, 30_000) as _);
        }
    }
    if matches!(element.attribute("sep"), Some("1" | "true")) {
        columns.separator_type = 1;
        columns.separator_width = 1;
    }
    columns
}

/// Reads DOCX bytes into the document model.
pub fn import_docx(data: &[u8]) -> Result<(Document, LossReport), DocxError> {
    let package = Package::open(data)?;
    let root = package
        .part("word/document.xml")?
        .ok_or_else(|| DocxError("not a word processing document".into()))?;
    let body = root
        .child("body")
        .ok_or_else(|| DocxError("the document has no body".into()))?;
    let relations = package.relations("word/document.xml")?;
    let related = |kind: &str, fallback: &str| {
        relations
            .values()
            .find(|r| r.0 == kind)
            .map_or_else(|| fallback.to_string(), |r| r.1.clone())
    };

    let mut report = LossReport::default();
    let theme = theme(
        package
            .part(&related("theme", "word/theme/theme1.xml"))?
            .as_ref(),
    );
    let styles_part = package.part(&related("styles", "word/styles.xml"))?;
    let sheet = styles::style_sheet(styles_part.as_ref(), &theme, &mut report);
    let lists = styles::lists(
        package
            .part(&related("numbering", "word/numbering.xml"))?
            .as_ref(),
    );
    let footnotes = package.part(&related("footnotes", "word/footnotes.xml"))?;
    let endnotes = package.part(&related("endnotes", "word/endnotes.xml"))?;
    let settings = package.part(&related("settings", "word/settings.xml"))?;
    let paired = settings
        .as_ref()
        .is_some_and(|s| s.child("evenAndOddHeaders").is_some());
    let footnote_relations = package.relations(&related("footnotes", "word/footnotes.xml"))?;
    let endnote_relations = package.relations(&related("endnotes", "word/endnotes.xml"))?;
    if package.bytes("word/comments.xml").is_some() {
        report.add("comment", "review comments");
    }
    if root.child("background").is_some() {
        report.add("page.background", "page background");
    }
    unsupported::report(
        &unsupported::Sources {
            document: &root,
            styles: styles_part.as_ref(),
            footnotes: footnotes.as_ref(),
            endnotes: endnotes.as_ref(),
            default_styles: [
                sheet.default_paragraph.as_deref(),
                sheet.default_table.as_deref(),
            ],
        },
        |id| {
            let target = &relations.get(id)?.1;
            package.part(target).ok().flatten()
        },
        &mut report,
    );

    let mut reader = Reader::new(&package, sheet, lists, theme, report);
    reader.notes(footnotes, footnote_relations, false);
    reader.notes(endnotes, endnote_relations, true);
    reader.relations = relations.clone();

    // The widest text area decides how large pictures and tables may be.
    let final_section = body.child("sectPr").cloned().unwrap_or_default();
    let width = |section: &Element| {
        let page = page_def(section);
        let paper = if page.landscape {
            page.height
        } else {
            page.width
        };
        i64::from(paper) - i64::from(page.margin_left) - i64::from(page.margin_right)
    };
    reader.text_width = width(&final_section).max(7200);

    // Paragraphs grouped by the section properties that end them.
    let mut chunks: Vec<(Vec<Paragraph>, Element)> = Vec::new();
    let mut current = Vec::new();
    for (paragraph, section) in reader.blocks(body, Story::Body) {
        current.push(paragraph);
        if let Some(section) = section {
            chunks.push((std::mem::take(&mut current), section));
        }
    }
    chunks.push((current, final_section));

    let mut sections: Vec<Section> = Vec::new();
    for (mut paragraphs, properties) in chunks {
        if paragraphs.is_empty() {
            paragraphs.push(reader.empty_paragraph());
        }
        let page = page_def(&properties);
        let columns = column_def(&properties);
        let listed = properties.child("cols").and_then(|c| number(c, "num"));
        if listed.is_some_and(|count| count > i64::from(columns.column_count)) {
            reader
                .report
                .add("columns.limit", "columns beyond the 16th");
        }
        let continuous = properties.child("type").map(val) == Some("continuous");
        if let Some(previous) = sections.last_mut() {
            let same = {
                let old = &previous.section_def.page_def;
                (old.width, old.height, old.margin_left, old.margin_right)
                    == (page.width, page.height, page.margin_left, page.margin_right)
            };
            if continuous && same {
                paragraphs[0].column_type = ColumnBreakType::MultiColumn;
                for reference in ["headerReference", "footerReference"] {
                    for _ in properties.children_named(reference) {
                        reader.report.add(
                            "headerFooter.continuous",
                            "header or footer of a section that continues on the same page",
                        );
                    }
                }
                let old = &previous.section_def.page_def;
                if (
                    old.margin_top,
                    old.margin_header,
                    old.margin_bottom,
                    old.margin_footer,
                ) != (
                    page.margin_top,
                    page.margin_header,
                    page.margin_bottom,
                    page.margin_footer,
                ) || properties.child("pgBorders").is_some()
                    || properties
                        .child("pgNumType")
                        .and_then(|p| number(p, "start"))
                        .is_some()
                {
                    reader.report.add(
                        "section.continuous",
                        "page settings of a section that continues on the same page",
                    );
                }
                body::prepend(&mut paragraphs[0], vec![Control::ColumnDef(columns)]);
                previous.paragraphs.append(&mut paragraphs);
                continue;
            }
        }
        let mut section = Section::default();
        section.section_def.page_def = page;
        section.section_def.page_border_fill.border_fill_id = 1;
        section.section_def.default_tab_spacing = 8000;
        section.section_def.column_spacing = columns.spacing;
        if let Some(start) = properties
            .child("pgNumType")
            .and_then(|p| number(p, "start"))
        {
            section.section_def.page_num = start.clamp(0, 60_000) as u16;
        }
        if properties.child("pgBorders").is_some() {
            reader.report.add("page.border", "page border");
        }

        let mut controls = vec![
            Control::SectionDef(Box::new(section.section_def.clone())),
            Control::ColumnDef(columns),
        ];
        let title_page = properties.child("titlePg").is_some();
        for (reference, is_header) in [("headerReference", true), ("footerReference", false)] {
            for item in properties.children_named(reference) {
                let kind = item.attribute("type").unwrap_or("default");
                let apply = match (kind, paired) {
                    ("default", false) => HeaderFooterApply::Both,
                    ("default", true) => HeaderFooterApply::Odd,
                    ("even", true) => HeaderFooterApply::Even,
                    ("first", _) if title_page => {
                        // Only hiding the first page's header can be expressed.
                        let Some(content) = reader.header_footer(item, false) else {
                            continue;
                        };
                        if content.iter().any(|p| !p.text.trim().is_empty()) {
                            reader.report.add(
                                "headerFooter.firstPage",
                                "different header or footer on the first page",
                            );
                        } else if is_header {
                            section.section_def.hide_header = true;
                        } else {
                            section.section_def.hide_footer = true;
                        }
                        continue;
                    }
                    _ => continue,
                };
                let Some(paragraphs) = reader.header_footer(item, true) else {
                    continue;
                };
                let text_width = width(&properties).max(0) as u32;
                let text_height = if is_header {
                    section.section_def.page_def.margin_header
                } else {
                    section.section_def.page_def.margin_footer
                };
                controls.push(if is_header {
                    Control::Header(Box::new(Header {
                        apply_to: apply,
                        paragraphs,
                        raw_attr: apply as u32,
                        text_width,
                        text_height,
                        ..Default::default()
                    }))
                } else {
                    Control::Footer(Box::new(Footer {
                        apply_to: apply,
                        paragraphs,
                        raw_attr: apply as u32,
                        text_width,
                        text_height,
                        ..Default::default()
                    }))
                });
            }
        }
        controls[0] = Control::SectionDef(Box::new(section.section_def.clone()));
        body::prepend(&mut paragraphs[0], controls);
        section.paragraphs = paragraphs;
        sections.push(section);
    }

    let (info, bins, report) = reader.finish();
    let mut document = Document::default();
    document.doc_info = info;
    document.doc_info.bin_data_list = bins.doc_info.bin_data_list;
    document.bin_data_content = bins.bin_data_content;
    document.doc_properties.section_count = sections.len() as u16;
    document.doc_properties.page_start_num = 1;
    document.doc_properties.footnote_start_num = 1;
    document.doc_properties.endnote_start_num = 1;
    document.doc_properties.picture_start_num = 1;
    document.doc_properties.table_start_num = 1;
    document.doc_properties.equation_start_num = 1;
    document.sections = sections;
    Ok((document, report))
}

/// Reads DOCX bytes and writes them as HWPX.
pub fn docx_to_hwpx(data: &[u8]) -> Result<(Vec<u8>, LossReport), DocxError> {
    let (document, mut report) = import_docx(data)?;
    let saved = rhwp::serializer::serialize_hwpx_with_report(&document)
        .map_err(|e| DocxError(format!("cannot write HWPX: {e}")))?;
    for _ in 0..saved.content_loss().losses().len() {
        report.add("hwpx.save", "content the HWPX writer could not keep");
    }
    Ok((saved.into_bytes(), report))
}
