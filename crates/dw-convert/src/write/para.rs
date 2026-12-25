//! Paragraphs, runs and the controls placed in them.

use super::{escape, Part, Writer};
use rhwp::model::control::{AutoNumber, AutoNumberType, Control, FieldType};
use rhwp::model::paragraph::{ColumnBreakType, Paragraph};
use rhwp::model::shape::ShapeObject;
use rhwp::model::style::HeadType;

/// Where a paragraph list is being written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Story {
    Body,
    HeaderFooter,
    Footnote,
    Endnote,
    Cell,
    TextBox,
}

/// Block elements of one paragraph list, being assembled.
struct Builder {
    blocks: Vec<String>,
    runs: String,
    text: String,
    text_shape: u32,
}

impl Writer<'_> {
    /// Writes a paragraph list as block elements. `section` is the `w:sectPr` of the last one.
    pub(super) fn story(
        &mut self,
        paragraphs: &[Paragraph],
        story: Story,
        part: &mut Part,
        section: Option<String>,
    ) -> String {
        let mut blocks = Vec::new();
        for (index, paragraph) in paragraphs.iter().enumerate() {
            let last = index + 1 == paragraphs.len();
            let section = if last { section.clone() } else { None };
            self.paragraph(paragraph, story, part, section, &mut blocks);
        }
        join_blocks(blocks, story != Story::Body)
    }

    fn paragraph(
        &mut self,
        paragraph: &Paragraph,
        story: Story,
        part: &mut Part,
        section: Option<String>,
        blocks: &mut Vec<String>,
    ) {
        let shape = self
            .doc
            .doc_info
            .para_shapes
            .get(usize::from(paragraph.para_shape_id))
            .cloned()
            .unwrap_or_default();
        let first_shape = paragraph.char_shapes.first().map_or(0, |r| r.char_shape_id);
        let font_size = self
            .char_shape(first_shape)
            .map_or(1000, |s| i64::from(s.base_size));
        let mut props = self.paragraph_properties(&shape, font_size);
        if usize::from(paragraph.style_id) < self.doc.doc_info.styles.len() {
            props.style = format!("<w:pStyle w:val=\"S{}\"/>", paragraph.style_id);
        }
        let numbered = story == Story::Body || story == Story::Cell || story == Story::TextBox;
        let list = self.numbering_of(shape.head_type, shape.numbering_id, shape.para_level);
        match list {
            Some((id, level)) if numbered => {
                props.numbering = format!(
                    "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"
                );
            }
            Some(_) => self
                .report
                .add("numbering.story", "list number in a note, header or footer"),
            // An outline without a numbering shows no number.
            None if matches!(shape.head_type, HeadType::Number | HeadType::Bullet) => self
                .report
                .add("numbering.missing", "list definition not found"),
            None => {}
        }
        if shape.head_type == HeadType::Outline {
            props.outline = format!("<w:outlineLvl w:val=\"{}\"/>", shape.para_level.min(8));
        }
        if story == Story::Body && paragraph.column_type == ColumnBreakType::Page {
            props.page_break_before = true;
        }

        let chars: Vec<char> = paragraph.text.chars().collect();
        let mut builder = Builder {
            blocks: Vec::new(),
            runs: String::new(),
            text: String::new(),
            text_shape: first_shape,
        };
        if story == Story::Body && paragraph.column_type == ColumnBreakType::Column {
            builder
                .runs
                .push_str("<w:r><w:br w:type=\"column\"/></w:r>");
        }
        // The page-break flag belongs to the first block only.
        let mut first_props = true;

        let positions = paragraph.control_text_positions();
        let mut order: Vec<usize> = (0..paragraph.controls.len()).collect();
        order.sort_by_key(|&i| positions.get(i).copied().unwrap_or(chars.len()));
        let mut next_control = 0;
        let mut open_link: Option<(usize, usize, String, String)> = None;
        let mut shape_index = 0;

        for position in 0..=chars.len() {
            // Close a hyperlink that ends here.
            if open_link.as_ref().is_some_and(|link| link.1 <= position) {
                flush_text(self, &mut builder);
                let (_, _, open, saved) = open_link.take().expect("checked");
                let inner = std::mem::replace(&mut builder.runs, saved);
                if !inner.is_empty() {
                    builder.runs.push_str(&open);
                    builder.runs.push_str(&inner);
                    builder.runs.push_str("</w:hyperlink>");
                }
            }
            if open_link.is_none() {
                if let Some(range) = paragraph
                    .field_ranges
                    .iter()
                    .find(|range| range.start_char_idx == position && range.end_char_idx > position)
                {
                    if let Some(open) =
                        self.hyperlink_open(paragraph.controls.get(range.control_idx), part)
                    {
                        flush_text(self, &mut builder);
                        let saved = std::mem::take(&mut builder.runs);
                        open_link = Some((range.control_idx, range.end_char_idx, open, saved));
                    }
                }
            }

            let mut skip_char = false;
            while next_control < order.len() {
                let index = order[next_control];
                let at = positions.get(index).copied().unwrap_or(chars.len());
                if at > position && position < chars.len() {
                    break;
                }
                next_control += 1;
                let control = &paragraph.controls[index];
                // An automatic number owns the placeholder blank at its position.
                if matches!(control, Control::AutoNumber(_)) && chars.get(position) == Some(&' ') {
                    skip_char = true;
                }
                flush_text(self, &mut builder);
                let run_shape = shape_at(paragraph, position, &mut shape_index, first_shape);
                if let Some(table) =
                    self.control(control, run_shape, story, part, &mut builder.runs)
                {
                    if open_link.is_none() {
                        if !builder.runs.is_empty() {
                            let mut piece = ParaPiece::new(&props, first_props);
                            piece.runs = std::mem::take(&mut builder.runs);
                            builder.blocks.push(piece.xml());
                            first_props = false;
                        } else if first_props && props.page_break_before {
                            builder.blocks.push(
                                "<w:p><w:pPr><w:pageBreakBefore/><w:spacing w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/></w:pPr></w:p>"
                                    .into(),
                            );
                            first_props = false;
                        }
                        builder.blocks.push(table);
                    } else {
                        self.report
                            .add("table.inLink", "table inside a hyperlink dropped");
                    }
                }
            }
            if position == chars.len() {
                break;
            }
            if skip_char {
                continue;
            }
            let run_shape = shape_at(paragraph, position, &mut shape_index, first_shape);
            if run_shape != builder.text_shape {
                flush_text(self, &mut builder);
                builder.text_shape = run_shape;
            }
            builder.text.push(chars[position]);
        }
        flush_text(self, &mut builder);
        if let Some((_, _, open, saved)) = open_link.take() {
            let inner = std::mem::replace(&mut builder.runs, saved);
            if !inner.is_empty() {
                builder.runs.push_str(&open);
                builder.runs.push_str(&inner);
                builder.runs.push_str("</w:hyperlink>");
            }
        }

        let only_tables = builder.runs.is_empty() && !builder.blocks.is_empty();
        if !only_tables || section.is_some() {
            let mut piece = ParaPiece::new(&props, first_props);
            piece.runs = std::mem::take(&mut builder.runs);
            piece.section = section.unwrap_or_default();
            // An empty paragraph takes its height from the paragraph mark.
            if piece.runs.is_empty() {
                piece.mark = self.run_properties(first_shape);
            }
            builder.blocks.push(piece.xml());
        }
        blocks.append(&mut builder.blocks);
    }

    fn numbering_of(&mut self, head: HeadType, id: u16, level: u8) -> Option<(usize, u8)> {
        let numberings = self.doc.doc_info.numberings.len();
        let level = level.min(8);
        match head {
            HeadType::None => None,
            HeadType::Number => {
                let index = usize::from(id).checked_sub(1)?;
                (index < numberings).then_some((index + 1, level))
            }
            HeadType::Outline => {
                let index = usize::from(self.outline_numbering).checked_sub(1)?;
                (index < numberings).then_some((index + 1, level))
            }
            HeadType::Bullet => {
                let index = usize::from(id).checked_sub(1)?;
                (index < self.doc.doc_info.bullets.len()).then_some((numberings + index + 1, level))
            }
        }
    }

    fn hyperlink_open(&mut self, control: Option<&Control>, part: &mut Part) -> Option<String> {
        let Some(Control::Field(field)) = control else {
            return None;
        };
        if field.field_type != FieldType::Hyperlink {
            return None;
        }
        let url = rhwp::model::hyperlink::command_uri(&field.command);
        if url.is_empty() {
            return None;
        }
        if url.contains("://") || url.starts_with("mailto:") || url.starts_with("www.") {
            let target = if url.starts_with("www.") {
                format!("http://{url}")
            } else {
                url
            };
            let id = part.relate(super::REL_HYPERLINK, &target, true);
            Some(format!("<w:hyperlink r:id=\"{id}\">"))
        } else {
            Some(format!(
                "<w:hyperlink w:anchor=\"{}\">",
                escape(url.trim_start_matches('#'))
            ))
        }
    }

    /// Writes one control into `runs`, or returns a block element that must follow them.
    fn control(
        &mut self,
        control: &Control,
        shape: u32,
        story: Story,
        part: &mut Part,
        runs: &mut String,
    ) -> Option<String> {
        match control {
            Control::Table(table) => return Some(self.table(table, part)),
            Control::Picture(picture) => {
                let drawing = self.picture(picture, part);
                self.push_run(runs, shape, &drawing);
                return self.caption(picture.caption.as_ref(), part);
            }
            Control::Shape(object) => {
                let drawing = self.shape(object, part);
                if !drawing.is_empty() {
                    self.push_run(runs, shape, &drawing);
                }
                let caption = match object.as_ref() {
                    ShapeObject::Picture(picture) => picture.caption.as_ref(),
                    other => other.drawing().and_then(|d| d.caption.as_ref()),
                };
                return self.caption(caption, part);
            }
            Control::Equation(equation) => match crate::omml::from_script(&equation.script) {
                Some(math) => runs.push_str(&format!("<m:oMath>{math}</m:oMath>")),
                None => {
                    self.report
                        .add("equation.unparsed", "equation kept as its script text");
                    self.push_text(runs, shape, &equation.script);
                }
            },
            Control::Footnote(note) => {
                if matches!(story, Story::Footnote | Story::Endnote) {
                    self.report
                        .add("note.nested", "note inside a note flattened");
                } else {
                    let id = self.add_note(&note.paragraphs, false);
                    runs.push_str(&format!(
                        "<w:r><w:rPr>{}<w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{id}\"/></w:r>",
                        self.run_properties(shape)
                    ));
                }
            }
            Control::Endnote(note) => {
                if matches!(story, Story::Footnote | Story::Endnote) {
                    self.report
                        .add("note.nested", "note inside a note flattened");
                } else {
                    let id = self.add_note(&note.paragraphs, true);
                    runs.push_str(&format!(
                        "<w:r><w:rPr>{}<w:vertAlign w:val=\"superscript\"/></w:rPr><w:endnoteReference w:id=\"{id}\"/></w:r>",
                        self.run_properties(shape)
                    ));
                }
            }
            Control::AutoNumber(number) => self.auto_number(number, shape, story, runs),
            Control::Bookmark(bookmark) => {
                self.bookmarks += 1;
                runs.push_str(&format!(
                    "<w:bookmarkStart w:id=\"{0}\" w:name=\"{1}\"/><w:bookmarkEnd w:id=\"{0}\"/>",
                    self.bookmarks,
                    escape(&bookmark.name)
                ));
            }
            Control::Hyperlink(link) => {
                let target = link.url.clone();
                if target.is_empty() {
                    self.push_text(runs, shape, &link.text);
                } else {
                    let id = part.relate(super::REL_HYPERLINK, &target, true);
                    runs.push_str(&format!("<w:hyperlink r:id=\"{id}\">"));
                    let text = if link.text.is_empty() {
                        &link.url
                    } else {
                        &link.text
                    };
                    self.push_text(runs, shape, text);
                    runs.push_str("</w:hyperlink>");
                }
            }
            Control::Ruby(ruby) => {
                let properties = self.run_properties(shape);
                runs.push_str(&format!(
                    "<w:r><w:rPr>{properties}</w:rPr><w:ruby><w:rubyPr><w:rubyAlign w:val=\"center\"/><w:hps w:val=\"10\"/><w:hpsRaise w:val=\"18\"/><w:hpsBaseText w:val=\"20\"/><w:lid w:val=\"ko-KR\"/></w:rubyPr><w:rt><w:r><w:rPr><w:sz w:val=\"10\"/></w:rPr><w:t>{}</w:t></w:r></w:rt><w:rubyBase><w:r><w:rPr>{properties}</w:rPr><w:t>{}</w:t></w:r></w:rubyBase></w:ruby></w:r>",
                    escape(&ruby.ruby_text),
                    escape(&ruby.main_text)
                ));
            }
            Control::CharOverlap(overlap) => {
                self.report
                    .add("text.overlap", "overlapped characters written side by side");
                let text: String = overlap.chars.iter().collect();
                self.push_text(runs, shape, &text);
            }
            Control::Form(form) => {
                self.report
                    .add("form.control", "form control kept as its text");
                let text = if form.text.is_empty() {
                    &form.caption
                } else {
                    &form.text
                };
                self.push_text(runs, shape, text);
            }
            Control::Field(field) => match field.field_type {
                FieldType::Hyperlink => {}
                FieldType::Memo => self.report.add("memo", "memo comment not carried over"),
                _ => self
                    .report
                    .add("field", "field behaviour lost; its text is kept"),
            },
            Control::HiddenComment(_) => self
                .report
                .add("comment.hidden", "hidden comment not carried over"),
            Control::IndexMark(_) => self.report.add("indexMark", "index mark not carried over"),
            Control::Unknown(_) => self
                .report
                .add("control.unknown", "unrecognised object not carried over"),
            Control::Header(_) | Control::Footer(_) if story != Story::Body => self.report.add(
                "headerFooter.nested",
                "header or footer defined outside the body text",
            ),
            Control::NewNumber(number) if number.number_type != AutoNumberType::Page => self
                .report
                .add("number.restart", "restart of a note or object number"),
            Control::PageNumCtrl(_) => self
                .report
                .add("pageNumber.control", "odd or even page start setting"),
            // Handled by the section writer.
            Control::SectionDef(_)
            | Control::ColumnDef(_)
            | Control::Header(_)
            | Control::Footer(_)
            | Control::PageNumberPos(_)
            | Control::PageHide(_)
            | Control::NewNumber(_) => {}
        }
        None
    }

    fn auto_number(&mut self, number: &AutoNumber, shape: u32, story: Story, runs: &mut String) {
        let properties = self.run_properties(shape);
        match (number.number_type, story) {
            (AutoNumberType::Footnote, Story::Footnote) => runs.push_str(&format!(
                "<w:r><w:rPr>{properties}<w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r>"
            )),
            (AutoNumberType::Endnote, Story::Endnote) => runs.push_str(&format!(
                "<w:r><w:rPr>{properties}<w:vertAlign w:val=\"superscript\"/></w:rPr><w:endnoteRef/></w:r>"
            )),
            (AutoNumberType::Page, _) => runs.push_str(&field_run("PAGE", &properties)),
            (AutoNumberType::TotalPage, _) => runs.push_str(&field_run("NUMPAGES", &properties)),
            _ => {
                let value = if number.assigned_number != 0 {
                    number.assigned_number
                } else {
                    number.number
                };
                let mut text = String::new();
                if number.prefix_char != '\0' {
                    text.push(number.prefix_char);
                }
                text.push_str(&rhwp::renderer::format_number(
                    value,
                    rhwp::renderer::NumberFormat::from_hwp_format(number.format),
                ));
                if number.suffix_char != '\0' {
                    text.push(number.suffix_char);
                }
                self.push_text(runs, shape, &text);
            }
        }
    }

    pub(super) fn push_run(&mut self, runs: &mut String, shape: u32, content: &str) {
        let properties = self.run_properties(shape);
        runs.push_str(&format!("<w:r><w:rPr>{properties}</w:rPr>{content}</w:r>"));
    }

    pub(super) fn push_text(&mut self, runs: &mut String, shape: u32, text: &str) {
        if text.is_empty() {
            return;
        }
        let content = self.text_content(text);
        self.push_run(runs, shape, &content);
    }

    fn text_content(&mut self, text: &str) -> String {
        let mut out = String::new();
        let mut piece = String::new();
        let flush = |piece: &mut String, out: &mut String| {
            if !piece.is_empty() {
                out.push_str("<w:t xml:space=\"preserve\">");
                out.push_str(&escape(piece));
                out.push_str("</w:t>");
                piece.clear();
            }
        };
        for c in text.chars() {
            match c {
                '\t' => {
                    flush(&mut piece, &mut out);
                    out.push_str("<w:tab/>");
                }
                '\n' => {
                    flush(&mut piece, &mut out);
                    out.push_str("<w:br/>");
                }
                // Object placeholders and characters XML 1.0 forbids.
                '\u{FFFC}' | '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => {}
                '\u{E000}'..='\u{F8FF}' => {
                    self.report.add(
                        "text.privateUse",
                        "private-use character needs its original font",
                    );
                    piece.push(c);
                }
                other => piece.push(other),
            }
        }
        flush(&mut piece, &mut out);
        out
    }
}

fn field_run(instruction: &str, properties: &str) -> String {
    format!(
        "<w:fldSimple w:instr=\" {instruction} \"><w:r><w:rPr>{properties}</w:rPr><w:t>1</w:t></w:r></w:fldSimple>"
    )
}

fn flush_text(writer: &mut Writer<'_>, builder: &mut Builder) {
    if builder.text.is_empty() {
        return;
    }
    let text = std::mem::take(&mut builder.text);
    writer.push_text(&mut builder.runs, builder.text_shape, &text);
}

/// Character shape of the character at `position`; `cursor` only moves forward.
fn shape_at(paragraph: &Paragraph, position: usize, cursor: &mut usize, first: u32) -> u32 {
    let offset = paragraph
        .char_offsets
        .get(position)
        .or_else(|| paragraph.char_offsets.last())
        .copied()
        .unwrap_or(position as u32);
    while paragraph
        .char_shapes
        .get(*cursor + 1)
        .is_some_and(|next| next.start_pos <= offset)
    {
        *cursor += 1;
    }
    paragraph
        .char_shapes
        .get(*cursor)
        .map_or(first, |r| r.char_shape_id)
}

struct ParaPiece<'a> {
    props: &'a super::props::ParaProps,
    first: bool,
    runs: String,
    section: String,
    mark: String,
}

impl<'a> ParaPiece<'a> {
    fn new(props: &'a super::props::ParaProps, first: bool) -> Self {
        Self {
            props,
            first,
            runs: String::new(),
            section: String::new(),
            mark: String::new(),
        }
    }

    fn xml(&self) -> String {
        let mut inner = String::new();
        inner.push_str(&self.props.style);
        inner.push_str(&self.props.keep);
        if self.first && self.props.page_break_before {
            inner.push_str("<w:pageBreakBefore/>");
        }
        if self.first {
            inner.push_str(&self.props.numbering);
        }
        inner.push_str(&self.props.borders);
        inner.push_str(&self.props.tabs);
        inner.push_str(&self.props.spacing);
        inner.push_str(&self.props.indent);
        inner.push_str(&self.props.align);
        inner.push_str(&self.props.outline);
        if !self.mark.is_empty() {
            inner.push_str(&format!("<w:rPr>{}</w:rPr>", self.mark));
        }
        inner.push_str(&self.section);
        format!("<w:p><w:pPr>{inner}</w:pPr>{}</w:p>", self.runs)
    }
}

/// Joins blocks, separating tables that Word would otherwise merge. A story that is a
/// container (cell, note, header) must end with a paragraph.
pub(super) fn join_blocks(blocks: Vec<String>, container: bool) -> String {
    const SPACER: &str =
        "<w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/></w:pPr></w:p>";
    let mut out = String::new();
    let mut after_table = false;
    for block in &blocks {
        let table = block.starts_with("<w:tbl>");
        if table && after_table {
            out.push_str(SPACER);
        }
        out.push_str(block);
        after_table = table;
    }
    if container && (after_table || blocks.is_empty()) {
        out.push_str(SPACER);
    }
    out
}
