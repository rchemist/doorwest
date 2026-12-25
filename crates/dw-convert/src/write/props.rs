//! Character, paragraph, border and number format properties.

use super::Writer;
use crate::compat::paragraph_margin_hwpunit;
use rhwp::model::style::{
    Alignment, BorderFill, BorderLine, BorderLineType, CharShape, FillType, LineSpacingType,
    ParaShape, UnderlineType,
};

/// HWPUNIT (1/7200 inch) to twips (1/1440 inch).
pub(super) fn twips(hwpunit: i64) -> i64 {
    (hwpunit + hwpunit.signum() * 2) / 5
}

/// HWPUNIT to EMU.
pub(super) fn emu(hwpunit: i64) -> i64 {
    hwpunit * 127
}

/// `RRGGBB` of a `0x00BBGGRR` color; `None` for "no color".
pub(super) fn color(value: u32) -> Option<String> {
    if value >> 24 != 0 {
        return None;
    }
    Some(format!(
        "{:02X}{:02X}{:02X}",
        value & 0xFF,
        (value >> 8) & 0xFF,
        (value >> 16) & 0xFF
    ))
}

/// Word number format of an HWP number format code; the flag is false when approximated.
pub(super) fn number_format(code: u8) -> (&'static str, bool) {
    match code {
        0 => ("decimal", true),
        1 => ("decimalEnclosedCircle", true),
        2 => ("upperRoman", true),
        3 => ("lowerRoman", true),
        4 => ("upperLetter", true),
        5 => ("lowerLetter", true),
        6 => ("upperLetter", false),
        7 => ("lowerLetter", false),
        8 => ("ganada", true),
        9 => ("ganada", false),
        10 => ("chosung", true),
        11 => ("chosung", false),
        12 => ("koreanDigital", true),
        13 => ("chineseCounting", true),
        14 => ("chineseCounting", false),
        15 => ("ganada", false),
        16 => ("ideographTraditional", true),
        0x80 => ("chicago", true),
        _ => ("decimal", false),
    }
}

fn border_style(line: BorderLineType) -> &'static str {
    match line {
        BorderLineType::None => "nil",
        BorderLineType::Solid => "single",
        BorderLineType::Dash => "dashed",
        BorderLineType::Dot => "dotted",
        BorderLineType::DashDot => "dotDash",
        BorderLineType::DashDotDot => "dotDotDash",
        BorderLineType::LongDash => "dashed",
        BorderLineType::Circle => "dotted",
        BorderLineType::Double => "double",
        BorderLineType::ThinThickDouble => "thinThickSmallGap",
        BorderLineType::ThickThinDouble => "thickThinSmallGap",
        BorderLineType::ThinThickThinTriple => "thinThickThinSmallGap",
        BorderLineType::Wave => "wave",
        BorderLineType::DoubleWave => "doubleWave",
        BorderLineType::Thick3D => "threeDEngrave",
        BorderLineType::Thick3DReverse => "threeDEmboss",
        BorderLineType::Thin3D => "inset",
        BorderLineType::Thin3DReverse => "outset",
    }
}

/// `<w:{side} .../>` for one border line.
pub(super) fn border(side: &str, line: &BorderLine, space: i64) -> String {
    let style = border_style(line.line_type);
    if style == "nil" {
        return format!("<w:{side} w:val=\"nil\"/>");
    }
    let millimetres: f64 = rhwp::model::style::border_width_mm_str(line.width)
        .parse()
        .unwrap_or(0.12);
    // Word counts border width in eighths of a point.
    let size = ((millimetres * 72.0 / 25.4 * 8.0).round() as i64).clamp(2, 96);
    format!(
        "<w:{side} w:val=\"{style}\" w:sz=\"{size}\" w:space=\"{space}\" w:color=\"{}\"/>",
        color(line.color).unwrap_or_else(|| "auto".into())
    )
}

pub(super) fn shading(fill: &str) -> String {
    format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{fill}\"/>")
}

impl Writer<'_> {
    pub(super) fn border_fill(&self, id: u16) -> Option<&BorderFill> {
        self.doc
            .doc_info
            .border_fills
            .get(usize::from(id).checked_sub(1)?)
    }

    /// Background color of a border fill, recording what cannot be expressed.
    pub(super) fn fill_color(&mut self, id: u16) -> Option<String> {
        let fill = self.border_fill(id)?.fill.clone();
        match fill.fill_type {
            FillType::None => None,
            FillType::Solid => {
                let solid = fill.solid.as_ref()?;
                if solid.hatch().is_some() {
                    self.report
                        .add("fill.pattern", "hatch pattern kept as plain background");
                }
                color(solid.background_color)
            }
            FillType::Gradient => {
                let first = fill.gradient.as_ref()?.colors.first().copied()?;
                self.report
                    .add("fill.gradient", "gradient kept as its first color");
                color(first)
            }
            FillType::Image => {
                self.report
                    .add("fill.image", "background image of a box not carried over");
                None
            }
        }
    }

    fn font_name(&self, shape: &CharShape, language: usize) -> Option<String> {
        let font = self
            .doc
            .doc_info
            .font_faces
            .get(language)?
            .get(usize::from(shape.font_ids[language]))?;
        (!font.name.is_empty()).then(|| super::escape(&font.name))
    }

    pub(super) fn char_shape(&self, id: u32) -> Option<&CharShape> {
        self.doc.doc_info.char_shapes.get(id as usize)
    }

    /// Content of `w:rPr` for a character shape.
    pub(super) fn run_properties(&mut self, id: u32) -> String {
        if let Some(cached) = self.run_cache.get(&id) {
            return cached.clone();
        }
        let Some(shape) = self.char_shape(id).cloned() else {
            return String::new();
        };
        let mut out = String::new();
        let east = self.font_name(&shape, 0);
        let latin = self.font_name(&shape, 1).or_else(|| east.clone());
        if let (Some(east), Some(latin)) = (&east, &latin) {
            out.push_str(&format!(
                "<w:rFonts w:ascii=\"{latin}\" w:hAnsi=\"{latin}\" w:eastAsia=\"{east}\" w:cs=\"{latin}\"/>"
            ));
        }
        if shape.bold {
            out.push_str("<w:b/><w:bCs/>");
        }
        if shape.italic {
            out.push_str("<w:i/><w:iCs/>");
        }
        if shape.strikethrough {
            out.push_str("<w:strike/>");
        }
        if shape.outline_type != 0 {
            out.push_str("<w:outline/>");
        }
        if shape.shadow_type != 0 {
            out.push_str("<w:shadow/>");
        }
        if shape.emboss {
            out.push_str("<w:emboss/>");
        }
        if shape.engrave {
            out.push_str("<w:imprint/>");
        }
        if let Some(value) = color(shape.text_color) {
            out.push_str(&format!("<w:color w:val=\"{value}\"/>"));
        }
        let base = i64::from(shape.base_size.max(100));
        let size = base * i64::from(shape.relative_sizes[0].max(1)) / 100;
        let spacing = base * i64::from(shape.spacings[0]) / 500;
        if spacing != 0 {
            out.push_str(&format!("<w:spacing w:val=\"{spacing}\"/>"));
        }
        if shape.ratios[0] != 100 && shape.ratios[0] != 0 {
            out.push_str(&format!("<w:w w:val=\"{}\"/>", shape.ratios[0]));
        }
        if shape.kerning {
            out.push_str("<w:kern w:val=\"2\"/>");
        }
        // HWP offsets lower the text, Word positions raise it.
        let position = -(base * i64::from(shape.char_offsets[0]) / 5000);
        if position != 0 {
            out.push_str(&format!("<w:position w:val=\"{position}\"/>"));
        }
        let half_points = (size / 50).max(2);
        out.push_str(&format!(
            "<w:sz w:val=\"{half_points}\"/><w:szCs w:val=\"{half_points}\"/>"
        ));
        if shape.underline_type != UnderlineType::None {
            let style = match shape.underline_shape {
                1 => "dash",
                2 => "dotted",
                3 => "dotDash",
                4 => "dotDotDash",
                5 => "dashLong",
                7 => "double",
                11 | 12 => "wave",
                _ => "single",
            };
            if shape.underline_type != UnderlineType::Bottom {
                self.report.add(
                    "text.overline",
                    "line above or through text kept as underline",
                );
            }
            out.push_str(&format!(
                "<w:u w:val=\"{style}\" w:color=\"{}\"/>",
                color(shape.underline_color).unwrap_or_else(|| "auto".into())
            ));
        }
        let background = color(shape.shade_color).or_else(|| self.fill_color(shape.border_fill_id));
        if let Some(value) = background.filter(|value| value != "FFFFFF") {
            out.push_str(&shading(&value));
        }
        if shape.superscript {
            out.push_str("<w:vertAlign w:val=\"superscript\"/>");
        } else if shape.subscript {
            out.push_str("<w:vertAlign w:val=\"subscript\"/>");
        }
        if shape.emphasis_dot != 0 {
            out.push_str("<w:em w:val=\"dot\"/>");
        }
        self.run_cache.insert(id, out.clone());
        out
    }

    /// Content of `w:pPr` for a paragraph shape, without style, numbering or section.
    pub(super) fn paragraph_properties(&mut self, shape: &ParaShape, font_size: i64) -> ParaProps {
        let mut props = ParaProps::default();
        if shape.attr1 & (1 << 17) != 0 {
            props.keep.push_str("<w:keepNext/>");
        }
        if shape.attr1 & (1 << 18) != 0 {
            props.keep.push_str("<w:keepLines/>");
        }
        props.page_break_before = shape.attr1 & (1 << 19) != 0;

        if let Some(fill) = self.border_fill(shape.border_fill_id).cloned() {
            let sides = ["left", "right", "top", "bottom"];
            if fill
                .borders
                .iter()
                .any(|line| line.line_type != BorderLineType::None && line.width > 0)
            {
                // Word orders paragraph borders top, left, bottom, right.
                props.borders.push_str("<w:pBdr>");
                for index in [2, 0, 3, 1] {
                    let space = (i64::from(shape.border_spacing[index]) / 100).clamp(0, 31);
                    props
                        .borders
                        .push_str(&border(sides[index], &fill.borders[index], space));
                }
                props.borders.push_str("</w:pBdr>");
            }
        }
        if let Some(value) = self.fill_color(shape.border_fill_id) {
            if value != "FFFFFF" {
                props.borders.push_str(&shading(&value));
            }
        }

        if let Some(tab_def) = self
            .doc
            .doc_info
            .tab_defs
            .get(usize::from(shape.tab_def_id))
        {
            if !tab_def.tabs.is_empty() {
                props.tabs.push_str("<w:tabs>");
                for tab in &tab_def.tabs {
                    let kind = match tab.tab_type {
                        1 => "right",
                        2 => "center",
                        3 => "decimal",
                        _ => "left",
                    };
                    let leader = match tab.fill_type {
                        0 => "",
                        1 => " w:leader=\"underscore\"",
                        2 => " w:leader=\"hyphen\"",
                        _ => " w:leader=\"dot\"",
                    };
                    // Tab positions are stored doubled, like paragraph margins.
                    props.tabs.push_str(&format!(
                        "<w:tab w:val=\"{kind}\" w:pos=\"{}\"{leader}/>",
                        tab.position / 10
                    ));
                }
                props.tabs.push_str("</w:tabs>");
            }
        }

        let doc_info = &self.doc.doc_info;
        let hu = |raw: i32| paragraph_margin_hwpunit(raw, doc_info).round() as i64;
        let (line, rule) = match shape.line_spacing_type {
            // 160 % of the font size corresponds to about 320 in Word's 240ths of a line.
            LineSpacingType::Percent => (i64::from(shape.line_spacing.max(50)) * 2, "auto"),
            LineSpacingType::Fixed => (twips(i64::from(shape.line_spacing) / 2), "exact"),
            LineSpacingType::Minimum => (twips(i64::from(shape.line_spacing) / 2), "atLeast"),
            LineSpacingType::SpaceOnly => (
                twips(font_size + i64::from(shape.line_spacing) / 2),
                "atLeast",
            ),
        };
        props.spacing = format!(
            "<w:spacing w:before=\"{}\" w:after=\"{}\" w:line=\"{}\" w:lineRule=\"{rule}\"/>",
            twips(hu(shape.spacing_before)).max(0),
            twips(hu(shape.spacing_after)).max(0),
            line.max(1)
        );

        let left = twips(hu(shape.margin_left));
        let right = twips(hu(shape.margin_right));
        let indent = twips(hu(shape.indent));
        // A negative HWP indent hangs: the first line stays at the margin.
        let first = if indent < 0 {
            format!(
                " w:left=\"{}\" w:right=\"{right}\" w:hanging=\"{}\"",
                left - indent,
                -indent
            )
        } else {
            format!(" w:left=\"{left}\" w:right=\"{right}\" w:firstLine=\"{indent}\"")
        };
        props.indent = format!("<w:ind{first}/>");

        let align = match shape.alignment {
            Alignment::Justify => "both",
            Alignment::Left => "left",
            Alignment::Right => "right",
            Alignment::Center => "center",
            Alignment::Distribute | Alignment::Split => "distribute",
        };
        props.align = format!("<w:jc w:val=\"{align}\"/>");
        props
    }
}

/// Parts of `w:pPr`, kept apart because the schema fixes their order.
#[derive(Default)]
pub(super) struct ParaProps {
    pub style: String,
    pub keep: String,
    pub page_break_before: bool,
    pub numbering: String,
    pub borders: String,
    pub tabs: String,
    pub spacing: String,
    pub indent: String,
    pub align: String,
    pub outline: String,
    pub section: String,
}

impl ParaProps {
    pub fn xml(&self) -> String {
        let mut inner = String::new();
        inner.push_str(&self.style);
        inner.push_str(&self.keep);
        if self.page_break_before {
            inner.push_str("<w:pageBreakBefore/>");
        }
        inner.push_str(&self.numbering);
        inner.push_str(&self.borders);
        inner.push_str(&self.tabs);
        inner.push_str(&self.spacing);
        inner.push_str(&self.indent);
        inner.push_str(&self.align);
        inner.push_str(&self.outline);
        inner.push_str(&self.section);
        if inner.is_empty() {
            inner
        } else {
            format!("<w:pPr>{inner}</w:pPr>")
        }
    }
}
