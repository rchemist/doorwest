//! Paragraphs, runs, fields, drawings, equations and tables.

use std::collections::HashMap;

use super::styles::{
    border_line, color, hu, number, val, Level, ParaProps, RunProps, StyleSheet, Tables, Theme,
    NO_LINE,
};
use super::xml::Element;
use super::{Package, Relations};
use crate::compat;
use crate::report::LossReport;
use crate::write::image_type;
use rhwp::model::control::{
    AutoNumber, AutoNumberType, Bookmark, Control, Equation, Field, FieldType,
};
use rhwp::model::document::{DocInfo, Document};
use rhwp::model::footnote::{Endnote, Footnote};
use rhwp::model::paragraph::{CharShapeRef, ColumnBreakType, FieldRange, Paragraph};
use rhwp::model::shape::{
    CommonObjAttr, DrawingObjAttr, HorzAlign, HorzRelTo, ObjectNumberingType, RectangleShape,
    ShapeObject, TextBox, TextWrap, VertAlign, VertRelTo,
};
use rhwp::model::style::{Alignment, BorderLine, FillType, SolidFill, Style};
use rhwp::model::table::{Cell, Table, TablePageBreak, VerticalAlign};
use rhwp::model::Padding;

const PAGE_BREAKS_TO: usize = 10_000;
const MAX_STORY_DEPTH: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Story {
    Body,
    Part,
    Cell,
    TextBox,
    Note,
}

/// A paragraph being filled.
struct Builder {
    paragraph: Paragraph,
    stream: u32,
    characters: usize,
}

impl Builder {
    fn new(para_shape: u16, style: u8) -> Self {
        let mut paragraph = Paragraph::new_empty();
        paragraph.para_shape_id = para_shape;
        paragraph.style_id = style;
        paragraph.text.clear();
        paragraph.char_offsets.clear();
        paragraph.char_shapes.clear();
        paragraph.line_segs.clear();
        paragraph.controls.clear();
        paragraph.ctrl_data_records.clear();
        Self {
            paragraph,
            stream: 0,
            characters: 0,
        }
    }

    fn shape(&mut self, id: u32) {
        let stream = self.stream;
        match self.paragraph.char_shapes.last_mut() {
            Some(last) if last.char_shape_id == id => {}
            Some(last) if last.start_pos == stream => last.char_shape_id = id,
            _ => self.paragraph.char_shapes.push(CharShapeRef {
                start_pos: stream,
                char_shape_id: id,
            }),
        }
    }

    fn text(&mut self, c: char) {
        self.paragraph.char_offsets.push(self.stream);
        self.paragraph.text.push(c);
        self.characters += 1;
        self.stream += match c {
            '\t' => {
                self.paragraph.control_mask |= 1 << 9;
                8
            }
            '\n' => {
                self.paragraph.control_mask |= 1 << 10;
                1
            }
            other => other.len_utf16() as u32,
        };
    }

    fn control(&mut self, control: Control) -> usize {
        self.paragraph.control_mask |= control_bit(&control);
        self.paragraph.controls.push(control);
        self.paragraph.ctrl_data_records.push(None);
        self.stream += 8;
        self.paragraph.controls.len() - 1
    }

    /// A number owns a blank in the text.
    fn auto_number(&mut self, number: AutoNumber) {
        self.paragraph.char_offsets.push(self.stream);
        self.paragraph.text.push(' ');
        self.characters += 1;
        self.control(Control::AutoNumber(number));
    }

    fn end_field(&mut self, control: usize, start: usize) {
        self.paragraph.field_ranges.push(FieldRange {
            start_char_idx: start,
            end_char_idx: self.characters,
            control_idx: control,
            end_field_id: 0,
            inner_slot_count: 0,
        });
        self.paragraph.control_mask |= 1 << 4;
        self.stream += 8;
    }

    fn finish(mut self, shape: u32) -> Paragraph {
        if self.paragraph.char_shapes.is_empty() {
            self.paragraph.char_shapes.push(CharShapeRef {
                start_pos: 0,
                char_shape_id: shape,
            });
        }
        self.paragraph.char_count = self.stream + 1;
        self.paragraph.has_para_text = self.stream > 0;
        self.paragraph
    }
}

fn control_bit(control: &Control) -> u32 {
    1 << match control {
        Control::SectionDef(_) | Control::ColumnDef(_) => 2,
        Control::Field(_) => 3,
        Control::Header(_) | Control::Footer(_) => 16,
        Control::Footnote(_) | Control::Endnote(_) => 17,
        Control::AutoNumber(_) => 18,
        Control::Bookmark(_) => 22,
        _ => 11,
    }
}

/// Puts controls in front of everything a paragraph already holds.
pub(super) fn prepend(paragraph: &mut Paragraph, controls: Vec<Control>) {
    let count = controls.len();
    let shift = 8 * count as u32;
    for offset in &mut paragraph.char_offsets {
        *offset += shift;
    }
    for shape in paragraph.char_shapes.iter_mut().skip(1) {
        shape.start_pos += shift;
    }
    for range in &mut paragraph.field_ranges {
        range.control_idx += count;
    }
    for (index, control) in controls.into_iter().enumerate() {
        paragraph.control_mask |= control_bit(&control);
        paragraph.controls.insert(index, control);
        paragraph.ctrl_data_records.insert(index, None);
    }
    paragraph.char_count += shift;
    paragraph.has_para_text = true;
}

/// A field written with `w:fldChar`.
struct Complex {
    instruction: String,
    in_result: bool,
    /// Its displayed text is produced by a control instead.
    replaced: bool,
    link: Option<(usize, usize)>,
}

/// The paragraphs one `w:p` turns into.
struct State {
    done: Vec<Paragraph>,
    current: Builder,
    base: RunProps,
    para_shape: u16,
    style: u8,
    base_shape: u32,
}

impl State {
    fn split(&mut self, kind: ColumnBreakType) {
        if self.current.stream == 0 {
            self.current.paragraph.column_type = kind;
            return;
        }
        let mut next = Builder::new(self.para_shape, self.style);
        next.paragraph.column_type = kind;
        let finished = std::mem::replace(&mut self.current, next);
        self.done.push(finished.finish(self.base_shape));
    }
}

/// Size and placement of a drawing.
struct Placement {
    common: CommonObjAttr,
}

pub(super) struct Reader<'a> {
    package: &'a Package,
    sheet: StyleSheet,
    lists: HashMap<String, Vec<Level>>,
    theme: Theme,
    pub report: LossReport,
    pub relations: Relations,
    /// Width of the text area in HWPUNIT.
    pub text_width: i64,
    tables: Tables,
    bins: Document,
    pictures: HashMap<String, u16>,
    style_ids: HashMap<String, u8>,
    footnotes: (HashMap<String, Element>, Relations),
    endnotes: (HashMap<String, Element>, Relations),
    footnote_count: u16,
    endnote_count: u16,
    fields: Vec<Complex>,
    identifier: u32,
    depth: usize,
}

impl<'a> Reader<'a> {
    pub fn new(
        package: &'a Package,
        sheet: StyleSheet,
        lists: HashMap<String, Vec<Level>>,
        theme: Theme,
        report: LossReport,
    ) -> Self {
        let mut reader = Self {
            package,
            sheet,
            lists,
            theme,
            report,
            relations: Relations::new(),
            text_width: 45_000,
            tables: Tables::new(),
            bins: Document::default(),
            pictures: HashMap::new(),
            style_ids: HashMap::new(),
            footnotes: Default::default(),
            endnotes: Default::default(),
            footnote_count: 0,
            endnote_count: 0,
            fields: Vec::new(),
            identifier: 0,
            depth: 0,
        };
        reader.named_styles();
        reader
    }

    /// The style sheet as the model's styles, the default paragraph style first.
    fn named_styles(&mut self) {
        let default = self.sheet.default_paragraph.clone();
        let mut order = self.sheet.order.clone();
        order.sort_by_key(|id| Some(id) != default.as_ref());
        // Paragraphs and runs keep their formatting; only the later style names go.
        for _ in order.iter().skip(250) {
            self.report
                .add("style.limit", "style names beyond the 250th");
        }
        order.truncate(250);
        if default.is_none() || order.first() != default.as_ref() {
            order.insert(0, String::new());
        }
        for (index, id) in order.iter().enumerate() {
            self.style_ids.insert(id.clone(), index as u8);
        }
        let mut styles = Vec::new();
        for (index, id) in order.iter().enumerate() {
            let def = self.sheet.styles.get(id).cloned().unwrap_or_default();
            let mut run = self.sheet.run_default.clone();
            run.merge(&def.run);
            let mut props = self.sheet.paragraph_default.clone();
            props.merge(&def.paragraph);
            let next = def
                .next
                .as_ref()
                .and_then(|next| self.style_ids.get(next))
                .copied()
                .unwrap_or(index as u8);
            let name = if def.name.is_empty() {
                "Normal".to_string()
            } else {
                def.name.clone()
            };
            styles.push(Style {
                local_name: name.clone(),
                english_name: name,
                style_type: u8::from(def.character),
                next_style_id: next,
                lang_id: 1042,
                para_shape_id: self.tables.para_shape(&props, None),
                char_shape_id: self.tables.char_shape(&run) as u16,
                ..Default::default()
            });
        }
        self.tables.info.styles = styles;
    }

    pub fn notes(&mut self, root: Option<Element>, relations: Relations, end: bool) {
        let tag = if end { "endnote" } else { "footnote" };
        let map = root
            .iter()
            .flat_map(|r| r.children_named(tag))
            .filter(|note| note.attribute("type").is_none())
            .filter_map(|note| Some((note.attribute("id")?.to_string(), note.clone())))
            .collect();
        if end {
            self.endnotes = (map, relations);
        } else {
            self.footnotes = (map, relations);
        }
    }

    pub fn finish(mut self) -> (DocInfo, Document, LossReport) {
        if self.tables.info.char_shapes.is_empty() {
            self.tables.char_shape(&RunProps::default());
        }
        (self.tables.info, self.bins, self.report)
    }

    pub fn empty_paragraph(&mut self) -> Paragraph {
        let mut run = self.sheet.run_default.clone();
        let mut props = self.sheet.paragraph_default.clone();
        if let Some(def) = self
            .sheet
            .default_paragraph
            .as_ref()
            .and_then(|id| self.sheet.styles.get(id))
        {
            run.merge(&def.run);
            props.merge(&def.paragraph);
        }
        let shape = self.tables.char_shape(&run);
        Builder::new(self.tables.para_shape(&props, None), 0).finish(shape)
    }

    /// The paragraphs of a header or footer part named by a reference.
    pub fn header_footer(&mut self, reference: &Element, keep: bool) -> Option<Vec<Paragraph>> {
        let found = self.header_footer_part(reference, keep);
        if found.is_none() {
            self.report.add(
                "headerFooter.missing",
                "header or footer part that cannot be read",
            );
        }
        found
    }

    fn header_footer_part(&mut self, reference: &Element, keep: bool) -> Option<Vec<Paragraph>> {
        let target = self.relations.get(reference.attribute("id")?)?.1.clone();
        let root = self.package.part(&target).ok().flatten()?;
        let relations = self.package.relations(&target).ok()?;
        let saved = std::mem::replace(&mut self.relations, relations);
        let mut paragraphs: Vec<Paragraph> = self
            .blocks(&root, Story::Part)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        self.relations = saved;
        let empty = paragraphs
            .iter()
            .all(|p| p.text.trim().is_empty() && p.controls.is_empty());
        if paragraphs.is_empty() || (keep && empty) {
            paragraphs = vec![self.empty_paragraph()];
        }
        Some(paragraphs)
    }

    /// Paragraphs of a container, each with the section properties that end at it.
    pub fn blocks(
        &mut self,
        container: &Element,
        story: Story,
    ) -> Vec<(Paragraph, Option<Element>)> {
        let mut out = Vec::new();
        self.block_children(container, story, None, &mut out);
        out
    }

    fn block_children(
        &mut self,
        container: &Element,
        story: Story,
        table_style: Option<&str>,
        out: &mut Vec<(Paragraph, Option<Element>)>,
    ) {
        for child in container.elements() {
            match child.name.as_str() {
                "p" => self.paragraph(child, story, table_style, out),
                "tbl" => {
                    if self.depth >= MAX_STORY_DEPTH {
                        self.report.add("table.depth", "tables nested too deeply");
                        continue;
                    }
                    self.depth += 1;
                    let table = self.table(child);
                    self.depth -= 1;
                    if let Some((table, align)) = table {
                        let props = ParaProps {
                            align: Some(align),
                            ..Default::default()
                        };
                        let para_shape = self.tables.para_shape(&props, None);
                        let shape = self.tables.char_shape(&self.sheet.run_default);
                        let mut builder = Builder::new(para_shape, 0);
                        builder.shape(shape);
                        builder.control(Control::Table(Box::new(table)));
                        out.push((builder.finish(shape), None));
                    }
                }
                "sdt" => {
                    if let Some(content) = child.child("sdtContent") {
                        self.block_children(content, story, table_style, out);
                    }
                }
                "customXml" | "smartTag" | "ins" | "moveTo" => {
                    self.block_children(child, story, table_style, out)
                }
                "AlternateContent" => {
                    if let Some(chosen) = child.child("Fallback").or_else(|| child.child("Choice"))
                    {
                        self.block_children(chosen, story, table_style, out);
                    }
                }
                "del" | "moveFrom" => self
                    .report
                    .add("revision.deleted", "deleted tracked changes"),
                "oMathPara" | "oMath" => {
                    let mut wrapper = Element::default();
                    wrapper.name = "p".into();
                    let mut builder_out = Vec::new();
                    self.paragraph(&wrapper, story, table_style, &mut builder_out);
                    if let Some((mut paragraph, _)) = builder_out.pop() {
                        let shape = paragraph.char_shapes[0].char_shape_id;
                        let mut builder = Builder::new(paragraph.para_shape_id, paragraph.style_id);
                        self.equations(child, &RunProps::default(), &mut builder);
                        paragraph = builder.finish(shape);
                        out.push((paragraph, None));
                    }
                }
                "sectPr" | "tcPr" | "bookmarkStart" | "bookmarkEnd" | "proofErr"
                | "commentRangeStart" | "commentRangeEnd" => {}
                _ => self.report.add(
                    "content.unsupported",
                    "an element this reader does not know",
                ),
            }
        }
    }

    fn paragraph(
        &mut self,
        element: &Element,
        story: Story,
        table_style: Option<&str>,
        out: &mut Vec<(Paragraph, Option<Element>)>,
    ) {
        let properties = element.child("pPr");
        let style_id = properties
            .and_then(|p| p.child("pStyle"))
            .map(|s| val(s).to_string())
            .or_else(|| self.sheet.default_paragraph.clone())
            .unwrap_or_default();
        let style = self
            .sheet
            .styles
            .get(&style_id)
            .cloned()
            .unwrap_or_default();
        let mut run = self.sheet.run_default.clone();
        let mut props = self.sheet.paragraph_default.clone();
        let table = table_style
            .map(str::to_string)
            .filter(|_| story == Story::Cell);
        if let Some(def) = table.and_then(|id| self.sheet.styles.get(&id)) {
            run.merge(&def.run);
            props.merge(&def.paragraph);
        }
        run.merge(&style.run);
        props.merge(&style.paragraph);
        let direct = ParaProps::parse(properties);
        // List indents apply under the paragraph's own.
        let numbering = direct.numbering.clone().or_else(|| props.numbering.clone());
        let mut list = None;
        if let Some((id, level)) = numbering {
            // `numId` 0 turns numbering off.
            if id != "0" && !self.lists.contains_key(&id) {
                self.report
                    .add("numbering.missing", "list definition not found");
            }
            if let Some(levels) = self.lists.get(&id).cloned() {
                if let Some(item) = levels.get(usize::from(level)) {
                    props.merge(&item.paragraph);
                }
                list = self.tables.list(&id, level, &levels, &mut self.report);
            }
        }
        props.merge(&direct);
        if let Some(level) = props.outline {
            if let Some((_, id, _)) = list {
                list = Some((rhwp::model::style::HeadType::Number, id, level));
            }
        }
        let para_shape = self.tables.para_shape(&props, list);
        let style_index = self.style_ids.get(&style_id).copied().unwrap_or(0);
        // The paragraph mark sets the height of an empty paragraph.
        let mut mark = run.clone();
        mark.merge(&RunProps::parse(
            properties.and_then(|p| p.child("rPr")),
            &self.theme,
        ));
        let base_shape = self.tables.char_shape(&mark);
        let mut state = State {
            done: Vec::new(),
            current: Builder::new(para_shape, style_index),
            base: run,
            para_shape,
            style: style_index,
            base_shape,
        };
        self.inline(element, &mut state);
        // A link field that continues past the paragraph ends here.
        for field in &mut self.fields {
            if let Some((control, start)) = field.link.take() {
                state.current.end_field(control, start);
            }
        }
        state.done.push(state.current.finish(base_shape));
        let section = properties.and_then(|p| p.child("sectPr")).cloned();
        let count = state.done.len().min(PAGE_BREAKS_TO);
        for _ in state.done.iter().skip(count) {
            self.report.add(
                "paragraph.breaks",
                "text after too many page or column breaks in one paragraph",
            );
        }
        for (index, paragraph) in state.done.into_iter().take(count).enumerate() {
            let section = if index + 1 == count {
                section.clone()
            } else {
                None
            };
            out.push((paragraph, section));
        }
    }

    fn inline(&mut self, container: &Element, state: &mut State) {
        for child in container.elements() {
            match child.name.as_str() {
                "r" => self.run(child, state),
                "hyperlink" => {
                    let url = child
                        .attribute("id")
                        .and_then(|id| self.relations.get(id))
                        .filter(|r| r.2)
                        .map(|r| r.1.clone());
                    match url {
                        Some(url) => {
                            let start = state.current.characters;
                            let control = self.link_control(&url);
                            let control = state.current.control(control);
                            let paragraphs = state.done.len();
                            self.inline(child, state);
                            if state.done.len() == paragraphs {
                                state.current.end_field(control, start);
                            } else {
                                self.report
                                    .add("link.split", "link across a page or column break");
                            }
                        }
                        None => {
                            self.report
                                .add("link.internal", "link to a place in the document");
                            self.inline(child, state);
                        }
                    }
                }
                "fldSimple" => {
                    let instruction = child.attribute("instr").unwrap_or_default();
                    let mut field = Complex {
                        instruction: instruction.to_string(),
                        in_result: false,
                        replaced: false,
                        link: None,
                    };
                    let props = child
                        .child("r")
                        .map(|r| RunProps::parse(r.child("rPr"), &self.theme));
                    let mut run = state.base.clone();
                    if let Some(props) = props {
                        run.merge(&props);
                    }
                    state.current.shape(self.tables.char_shape(&run));
                    self.start_field(&mut field, state);
                    if !field.replaced {
                        self.inline(child, state);
                    }
                    if let Some((control, start)) = field.link.take() {
                        state.current.end_field(control, start);
                    }
                }
                "ins" | "moveTo" | "smartTag" | "customXml" | "dir" | "bdo" => {
                    self.inline(child, state)
                }
                "sdt" => {
                    if let Some(content) = child.child("sdtContent") {
                        self.inline(content, state);
                    }
                }
                "del" | "moveFrom" => self
                    .report
                    .add("revision.deleted", "deleted tracked changes"),
                "bookmarkStart" => {
                    let name = child.attribute("name").unwrap_or_default();
                    if !name.is_empty() && !name.starts_with('_') {
                        state.current.control(Control::Bookmark(Bookmark {
                            name: name.to_string(),
                        }));
                    }
                }
                "oMath" | "oMathPara" => {
                    let run = state.base.clone();
                    self.equations(child, &run, &mut state.current);
                }
                "AlternateContent" => {
                    if let Some(chosen) = child.child("Choice").or_else(|| child.child("Fallback"))
                    {
                        self.inline(chosen, state);
                    }
                }
                "pPr" | "bookmarkEnd" | "proofErr" | "commentRangeStart" | "commentRangeEnd"
                | "permStart" | "permEnd" | "moveFromRangeStart" | "moveFromRangeEnd"
                | "moveToRangeStart" | "moveToRangeEnd" => {}
                _ => self.report.add(
                    "content.unsupported",
                    "an element this reader does not know",
                ),
            }
        }
    }

    fn link_control(&mut self, url: &str) -> Control {
        self.identifier += 1;
        let escaped = url
            .replace('\\', "\\\\")
            .replace(':', "\\:")
            .replace(';', "\\;");
        Control::Field(Field {
            field_type: FieldType::Hyperlink,
            command: format!("{escaped};1;0;0;"),
            field_id: self.identifier,
            ctrl_id: u32::from_be_bytes(*b"%hlk"),
            ..Default::default()
        })
    }

    fn start_field(&mut self, field: &mut Complex, state: &mut State) {
        field.in_result = true;
        let instruction = field.instruction.trim();
        let keyword = instruction
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        match keyword.as_str() {
            "PAGE" | "NUMPAGES" => {
                state.current.auto_number(AutoNumber {
                    number_type: if keyword == "PAGE" {
                        AutoNumberType::Page
                    } else {
                        AutoNumberType::TotalPage
                    },
                    assigned_number: 1,
                    number: 1,
                    ..Default::default()
                });
                field.replaced = true;
            }
            "HYPERLINK" => {
                let url = instruction.split('"').nth(1).unwrap_or_default();
                if url.is_empty() || instruction.contains("\\l") {
                    self.report
                        .add("link.internal", "link to a place in the document");
                } else {
                    let start = state.current.characters;
                    let control = self.link_control(url);
                    field.link = Some((state.current.control(control), start));
                }
            }
            _ => self
                .report
                .add("field", "field behaviour lost; its text is kept"),
        }
    }

    /// Whether run content is a field code or a replaced field result.
    fn suppressed(&self) -> bool {
        self.fields.iter().any(|f| !f.in_result || f.replaced)
    }

    fn run(&mut self, element: &Element, state: &mut State) {
        let direct = element.child("rPr");
        let mut run = state.base.clone();
        if let Some(style) = direct
            .and_then(|p| p.child("rStyle"))
            .and_then(|s| self.sheet.styles.get(val(s)))
        {
            run.merge(&style.run);
        }
        run.merge(&RunProps::parse(direct, &self.theme));
        let hidden = run.hidden == Some(true);
        let shape = self.tables.char_shape(&run);
        for child in element.elements() {
            self.run_child(child, &run, shape, hidden, state);
        }
    }

    fn run_child(
        &mut self,
        child: &Element,
        run: &RunProps,
        shape: u32,
        hidden: bool,
        state: &mut State,
    ) {
        match child.name.as_str() {
            "fldChar" => match child.attribute("fldCharType") {
                Some("begin") => self.fields.push(Complex {
                    instruction: String::new(),
                    in_result: false,
                    replaced: false,
                    link: None,
                }),
                Some("separate") => {
                    if let Some(mut field) = self.fields.pop() {
                        state.current.shape(shape);
                        self.start_field(&mut field, state);
                        self.fields.push(field);
                    }
                }
                _ => {
                    if let Some(mut field) = self.fields.pop() {
                        if !field.in_result {
                            state.current.shape(shape);
                            self.start_field(&mut field, state);
                        }
                        if let Some((control, start)) = field.link.take() {
                            state.current.end_field(control, start);
                        }
                    }
                }
            },
            "instrText" => {
                if let Some(field) = self.fields.last_mut() {
                    if field.instruction.len() < 4096 {
                        field.instruction.push_str(&child.text());
                    } else {
                        self.report
                            .add("field.truncated", "very long field instruction cut");
                    }
                }
            }
            _ if self.suppressed() => {}
            "softHyphen" => self
                .report
                .add("text.softHyphen", "optional hyphenation point"),
            "rPr"
            | "lastRenderedPageBreak"
            | "annotationRef"
            | "separator"
            | "continuationSeparator" => {}
            _ if hidden => self.report.add("text.hidden", "hidden text"),
            "t" => {
                state.current.shape(shape);
                for c in child.text().chars() {
                    // XML white space outside `w:br` and `w:tab` is a plain blank.
                    let c = if matches!(c, '\n' | '\r' | '\t') {
                        ' '
                    } else {
                        c
                    };
                    if c >= ' ' {
                        state.current.text(c);
                    }
                }
            }
            "tab" | "ptab" => {
                state.current.shape(shape);
                state.current.text('\t');
            }
            "br" => match child.attribute("type") {
                Some("page") => state.split(ColumnBreakType::Page),
                Some("column") => state.split(ColumnBreakType::Column),
                _ => {
                    state.current.shape(shape);
                    state.current.text('\n');
                }
            },
            "cr" => {
                state.current.shape(shape);
                state.current.text('\n');
            }
            "noBreakHyphen" => {
                state.current.shape(shape);
                state.current.text('\u{2011}');
            }
            "sym" => {
                let code = child
                    .attribute("char")
                    .and_then(|c| u32::from_str_radix(c, 16).ok())
                    .and_then(char::from_u32);
                if let Some(c) = code.filter(|&c| c >= ' ') {
                    self.report
                        .add("text.symbol", "symbol that needs its original font");
                    state.current.shape(shape);
                    state.current.text(c);
                } else {
                    self.report.add(
                        "text.symbolInvalid",
                        "symbol without a usable character code",
                    );
                }
            }
            "footnoteReference" => {
                state.current.shape(shape);
                self.note(child, false, state);
            }
            "endnoteReference" => {
                state.current.shape(shape);
                self.note(child, true, state);
            }
            "footnoteRef" | "endnoteRef" => {
                let end = child.name == "endnoteRef";
                let number = if end {
                    self.endnote_count
                } else {
                    self.footnote_count
                };
                state.current.shape(shape);
                state.current.auto_number(AutoNumber {
                    number_type: if end {
                        AutoNumberType::Endnote
                    } else {
                        AutoNumberType::Footnote
                    },
                    assigned_number: number,
                    number,
                    suffix_char: ')',
                    ..Default::default()
                });
            }
            "drawing" => {
                state.current.shape(shape);
                self.drawing(child, &mut state.current);
            }
            "pict" | "object" => {
                state.current.shape(shape);
                self.vml(child, &mut state.current);
            }
            "AlternateContent" => {
                // Newer drawing first; the older VML fallback duplicates it.
                if let Some(chosen) = child.child("Choice").or_else(|| child.child("Fallback")) {
                    for inner in chosen.elements() {
                        self.run_child(inner, run, shape, hidden, state);
                    }
                }
            }
            "ruby" => {
                self.report.add("text.ruby", "ruby text above characters");
                if let Some(base) = child.child("rubyBase") {
                    for inner in base.children_named("r") {
                        self.run(inner, state);
                    }
                }
            }
            "commentReference" => {}
            _ => self.report.add(
                "content.unsupported",
                "an element this reader does not know",
            ),
        }
    }

    fn note(&mut self, reference: &Element, end: bool, state: &mut State) {
        let (map, relations) = if end { &self.endnotes } else { &self.footnotes };
        let Some(note) = reference
            .attribute("id")
            .and_then(|id| map.get(id))
            .cloned()
        else {
            self.report
                .add("note.missing", "footnote or endnote text not found");
            return;
        };
        if self.depth >= MAX_STORY_DEPTH {
            self.report
                .add("note.depth", "footnote or endnote nested too deeply");
            return;
        }
        let relations = relations.clone();
        let number = if end {
            self.endnote_count += 1;
            self.endnote_count
        } else {
            self.footnote_count += 1;
            self.footnote_count
        };
        let saved = std::mem::replace(&mut self.relations, relations);
        let fields = std::mem::take(&mut self.fields);
        self.depth += 1;
        let paragraphs = self
            .blocks(&note, Story::Note)
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        self.depth -= 1;
        self.fields = fields;
        self.relations = saved;
        state.current.control(if end {
            Control::Endnote(Box::new(Endnote {
                number,
                paragraphs,
                ..Default::default()
            }))
        } else {
            Control::Footnote(Box::new(Footnote {
                number,
                paragraphs,
                ..Default::default()
            }))
        });
    }

    fn equations(&mut self, element: &Element, run: &RunProps, builder: &mut Builder) {
        if element.name == "oMathPara" {
            for math in element.children_named("oMath") {
                self.equations(math, run, builder);
            }
            return;
        }
        let script = crate::omml::to_script(element);
        if script.is_empty() {
            if element.elements().next().is_some() {
                self.report
                    .add("equation.empty", "equation that could not be read");
            }
            return;
        }
        let size = run.base_size() as u32;
        // A first estimate of the box; the equation layout measures it again.
        let letters = script
            .split_whitespace()
            .filter(|w| !matches!(*w, "{" | "}" | "over" | "^" | "_"))
            .map(|w| w.trim_matches(['{', '}']).chars().count().min(3) as u32)
            .sum::<u32>()
            .max(1);
        let rows = 1 + script.matches('#').count() as u32;
        let tall = if script.contains(" over ") { 2 } else { 1 };
        let mut common = self.common(letters * size * 11 / 20, size * 5 / 4 * rows * tall);
        common.ctrl_id = u32::from_be_bytes(*b"eqed");
        common.numbering_type = ObjectNumberingType::Equation;
        common.treat_as_char = true;
        builder.control(Control::Equation(Box::new(Equation {
            common,
            script,
            font_size: size,
            baseline: 85,
            version_info: "Equation Version 60".into(),
            font_name: "HYhwpEQ".into(),
            ..Default::default()
        })));
    }

    /// Placement shared by every drawn object: inside the line, in front of the text.
    fn common(&mut self, width: u32, height: u32) -> CommonObjAttr {
        self.identifier += 1;
        CommonObjAttr {
            ctrl_id: u32::from_be_bytes(*b"gso "),
            width: width.max(1),
            height: height.max(1),
            treat_as_char: true,
            flow_with_text: true,
            vert_rel_to: VertRelTo::Para,
            horz_rel_to: HorzRelTo::Para,
            text_wrap: TextWrap::TopAndBottom,
            instance_id: self.identifier,
            z_order: self.identifier as i32,
            ..Default::default()
        }
    }

    /// `wp:inline` or `wp:anchor`.
    fn placement(&mut self, frame: &Element) -> Placement {
        let size = |name: &str| {
            frame
                .child("extent")
                .and_then(|e| number(e, name))
                .map_or(7200, |v| (v / 127).clamp(1, 1_000_000)) as u32
        };
        let mut common = self.common(size("cx"), size("cy"));
        common.description = frame
            .child("docPr")
            .and_then(|p| p.attribute("descr"))
            .unwrap_or_default()
            .to_string();
        if frame.name == "anchor" {
            common.treat_as_char = false;
            common.allow_overlap = true;
            let position = |name: &str| {
                let element = frame.child(name);
                let from = element
                    .and_then(|e| e.attribute("relativeFrom"))
                    .unwrap_or_default()
                    .to_string();
                let offset = element
                    .and_then(|e| e.child("posOffset"))
                    .and_then(|o| o.text().trim().parse::<i64>().ok())
                    .map_or(0, |v| (v / 127).clamp(-2_000_000, 2_000_000));
                let align = element
                    .and_then(|e| e.child("align"))
                    .map(|a| a.text())
                    .unwrap_or_default();
                (from, offset as i32 as u32, align)
            };
            let (from, offset, align) = position("positionH");
            common.horz_rel_to = match from.as_str() {
                "page" => HorzRelTo::Paper,
                "margin" => HorzRelTo::Page,
                _ => HorzRelTo::Column,
            };
            common.horizontal_offset = offset;
            common.horz_align = match align.as_str() {
                "center" => HorzAlign::Center,
                "right" => HorzAlign::Right,
                "inside" => HorzAlign::Inside,
                "outside" => HorzAlign::Outside,
                _ => HorzAlign::Left,
            };
            let (from, offset, align) = position("positionV");
            common.vert_rel_to = match from.as_str() {
                "page" => VertRelTo::Paper,
                "margin" => VertRelTo::Page,
                _ => VertRelTo::Para,
            };
            common.vertical_offset = offset;
            common.vert_align = match align.as_str() {
                "center" => VertAlign::Center,
                "bottom" => VertAlign::Bottom,
                _ => VertAlign::Top,
            };
            let behind = matches!(frame.attribute("behindDoc"), Some("1" | "true"));
            common.text_wrap = if frame.child("wrapTopAndBottom").is_some() {
                TextWrap::TopAndBottom
            } else if frame.child("wrapNone").is_some() {
                if behind {
                    TextWrap::BehindText
                } else {
                    TextWrap::InFrontOfText
                }
            } else {
                TextWrap::Square
            };
        }
        Placement { common }
    }

    fn drawing(&mut self, drawing: &Element, builder: &mut Builder) {
        for frame in drawing.elements() {
            let placement = self.placement(frame);
            if frame.find("graphicData").is_none() {
                self.report
                    .add("drawing.unknown", "drawn object of an unknown kind");
            }
            if let Some(data) = frame.find("graphicData") {
                let kind = data.attribute("uri").unwrap_or_default().to_string();
                if kind.ends_with("/chart") {
                    self.report.add("drawing.chart", "chart");
                    continue;
                }
                if kind.ends_with("/diagram") {
                    self.report.add("drawing.diagram", "diagram (SmartArt)");
                    continue;
                }
                let mut items = Vec::new();
                collect(data, &mut items);
                if items.is_empty() {
                    self.report
                        .add("drawing.unknown", "drawn object of an unknown kind");
                }
                let grouped = items.len() > 1;
                if grouped {
                    self.report
                        .add("drawing.group", "grouped objects placed one by one");
                }
                for item in items {
                    let mut common = placement.common.clone();
                    if grouped {
                        if let Some(extent) = item.find("xfrm").and_then(|x| x.child("ext")) {
                            let size = |name: &str| {
                                number(extent, name).map_or(7200, |v| (v / 127).max(1)) as u32
                            };
                            common.width = size("cx");
                            common.height = size("cy");
                        }
                    }
                    if item.name == "pic" {
                        let target = item
                            .find("blip")
                            .and_then(|b| b.attribute("embed"))
                            .and_then(|id| self.relations.get(id))
                            .map(|r| r.1.clone());
                        self.picture(target, common, builder);
                    } else {
                        self.shape(item, common, builder);
                    }
                }
            }
        }
    }

    fn picture(
        &mut self,
        target: Option<String>,
        mut common: CommonObjAttr,
        builder: &mut Builder,
    ) {
        let Some(target) = target else {
            self.report.add("image.external", "linked picture file");
            return;
        };
        let Some(bytes) = self.package.bytes(&target) else {
            self.report.add("image.missing", "picture data not found");
            return;
        };
        let Some((extension, _)) = image_type(bytes) else {
            self.report
                .add("image.format", "picture format that cannot be shown");
            return;
        };
        let pixels = compat::image_dimensions(bytes)
            .unwrap_or_else(|| ((common.width / 75).max(1), (common.height / 75).max(1)));
        let id = match self.pictures.get(&target) {
            Some(&id) => id,
            None => {
                if self.pictures.len() >= 30_000 {
                    self.report
                        .add("image.limit", "pictures beyond the 30000th");
                    return;
                }
                let extension = if extension == "jpeg" {
                    "jpg"
                } else {
                    extension
                };
                let id = compat::add_picture_data(&mut self.bins, bytes.to_vec(), extension);
                self.pictures.insert(target, id);
                id
            }
        };
        common.numbering_type = ObjectNumberingType::Picture;
        let instance = common.instance_id;
        let mut picture = compat::picture(common, id, pixels);
        picture.instance_id = instance;
        builder.control(Control::Picture(Box::new(picture)));
    }

    /// A text box or rectangle of `wps:wsp`.
    fn shape(&mut self, shape: &Element, common: CommonObjAttr, builder: &mut Builder) {
        let content = shape.find("txbxContent");
        let properties = shape.child("spPr");
        let geometry = properties
            .and_then(|p| p.child("prstGeom"))
            .and_then(|g| g.attribute("prst"))
            .unwrap_or("rect");
        if content.is_none() && geometry != "rect" {
            self.report.add("drawing.shape", "drawn shape without text");
            return;
        }
        if geometry != "rect" {
            self.report
                .add("drawing.shape", "text box outline drawn as a rectangle");
        }
        let srgb = |element: Option<&Element>| {
            element
                .and_then(|e| e.child("solidFill"))
                .and_then(|f| f.child("srgbClr"))
                .and_then(|c| color(val(c)))
        };
        let fill = srgb(properties);
        let line = properties.and_then(|p| p.child("ln"));
        let (width, height) = (common.width, common.height);
        let mut drawing = DrawingObjAttr {
            shape_attr: compat::component(width, height),
            ..Default::default()
        };
        drawing.shape_attr.ctrl_id = u32::from_be_bytes(*b"$rec");
        drawing.shape_attr.is_two_ctrl_id = true;
        if let Some(value) = fill {
            drawing.fill.fill_type = FillType::Solid;
            drawing.fill.solid = Some(SolidFill {
                background_color: value,
                ..Default::default()
            });
        }
        if let Some(value) = srgb(line) {
            drawing.border_line.color = value;
            drawing.border_line.width =
                line.and_then(|l| number(l, "w"))
                    .map_or(75, |v| (v / 127).clamp(1, 10_000)) as i32;
            drawing.border_line.attr = 1;
        }
        if let Some(content) = content {
            if self.depth >= MAX_STORY_DEPTH {
                self.report
                    .add("textBox.depth", "text box nested too deeply");
                return;
            }
            let body = shape.child("bodyPr");
            let inset = |name: &str, fallback: i64| {
                body.and_then(|b| number(b, name))
                    .map_or(fallback, |v| v / 127)
                    .clamp(0, 30_000) as _
            };
            self.depth += 1;
            let fields = std::mem::take(&mut self.fields);
            let paragraphs = self
                .blocks(content, Story::TextBox)
                .into_iter()
                .map(|(p, _)| p)
                .collect();
            self.fields = fields;
            self.depth -= 1;
            drawing.text_box = Some(TextBox {
                vertical_align: match body.and_then(|b| b.attribute("anchor")) {
                    Some("ctr") => VerticalAlign::Center,
                    Some("b") => VerticalAlign::Bottom,
                    _ => VerticalAlign::Top,
                },
                margin_left: inset("lIns", 720),
                margin_right: inset("rIns", 720),
                margin_top: inset("tIns", 360),
                margin_bottom: inset("bIns", 360),
                text_margin_explicit: true,
                max_width: width,
                paragraphs,
                ..Default::default()
            });
            drawing.sync_text_box_storage_bit();
        }
        let (w, h) = (width as i32, height as i32);
        builder.control(Control::Shape(Box::new(ShapeObject::Rectangle(
            RectangleShape {
                common,
                drawing,
                round_rate: 0,
                x_coords: [0, w, w, 0],
                y_coords: [0, 0, h, h],
            },
        ))));
    }

    /// The older drawing language: a picture or a text box.
    fn vml(&mut self, element: &Element, builder: &mut Builder) {
        if element.name == "object" {
            self.report
                .add("object.ole", "embedded object kept as its preview picture");
        }
        let shape = element.find("shape").or_else(|| element.find("rect"));
        let style = shape.and_then(|s| s.attribute("style")).unwrap_or_default();
        let length = |name: &str| {
            style
                .split(';')
                .filter_map(|item| item.split_once(':'))
                .find(|(key, _)| key.trim() == name)
                .and_then(|(_, value)| {
                    let value = value.trim();
                    let split = value.find(|c: char| c.is_ascii_alphabetic())?;
                    let number: f64 = value[..split].parse().ok()?;
                    let unit = match &value[split..] {
                        "pt" => 100.0,
                        "in" => 7200.0,
                        "cm" => 7200.0 / 2.54,
                        "mm" => 7200.0 / 25.4,
                        "px" => 75.0,
                        _ => return None,
                    };
                    Some((number * unit).clamp(1.0, 1_000_000.0) as u32)
                })
        };
        let (width, height) = (
            length("width").unwrap_or(14_400),
            length("height").unwrap_or(7200),
        );
        if let Some(image) = element.find("imagedata") {
            let target = image
                .attribute("id")
                .and_then(|id| self.relations.get(id))
                .map(|r| r.1.clone());
            let common = self.common(width, height);
            self.picture(target, common, builder);
        } else if element.find("txbxContent").is_some() {
            let common = self.common(width, height);
            self.shape(element, common, builder);
        } else {
            self.report
                .add("drawing.vml", "drawing in the older VML form");
        }
    }

    // -----------------------------------------------------------------------
    // Tables
    // -----------------------------------------------------------------------

    fn table(&mut self, element: &Element) -> Option<(Table, Alignment)> {
        let properties = element.child("tblPr");
        let style = properties
            .and_then(|p| p.child("tblStyle"))
            .map(|s| val(s).to_string())
            .or_else(|| self.sheet.default_table.clone());
        let style_table = style
            .as_ref()
            .and_then(|id| self.sheet.styles.get(id))
            .and_then(|s| s.table.clone());
        if properties.is_some_and(|p| p.child("tblpPr").is_some()) {
            self.report
                .add("table.floating", "floating table placed in the text flow");
        }

        // Borders: top, left, bottom, right, insideH, insideV.
        let mut borders = [NO_LINE; 6];
        let mut margins: [i64; 4] = [0, 108, 0, 108];
        for source in [style_table.as_ref(), properties].into_iter().flatten() {
            if let Some(set) = source.child("tblBorders") {
                for (index, names) in [
                    ["top", "top"],
                    ["left", "start"],
                    ["bottom", "bottom"],
                    ["right", "end"],
                    ["insideH", "insideH"],
                    ["insideV", "insideV"],
                ]
                .iter()
                .enumerate()
                {
                    if let Some(line) = set.child(names[0]).or_else(|| set.child(names[1])) {
                        borders[index] = border_line(line);
                    }
                }
            }
            read_margins(source.child("tblCellMar"), &mut margins);
        }
        let padding = padding_of(margins);

        // Rows as (cell element, column, span).
        let mut rows: Vec<(&Element, Vec<(&Element, usize, usize)>)> = Vec::new();
        let mut columns = 0;
        let mut row_elements = Vec::new();
        collect_rows(element, &mut row_elements, &mut self.report);
        for _ in row_elements.iter().skip(5000) {
            self.report
                .add("table.rows", "table rows beyond the 5000th");
        }
        for row in row_elements.into_iter().take(5000) {
            let skipped = row
                .child("trPr")
                .and_then(|p| p.child("gridBefore"))
                .and_then(|g| number(g, "val"))
                .unwrap_or(0)
                .clamp(0, 256) as usize;
            let mut column = skipped;
            let mut cells = Vec::new();
            let mut cell_elements = Vec::new();
            collect_cells(row, &mut cell_elements, &mut self.report);
            for cell in cell_elements {
                let span = cell
                    .child("tcPr")
                    .and_then(|p| p.child("gridSpan"))
                    .and_then(|g| number(g, "val"))
                    .unwrap_or(1)
                    .clamp(1, 256) as usize;
                if column + span > 256 {
                    self.report.add("table.columns", "columns beyond the 256th");
                    break;
                }
                cells.push((cell, column, span));
                column += span;
            }
            columns = columns.max(column);
            rows.push((row, cells));
        }
        if rows.is_empty() || columns == 0 {
            return None;
        }
        let mut widths: Vec<i64> = element
            .child("tblGrid")
            .into_iter()
            .flat_map(|g| g.children_named("gridCol"))
            .map(|c| hu(number(c, "w").unwrap_or(0)).clamp(0, 500_000))
            .collect();
        widths.resize(columns, 0);
        let known: i64 = widths.iter().sum();
        let unknown = widths.iter().filter(|&&w| w == 0).count() as i64;
        if unknown > 0 {
            let share = ((self.text_width - known) / unknown).max(1000);
            for width in widths.iter_mut().filter(|w| **w == 0) {
                *width = share;
            }
        }

        let row_count = rows.len();
        let mut cells: Vec<Cell> = Vec::new();
        // The cell that a vertically merged column continues.
        let mut open: HashMap<usize, usize> = HashMap::new();
        let mut row_heights = Vec::with_capacity(row_count);
        let mut exact_rows = Vec::with_capacity(row_count);
        let mut repeat_header = false;
        for (r, (row, row_cells)) in rows.into_iter().enumerate() {
            let row_properties = row.child("trPr");
            let rule = row_properties.and_then(|p| p.child("trHeight"));
            let height = rule
                .and_then(|h| number(h, "val"))
                .map_or(0, |v| hu(v).clamp(0, 500_000));
            // A row is at least one line of ten point text high, unless its height is exact
            // (a coloured bar or a rule drawn as a table).
            let exact = height > 0 && rule.and_then(|h| h.attribute("hRule")) == Some("exact");
            row_heights.push(if exact { height } else { height.max(1600) });
            exact_rows.push(exact);
            let header = row_properties.is_some_and(|p| p.child("tblHeader").is_some());
            repeat_header |= header && r == 0;
            for (element, column, span) in row_cells {
                let properties = element.child("tcPr");
                let merge = properties.and_then(|p| p.child("vMerge"));
                if let Some(merge) = merge {
                    if val(merge) != "restart" {
                        if let Some(&origin) = open.get(&column) {
                            cells[origin].row_span = r as u16 - cells[origin].row + 1;
                            let hidden_content = ["t", "drawing", "pict", "object", "oMath"]
                                .iter()
                                .any(|name| element.find(name).is_some());
                            if hidden_content {
                                self.report.add(
                                    "table.mergedContent",
                                    "content of a cell hidden by a vertical merge",
                                );
                            }
                            continue;
                        }
                    }
                }
                let last_column = column + span >= columns;
                let mut lines = [
                    if column == 0 { borders[1] } else { borders[5] },
                    if last_column { borders[3] } else { borders[5] },
                    if r == 0 { borders[0] } else { borders[4] },
                    if r + 1 == row_count {
                        borders[2]
                    } else {
                        borders[4]
                    },
                ];
                if let Some(set) = properties.and_then(|p| p.child("tcBorders")) {
                    for (index, names) in [
                        ["left", "start"],
                        ["right", "end"],
                        ["top", "top"],
                        ["bottom", "bottom"],
                    ]
                    .iter()
                    .enumerate()
                    {
                        if let Some(line) = set.child(names[0]).or_else(|| set.child(names[1])) {
                            lines[index] = border_line(line);
                        }
                    }
                }
                let shade = properties
                    .and_then(|p| p.child("shd"))
                    .and_then(|s| s.attribute("fill"))
                    .and_then(color);
                let mut cell_margins = margins;
                let own_margins = properties.and_then(|p| p.child("tcMar"));
                read_margins(own_margins, &mut cell_margins);

                let mut content = Vec::new();
                self.block_children(element, Story::Cell, style.as_deref(), &mut content);
                let mut paragraphs: Vec<Paragraph> = content.into_iter().map(|(p, _)| p).collect();
                if paragraphs.is_empty() {
                    paragraphs.push(self.empty_paragraph());
                }
                let width: i64 = widths[column..column + span].iter().sum();
                if merge.is_some() {
                    open.insert(column, cells.len());
                } else {
                    open.remove(&column);
                }
                cells.push(Cell {
                    col: column as u16,
                    row: r as u16,
                    col_span: span as u16,
                    row_span: 1,
                    width: width as u32,
                    height: 0,
                    padding: padding_of(cell_margins),
                    border_fill_id: self.tables.border_fill(lines, shade),
                    paragraphs,
                    vertical_align: match properties.and_then(|p| p.child("vAlign")).map(val) {
                        Some("center") => VerticalAlign::Center,
                        Some("bottom") => VerticalAlign::Bottom,
                        _ => VerticalAlign::Top,
                    },
                    text_direction: u8::from(
                        properties
                            .and_then(|p| p.child("textDirection"))
                            .is_some_and(|d| val(d).starts_with("tb")),
                    ),
                    apply_inner_margin: own_margins.is_some(),
                    is_header: header,
                    ..Default::default()
                });
            }
        }
        for cell in &mut cells {
            let from = usize::from(cell.row);
            let to = (from + usize::from(cell.row_span)).min(row_count);
            let height = row_heights[from..to].iter().sum::<i64>();
            cell.height = height as u32;
            // An empty paragraph still takes a line, which would push an exact row open.
            // Text is left alone: the model cannot clip it, and shrinking would change it.
            if exact_rows[from..to].iter().all(|&e| e) && cell.paragraphs.iter().all(is_blank) {
                let room = height - i64::from(cell.padding.top) - i64::from(cell.padding.bottom);
                self.tables.fit_blank(&mut cell.paragraphs, room);
            }
        }
        let row_sizes = (0..row_count)
            .map(|r| cells.iter().filter(|c| usize::from(c.row) == r).count() as _)
            .collect();

        let total_width: i64 = widths.iter().sum();
        let total_height: i64 = row_heights.iter().sum();
        let mut common = self.common(total_width as u32, total_height as u32);
        common.ctrl_id = u32::from_be_bytes(*b"tbl ");
        common.numbering_type = ObjectNumberingType::Table;
        let align = match properties.and_then(|p| p.child("jc")).map(val) {
            Some("center") => Alignment::Center,
            Some("right" | "end") => Alignment::Right,
            _ => Alignment::Left,
        };
        let outline: [BorderLine; 4] = [borders[1], borders[3], borders[0], borders[2]];
        let mut table = Table {
            row_count: row_count as u16,
            col_count: columns as u16,
            padding,
            row_sizes,
            border_fill_id: self.tables.border_fill(outline, None),
            cells,
            page_break: TablePageBreak::CellBreak,
            repeat_header,
            common,
            ..Default::default()
        };
        table.rebuild_grid();
        Some((table, align))
    }
}

/// Whether a paragraph holds neither text nor an object.
fn is_blank(paragraph: &Paragraph) -> bool {
    !paragraph.has_para_text && paragraph.controls.is_empty()
}

/// Pictures and shapes of a graphic, looking through groups.
fn collect<'e>(element: &'e Element, out: &mut Vec<&'e Element>) {
    for child in element.elements() {
        match child.name.as_str() {
            "pic" | "wsp" => out.push(child),
            _ => collect(child, out),
        }
    }
}

fn collect_rows<'e>(element: &'e Element, out: &mut Vec<&'e Element>, report: &mut LossReport) {
    collect_in_table(element, "tr", out, report);
}

fn collect_cells<'e>(element: &'e Element, out: &mut Vec<&'e Element>, report: &mut LossReport) {
    collect_in_table(element, "tc", out, report);
}

/// Rows of a table or cells of a row, looking through wrappers.
fn collect_in_table<'e>(
    element: &'e Element,
    wanted: &str,
    out: &mut Vec<&'e Element>,
    report: &mut LossReport,
) {
    for child in element.elements() {
        match child.name.as_str() {
            name if name == wanted => out.push(child),
            "sdt" | "sdtContent" | "customXml" | "smartTag" | "ins" | "moveTo" => {
                collect_in_table(child, wanted, out, report)
            }
            "del" | "moveFrom" => report.add("revision.deleted", "deleted tracked changes"),
            "tblPr" | "tblGrid" | "tblPrEx" | "trPr" | "sdtPr" | "sdtEndPr" | "customXmlPr"
            | "smartTagPr" | "bookmarkStart" | "bookmarkEnd" | "proofErr" | "commentRangeStart"
            | "commentRangeEnd" | "permStart" | "permEnd" | "moveFromRangeStart"
            | "moveFromRangeEnd" | "moveToRangeStart" | "moveToRangeEnd" => {}
            _ => report.add(
                "content.unsupported",
                "an element this reader does not know",
            ),
        }
    }
}

/// Cell margins in twips: top, left, bottom, right.
fn read_margins(element: Option<&Element>, margins: &mut [i64; 4]) {
    let Some(element) = element else {
        return;
    };
    for (index, names) in [
        ["top", "top"],
        ["left", "start"],
        ["bottom", "bottom"],
        ["right", "end"],
    ]
    .iter()
    .enumerate()
    {
        if let Some(side) = element.child(names[0]).or_else(|| element.child(names[1])) {
            if let Some(value) = number(side, "w") {
                margins[index] = value.clamp(0, 5000);
            }
        }
    }
}

fn padding_of(margins: [i64; 4]) -> Padding {
    Padding {
        top: hu(margins[0]) as _,
        left: hu(margins[1]) as _,
        bottom: hu(margins[2]) as _,
        right: hu(margins[3]) as _,
    }
}
