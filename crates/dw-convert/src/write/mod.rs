//! DOCX writer: package, sections, styles, numbering, notes, headers and footers.

mod drawing;
mod para;
mod props;
mod styles;
mod table;

pub(crate) use self::drawing::image_type;

use std::collections::HashMap;
use std::io::{Cursor, Write};

use self::para::Story;
use self::props::{number_format, twips};
use crate::report::{DocxExport, LossReport};
use crate::DocxError;
use rhwp::model::control::{AutoNumberType, Control, PageNumberPos};
use rhwp::model::document::{Document, Section};
use rhwp::model::footnote::{FootnoteShape, NumberFormat};
use rhwp::model::header_footer::HeaderFooterApply;
use rhwp::model::page::{ColumnDef, PageDef};
use rhwp::model::paragraph::Paragraph;

pub(super) const REL_HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NAMESPACES: &str = concat!(
    "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" ",
    "xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" ",
    "xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\" ",
    "xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" ",
    "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" ",
    "xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" ",
    "xmlns:wps=\"http://schemas.microsoft.com/office/word/2010/wordprocessingShape\""
);
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Escapes text for XML content and attributes, dropping characters XML forbids.
pub(super) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
            other => out.push(other),
        }
    }
    out
}

/// One XML part and its relationships.
#[derive(Default)]
pub(super) struct Part {
    relations: Vec<(String, String, bool)>,
}

impl Part {
    /// Returns the id of the relationship to `target`, adding it once.
    pub(super) fn relate(&mut self, kind: &str, target: &str, external: bool) -> String {
        let found = self
            .relations
            .iter()
            .position(|(k, t, e)| k == kind && t == target && *e == external);
        let index = found.unwrap_or_else(|| {
            self.relations
                .push((kind.to_string(), target.to_string(), external));
            self.relations.len() - 1
        });
        format!("rId{}", index + 1)
    }

    fn xml(&self) -> Option<String> {
        if self.relations.is_empty() {
            return None;
        }
        let mut out = format!(
            "{DECLARATION}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
        );
        for (index, (kind, target, external)) in self.relations.iter().enumerate() {
            out.push_str(&format!(
                "<Relationship Id=\"rId{}\" Type=\"{kind}\" Target=\"{}\"{}/>",
                index + 1,
                escape(target),
                if *external {
                    " TargetMode=\"External\""
                } else {
                    ""
                }
            ));
        }
        out.push_str("</Relationships>");
        Some(out)
    }
}

pub(super) struct Writer<'a> {
    pub(super) doc: &'a Document,
    pub(super) report: LossReport,
    pub(super) run_cache: HashMap<u32, String>,
    pub(super) drawings: u32,
    pub(super) bookmarks: u32,
    pub(super) in_text_box: bool,
    pub(super) outline_numbering: u16,
    media: Vec<(u16, String, &'static str, Vec<u8>)>,
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    footnote_part: Part,
    endnote_part: Part,
}

impl Writer<'_> {
    /// Relates `part` to the picture of BinData `id`, storing its bytes once.
    pub(super) fn media(
        &mut self,
        id: u16,
        bytes: Vec<u8>,
        extension: &'static str,
        content_type: &'static str,
        part: &mut Part,
    ) -> String {
        let name = match self.media.iter().find(|m| m.0 == id) {
            Some(media) => media.1.clone(),
            None => {
                let name = format!("image{}.{extension}", self.media.len() + 1);
                self.media.push((id, name.clone(), content_type, bytes));
                name
            }
        };
        part.relate(&format!("{REL}/image"), &format!("media/{name}"), false)
    }

    pub(super) fn add_note(&mut self, paragraphs: &[Paragraph], end: bool) -> usize {
        let story = if end { Story::Endnote } else { Story::Footnote };
        let mut part = std::mem::take(if end {
            &mut self.endnote_part
        } else {
            &mut self.footnote_part
        });
        let content = self.story(paragraphs, story, &mut part, None);
        let (notes, tag) = if end {
            self.endnote_part = part;
            (&mut self.endnotes, "endnote")
        } else {
            self.footnote_part = part;
            (&mut self.footnotes, "footnote")
        };
        let id = notes.len() + 1;
        notes.push(format!("<w:{tag} w:id=\"{id}\">{content}</w:{tag}>"));
        id
    }
}

/// Header and footer content in force while walking the sections.
#[derive(Default, Clone)]
struct Margins<'a> {
    headers: [Option<&'a [Paragraph]>; 3],
    footers: [Option<&'a [Paragraph]>; 3],
    page_number: Option<&'a PageNumberPos>,
}

fn apply_index(apply: HeaderFooterApply) -> usize {
    match apply {
        HeaderFooterApply::Both => 0,
        HeaderFooterApply::Odd => 1,
        HeaderFooterApply::Even => 2,
    }
}

/// A run of paragraphs sharing one column layout: one DOCX section.
struct Span<'a> {
    section: &'a Section,
    paragraphs: std::ops::Range<usize>,
    columns: Option<&'a ColumnDef>,
    /// Whether this is the first span of its HWP section (starts a new page).
    first: bool,
}

fn spans(doc: &Document) -> Vec<Span<'_>> {
    let mut out = Vec::new();
    for section in &doc.sections {
        let mut start = 0;
        let mut columns = None;
        let mut first = true;
        for (index, paragraph) in section.paragraphs.iter().enumerate() {
            let definition = paragraph.controls.iter().find_map(|c| match c {
                Control::ColumnDef(definition) => Some(definition),
                _ => None,
            });
            if let Some(definition) = definition {
                if index > start {
                    out.push(Span {
                        section,
                        paragraphs: start..index,
                        columns,
                        first,
                    });
                    first = false;
                    start = index;
                }
                columns = Some(definition);
            }
        }
        out.push(Span {
            section,
            paragraphs: start..section.paragraphs.len(),
            columns,
            first,
        });
    }
    out
}

fn page_size(page: &PageDef) -> (i64, i64) {
    let (width, height) = (i64::from(page.width), i64::from(page.height));
    if page.landscape {
        (height, width)
    } else {
        (width, height)
    }
}

fn columns_xml(columns: Option<&ColumnDef>, content_width: i64) -> String {
    let Some(c) = columns.filter(|c| c.column_count > 1) else {
        return "<w:cols w:space=\"720\"/>".into();
    };
    let separator = if c.separator_type != 0 {
        " w:sep=\"1\""
    } else {
        ""
    };
    let spacing = twips(i64::from(c.spacing)).max(0);
    if c.same_width || c.widths.len() != usize::from(c.column_count) {
        return format!(
            "<w:cols w:num=\"{}\" w:space=\"{spacing}\"{separator}/>",
            c.column_count
        );
    }
    let mut out = format!(
        "<w:cols w:num=\"{}\" w:equalWidth=\"0\"{separator}>",
        c.column_count
    );
    for (index, &width) in c.widths.iter().enumerate() {
        let mut width = i64::from(width as u16);
        let mut gap = c
            .gaps
            .get(index)
            .map_or(i64::from(c.spacing), |&g| i64::from(g as u16));
        if c.proportional_widths {
            width = width * content_width / 32768;
            gap = gap * content_width / 32768;
        }
        out.push_str(&format!(
            "<w:col w:w=\"{}\" w:space=\"{}\"/>",
            twips(width).max(1),
            twips(gap).max(0)
        ));
    }
    out.push_str("</w:cols>");
    out
}

fn note_number_format(format: NumberFormat) -> &'static str {
    match format {
        NumberFormat::CircledDigit => "decimalEnclosedCircle",
        NumberFormat::UpperRoman => "upperRoman",
        NumberFormat::LowerRoman => "lowerRoman",
        NumberFormat::UpperAlpha | NumberFormat::CircledUpperAlpha => "upperLetter",
        NumberFormat::LowerAlpha | NumberFormat::CircledLowerAlpha => "lowerLetter",
        NumberFormat::HangulSyllable | NumberFormat::CircledHangulSyllable => "ganada",
        NumberFormat::HangulJamo | NumberFormat::CircledHangulJamo => "chosung",
        NumberFormat::HangulDigit => "koreanDigital",
        NumberFormat::HanjaDigit | NumberFormat::CircledHanjaDigit => "chineseCounting",
        NumberFormat::HanjaGapEulHanja => "ideographTraditional",
        NumberFormat::FourSymbol => "chicago",
        _ => "decimal",
    }
}

fn note_properties(tag: &str, shape: &FootnoteShape) -> String {
    format!(
        "<w:{tag}><w:numFmt w:val=\"{}\"/><w:numStart w:val=\"{}\"/></w:{tag}>",
        note_number_format(shape.number_format),
        shape.start_number.max(1)
    )
}

impl<'a> Writer<'a> {
    /// Takes the header, footer and page number controls of a section.
    fn update_margins(&mut self, section: &'a Section, margins: &mut Margins<'a>) {
        let mut headers: [Option<&'a [Paragraph]>; 3] = [None; 3];
        let mut footers: [Option<&'a [Paragraph]>; 3] = [None; 3];
        for paragraph in &section.paragraphs {
            for control in &paragraph.controls {
                let (slot, paragraphs) = match control {
                    Control::Header(h) => (
                        &mut headers[apply_index(h.apply_to)],
                        h.paragraphs.as_slice(),
                    ),
                    Control::Footer(f) => (
                        &mut footers[apply_index(f.apply_to)],
                        f.paragraphs.as_slice(),
                    ),
                    Control::PageNumberPos(position) => {
                        margins.page_number = (position.position != 0).then_some(position);
                        continue;
                    }
                    _ => continue,
                };
                if slot.replace(paragraphs).is_some() {
                    self.report.add(
                        "headerFooter.repeated",
                        "header or footer that changes within a section",
                    );
                }
            }
        }
        for (current, new) in [
            (&mut margins.headers, headers),
            (&mut margins.footers, footers),
        ] {
            // A definition for all pages replaces the odd and even ones, and the reverse.
            if new[0].is_some() {
                *current = [new[0], new[1], new[2]];
            } else if new[1].is_some() || new[2].is_some() {
                if new[1].is_some() {
                    current[1] = new[1];
                }
                if new[2].is_some() {
                    current[2] = new[2];
                }
            }
        }
    }

    /// The paragraph holding the page number, for a header (`top`) or footer.
    fn page_number_paragraph(
        &mut self,
        position: &PageNumberPos,
        top: bool,
        even: bool,
    ) -> Option<String> {
        let (is_top, align) = match position.position {
            1 => (true, "left"),
            2 => (true, "center"),
            3 => (true, "right"),
            4 => (false, "left"),
            5 => (false, "center"),
            6 => (false, "right"),
            7 => (true, if even { "left" } else { "right" }),
            8 => (false, if even { "left" } else { "right" }),
            9 => (true, if even { "right" } else { "left" }),
            10 => (false, if even { "right" } else { "left" }),
            _ => return None,
        };
        if is_top != top {
            return None;
        }
        let text = |c: char| {
            if c == '\0' {
                String::new()
            } else {
                format!(
                    "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                    escape(&c.to_string())
                )
            }
        };
        let dash = |lead: bool| {
            if position.dash_char == '\0' {
                String::new()
            } else {
                let c = escape(&position.dash_char.to_string());
                let value = if lead {
                    format!("{c} ")
                } else {
                    format!(" {c}")
                };
                format!("<w:r><w:t xml:space=\"preserve\">{value}</w:t></w:r>")
            }
        };
        Some(format!(
            "<w:p><w:pPr><w:jc w:val=\"{align}\"/></w:pPr>{}{}<w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple>{}{}</w:p>",
            dash(true),
            text(position.prefix_char),
            text(position.suffix_char),
            dash(false)
        ))
    }
}

/// Writes `doc` as a DOCX package.
pub fn export_docx(doc: &Document) -> Result<DocxExport, DocxError> {
    let mut writer = Writer {
        doc,
        report: LossReport::default(),
        run_cache: HashMap::new(),
        drawings: 0,
        bookmarks: 0,
        in_text_box: false,
        outline_numbering: 0,
        media: Vec::new(),
        footnotes: Vec::new(),
        endnotes: Vec::new(),
        footnote_part: Part::default(),
        endnote_part: Part::default(),
    };
    let mut body = Part::default();
    body.relate(&format!("{REL}/styles"), "styles.xml", false);
    body.relate(&format!("{REL}/settings"), "settings.xml", false);
    body.relate(&format!("{REL}/numbering"), "numbering.xml", false);
    body.relate(&format!("{REL}/footnotes"), "footnotes.xml", false);
    body.relate(&format!("{REL}/endnotes"), "endnotes.xml", false);

    // Extra parts: file name, root element, content, relationships.
    let mut parts: Vec<(String, &'static str, String, Part)> = Vec::new();
    let mut margins = Margins::default();
    let spans = spans(doc);
    let paired = doc.sections.iter().any(|section| {
        section
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .any(|c| match c {
                Control::Header(h) => h.apply_to != HeaderFooterApply::Both,
                Control::Footer(f) => f.apply_to != HeaderFooterApply::Both,
                Control::PageNumberPos(p) => p.position >= 7,
                _ => false,
            })
    });

    let mut content = String::new();
    let mut last_section = String::new();
    for (index, span) in spans.iter().enumerate() {
        let def = &span.section.section_def;
        writer.outline_numbering = def.outline_numbering_id;
        if span.first {
            writer.update_margins(span.section, &mut margins);
            if !def.master_pages.is_empty() {
                writer
                    .report
                    .add("masterPage", "master page not carried over");
            }
        }

        let mut sect = String::from("<w:sectPr>");
        let mut hide = (def.hide_header, def.hide_footer, false);
        if let Some(paragraph) = span.section.paragraphs.first() {
            for control in &paragraph.controls {
                if let Control::PageHide(page_hide) = control {
                    hide.0 |= page_hide.hide_header;
                    hide.1 |= page_hide.hide_footer;
                    hide.2 |= page_hide.hide_page_num;
                }
            }
        }
        if span.first {
            for paragraph in span.section.paragraphs.iter().skip(1) {
                for control in &paragraph.controls {
                    if matches!(control, Control::PageHide(_)) {
                        writer.report.add(
                            "pageHide",
                            "header, footer or number hidden on a later page",
                        );
                    }
                }
            }
        }
        let title_page = span.first && (hide.0 || hide.1 || hide.2);
        let mut kinds = vec![("default", false, false)];
        if paired {
            kinds.push(("even", true, false));
        }
        if title_page {
            kinds.push(("first", false, true));
        }
        for top in [true, false] {
            let (tag, root, current) = if top {
                ("headerReference", "hdr", margins.headers)
            } else {
                ("footerReference", "ftr", margins.footers)
            };
            for &(kind, even, first) in &kinds {
                let mut part = Part::default();
                let hidden = first && if top { hide.0 } else { hide.1 };
                let paragraphs = current[if even { 2 } else { 1 }].or(current[0]);
                let mut inner = match paragraphs {
                    Some(paragraphs) if !hidden => {
                        writer.story(paragraphs, Story::HeaderFooter, &mut part, None)
                    }
                    _ => String::new(),
                };
                if let Some(position) = margins.page_number {
                    if !(first && hide.2) {
                        if let Some(number) = writer.page_number_paragraph(position, top, even) {
                            inner.push_str(&number);
                        }
                    }
                }
                if inner.is_empty() {
                    inner.push_str("<w:p/>");
                }
                let name = format!(
                    "{}{}.xml",
                    if top { "header" } else { "footer" },
                    parts.len() + 1
                );
                let kind_url = format!("{REL}/{}", if top { "header" } else { "footer" });
                let id = body.relate(&kind_url, &name, false);
                sect.push_str(&format!("<w:{tag} w:type=\"{kind}\" r:id=\"{id}\"/>"));
                parts.push((name, root, inner, part));
            }
        }
        if def.text_direction != 0 {
            writer
                .report
                .add("section.textDirection", "vertical text of a section");
        }
        sect.push_str(&note_properties("footnotePr", &def.footnote_shape));
        sect.push_str(&note_properties("endnotePr", &def.endnote_shape));
        if !span.first {
            sect.push_str("<w:type w:val=\"continuous\"/>");
        }

        let page = &def.page_def;
        let (width, height) = page_size(page);
        sect.push_str(&format!(
            "<w:pgSz w:w=\"{}\" w:h=\"{}\"{}/>",
            twips(width),
            twips(height),
            if page.landscape {
                " w:orient=\"landscape\""
            } else {
                ""
            }
        ));
        // HWP's body starts below the header area; Word's margin includes it.
        let value = |v: u32| twips(i64::from(v));
        sect.push_str(&format!(
            "<w:pgMar w:top=\"{}\" w:right=\"{}\" w:bottom=\"{}\" w:left=\"{}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"{}\"/>",
            value(page.margin_top.saturating_add(page.margin_header)),
            value(page.margin_right),
            value(page.margin_bottom.saturating_add(page.margin_footer)),
            value(page.margin_left),
            value(page.margin_top),
            value(page.margin_bottom),
            value(page.margin_gutter)
        ));

        let border_id = def.page_border_fill.border_fill_id;
        if let Some(fill) = writer.border_fill(border_id) {
            use rhwp::model::style::BorderLineType;
            if fill
                .borders
                .iter()
                .any(|b| b.line_type != BorderLineType::None && b.width > 0)
            {
                let spacing = &def.page_border_fill;
                sect.push_str("<w:pgBorders w:offsetFrom=\"text\">");
                for (side, line, space) in [
                    ("top", &fill.borders[2], spacing.spacing_top),
                    ("left", &fill.borders[0], spacing.spacing_left),
                    ("bottom", &fill.borders[3], spacing.spacing_bottom),
                    ("right", &fill.borders[1], spacing.spacing_right),
                ] {
                    let space = (i64::from(space) / 100).clamp(0, 31);
                    sect.push_str(&props::border(side, line, space));
                }
                sect.push_str("</w:pgBorders>");
            }
        }

        let mut restart = (span.first && def.page_num > 0).then_some(def.page_num);
        for paragraph in &span.section.paragraphs[span.paragraphs.clone()] {
            for control in &paragraph.controls {
                if let Control::NewNumber(number) = control {
                    if number.number_type == AutoNumberType::Page {
                        restart = Some(number.number);
                    }
                }
            }
        }
        let page_format = margins
            .page_number
            .map(|p| number_format(p.format).0)
            .unwrap_or("decimal");
        sect.push_str(&format!("<w:pgNumType w:fmt=\"{page_format}\""));
        if let Some(start) = restart {
            sect.push_str(&format!(" w:start=\"{start}\""));
        }
        sect.push_str("/>");

        let content_width = width
            - i64::from(page.margin_left)
            - i64::from(page.margin_right)
            - i64::from(page.margin_gutter);
        sect.push_str(&columns_xml(span.columns, content_width.max(0)));
        if title_page {
            sect.push_str("<w:titlePg/>");
        }
        sect.push_str("</w:sectPr>");

        let paragraphs = &span.section.paragraphs[span.paragraphs.clone()];
        if index + 1 == spans.len() {
            content.push_str(&writer.story(paragraphs, Story::Body, &mut body, None));
            last_section = sect;
        } else if paragraphs.is_empty() {
            content.push_str(&format!("<w:p><w:pPr>{sect}</w:pPr></w:p>"));
        } else {
            content.push_str(&writer.story(paragraphs, Story::Body, &mut body, Some(sect)));
        }
    }
    let document = format!(
        "{DECLARATION}<w:document {NAMESPACES}><w:body>{content}{last_section}</w:body></w:document>"
    );

    let styles = writer.styles();
    let numbering = writer.numbering();
    let settings = format!(
        "{DECLARATION}<w:settings {NAMESPACES}><w:defaultTabStop w:val=\"800\"/>{}<w:characterSpacingControl w:val=\"doNotCompress\"/><w:footnotePr><w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/></w:footnotePr><w:endnotePr><w:endnote w:id=\"-1\"/><w:endnote w:id=\"0\"/></w:endnotePr><w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>",
        if paired { "<w:evenAndOddHeaders/>" } else { "" }
    );
    let notes = |root: &str, tag: &str, list: &[String]| {
        format!(
            "{DECLARATION}<w:{root} {NAMESPACES}><w:{tag} w:type=\"separator\" w:id=\"-1\"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}><w:{tag} w:type=\"continuationSeparator\" w:id=\"0\"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}>{}</w:{root}>",
            list.concat()
        )
    };

    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut overrides = String::new();
    let mut declare = |name: &str, kind: &str| {
        overrides.push_str(&format!(
            "<Override PartName=\"/word/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>"
        ));
    };
    for (name, kind) in [
        ("document.xml", "document.main"),
        ("styles.xml", "styles"),
        ("settings.xml", "settings"),
        ("numbering.xml", "numbering"),
        ("footnotes.xml", "footnotes"),
        ("endnotes.xml", "endnotes"),
    ] {
        declare(name, kind);
    }
    let mut add = |name: String, text: String| files.push((name, text.into_bytes()));
    add("word/document.xml".into(), document);
    add("word/styles.xml".into(), styles);
    add("word/settings.xml".into(), settings);
    add("word/numbering.xml".into(), numbering);
    add(
        "word/footnotes.xml".into(),
        notes("footnotes", "footnote", &writer.footnotes),
    );
    add(
        "word/endnotes.xml".into(),
        notes("endnotes", "endnote", &writer.endnotes),
    );
    for (name, root, inner, part) in &parts {
        declare(name, if *root == "hdr" { "header" } else { "footer" });
        add(
            format!("word/{name}"),
            format!("{DECLARATION}<w:{root} {NAMESPACES}>{inner}</w:{root}>"),
        );
        if let Some(rels) = part.xml() {
            add(format!("word/_rels/{name}.rels"), rels);
        }
    }
    for (name, part) in [
        ("document.xml", &body),
        ("footnotes.xml", &writer.footnote_part),
        ("endnotes.xml", &writer.endnote_part),
    ] {
        if let Some(rels) = part.xml() {
            add(format!("word/_rels/{name}.rels"), rels);
        }
    }

    let mut types = format!(
        "{DECLARATION}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>"
    );
    let mut seen = Vec::new();
    for (_, name, content_type, _) in &writer.media {
        let extension = name.rsplit('.').next().unwrap_or_default();
        if !seen.contains(&extension) {
            seen.push(extension);
            types.push_str(&format!(
                "<Default Extension=\"{extension}\" ContentType=\"{content_type}\"/>"
            ));
        }
    }
    types.push_str(&overrides);
    types.push_str("</Types>");
    add("[Content_Types].xml".into(), types);
    add(
        "_rels/.rels".into(),
        format!(
            "{DECLARATION}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{REL}/officeDocument\" Target=\"word/document.xml\"/></Relationships>"
        ),
    );
    for (_, name, _, bytes) in std::mem::take(&mut writer.media) {
        files.push((format!("word/media/{name}"), bytes));
    }

    Ok(DocxExport {
        bytes: package(&files)?,
        report: writer.report,
    })
}

fn package(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, DocxError> {
    let failed = |e: &dyn std::fmt::Display| DocxError(format!("package: {e}"));
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        zip.start_file(name.as_str(), options)
            .map_err(|e| failed(&e))?;
        zip.write_all(bytes).map_err(|e| failed(&e))?;
    }
    Ok(zip.finish().map_err(|e| failed(&e))?.into_inner())
}
