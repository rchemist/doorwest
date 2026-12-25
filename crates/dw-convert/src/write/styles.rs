//! `styles.xml` and `numbering.xml`.

use super::props::number_format;
use super::{escape, Writer, DECLARATION, NAMESPACES};
use rhwp::model::style::NUMBERING_LEVELS;

/// Word writes at most nine list levels.
const LEVELS: usize = 9;

/// `^1.^2` of HWP as `%1.%2` of Word.
fn level_text(format: &str, level: usize) -> String {
    let mut out = String::new();
    let mut chars = format.chars();
    let path = |out: &mut String| {
        for index in 0..=level {
            if index > 0 {
                out.push('.');
            }
            out.push_str(&format!("%{}", index + 1));
        }
    };
    while let Some(c) = chars.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some(digit @ '1'..='9') => {
                out.push('%');
                out.push(digit);
            }
            Some('n') => path(&mut out),
            Some('N') => {
                path(&mut out);
                out.push('.');
            }
            Some(':') => {}
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

impl Writer<'_> {
    pub(super) fn styles(&mut self) -> String {
        let doc = self.doc;
        let mut out = format!("{DECLARATION}<w:styles {NAMESPACES}><w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val=\"en-US\" w:eastAsia=\"ko-KR\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:wordWrap w:val=\"0\"/></w:pPr></w:pPrDefault></w:docDefaults>");
        for (index, style) in doc.doc_info.styles.iter().enumerate() {
            let name = if style.local_name.is_empty() {
                &style.english_name
            } else {
                &style.local_name
            };
            let name = if name.is_empty() {
                format!("Style {index}")
            } else {
                name.clone()
            };
            let character = style.style_type == 1;
            out.push_str(&format!(
                "<w:style w:type=\"{}\" w:styleId=\"S{index}\"{}><w:name w:val=\"{}\"/><w:qFormat/>",
                if character { "character" } else { "paragraph" },
                if index == 0 { " w:default=\"1\"" } else { "" },
                escape(&name)
            ));
            if !character {
                let next = usize::from(style.next_style_id);
                if next < doc.doc_info.styles.len() {
                    out.push_str(&format!("<w:next w:val=\"S{next}\"/>"));
                }
                if let Some(shape) = doc
                    .doc_info
                    .para_shapes
                    .get(usize::from(style.para_shape_id))
                {
                    let properties = self.paragraph_properties(shape, 1000);
                    out.push_str(&properties.xml());
                }
            }
            let run = self.run_properties(u32::from(style.char_shape_id));
            out.push_str(&format!("<w:rPr>{run}</w:rPr></w:style>"));
        }
        out.push_str("</w:styles>");
        out
    }

    pub(super) fn numbering(&mut self) -> String {
        let doc = self.doc;
        let mut abstracts = String::new();
        let mut numbers = String::new();
        let mut id = 0;
        for numbering in &doc.doc_info.numberings {
            id += 1;
            abstracts.push_str(&format!("<w:abstractNum w:abstractNumId=\"{id}\">"));
            for level in 0..LEVELS.min(NUMBERING_LEVELS) {
                let head = &numbering.heads[level];
                let (format, exact) = number_format(head.number_format);
                let text = level_text(&numbering.level_formats[level], level);
                if !exact && !text.is_empty() {
                    self.report.add(
                        "numbering.format",
                        "list number style Word lacks, approximated",
                    );
                }
                let start = numbering.level_start_numbers[level].max(1);
                let run = if head.char_shape_id != u32::MAX {
                    self.run_properties(head.char_shape_id)
                } else {
                    String::new()
                };
                abstracts.push_str(&format!(
                    "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{format}\"/><w:suff w:val=\"space\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:rPr>{run}</w:rPr></w:lvl>",
                    escape(&text)
                ));
            }
            abstracts.push_str("</w:abstractNum>");
        }
        for bullet in &doc.doc_info.bullets {
            id += 1;
            let mut mark = bullet.bullet_char;
            if ('\u{E000}'..='\u{F8FF}').contains(&mark) || mark < ' ' || mark == '\u{FFFF}' {
                mark = '•';
                self.report
                    .add("numbering.bullet", "symbol-font bullet shown as a dot");
            }
            if bullet.image_bullet != 0 {
                self.report.add(
                    "numbering.imageBullet",
                    "picture bullet shown as a character",
                );
            }
            let run = if bullet.char_shape_id != u32::MAX {
                self.run_properties(bullet.char_shape_id)
            } else {
                String::new()
            };
            abstracts.push_str(&format!("<w:abstractNum w:abstractNumId=\"{id}\">"));
            for level in 0..LEVELS {
                abstracts.push_str(&format!(
                    "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:suff w:val=\"space\"/><w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:rPr>{run}</w:rPr></w:lvl>",
                    escape(&mark.to_string())
                ));
            }
            abstracts.push_str("</w:abstractNum>");
        }
        for index in 1..=id {
            numbers.push_str(&format!(
                "<w:num w:numId=\"{index}\"><w:abstractNumId w:val=\"{index}\"/></w:num>"
            ));
        }
        format!("{DECLARATION}<w:numbering {NAMESPACES}>{abstracts}{numbers}</w:numbering>")
    }
}
