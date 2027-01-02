//! Run and paragraph properties, style sheets, lists, and their tables in the model.

use std::collections::HashMap;

use super::xml::Element;
use crate::report::LossReport;
use rhwp::model::document::DocInfo;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::style::{
    border_width_index, Alignment, BorderFill, BorderLine, BorderLineType, Bullet, CharShape, Fill,
    FillType, Font, HeadType, LineSpacingType, Numbering, ParaShape, SolidFill, TabDef, TabItem,
    UnderlineType,
};

/// Twips to HWPUNIT.
pub(super) fn hu(twips: i64) -> i64 {
    twips.clamp(-4_000_000, 4_000_000) * 5
}

pub(super) fn val(element: &Element) -> &str {
    element.attribute("val").unwrap_or_default()
}

pub(super) fn number(element: &Element, attribute: &str) -> Option<i64> {
    let value = element.attribute(attribute)?.trim();
    value
        .parse::<i64>()
        .ok()
        .or_else(|| value.parse::<f64>().ok().map(|v| v.round() as i64))
}

/// State of an on/off element such as `w:b`.
pub(super) fn toggle(element: &Element) -> bool {
    !matches!(val(element), "0" | "false" | "off" | "none")
}

/// `RRGGBB` as a `0x00BBGGRR` color.
pub(super) fn color(value: &str) -> Option<u32> {
    if value.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(value, 16).ok()?;
    Some(((rgb & 0xFF) << 16) | (rgb & 0xFF00) | (rgb >> 16))
}

fn highlight(name: &str) -> Option<u32> {
    let rgb = match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        _ => return None,
    };
    color(rgb)
}

fn shade(element: &Element) -> Option<u32> {
    element.attribute("fill").and_then(color)
}

/// One border of `w:pBdr`, `w:tblBorders` or `w:tcBorders`.
pub(super) fn border_line(element: &Element) -> BorderLine {
    let line_type = match val(element) {
        "nil" | "none" | "" => BorderLineType::None,
        "dashed" | "dashSmallGap" => BorderLineType::Dash,
        "dotted" => BorderLineType::Dot,
        "dotDash" => BorderLineType::DashDot,
        "dotDotDash" => BorderLineType::DashDotDot,
        "double" => BorderLineType::Double,
        "thinThickSmallGap" | "thinThickMediumGap" | "thinThickLargeGap" => {
            BorderLineType::ThinThickDouble
        }
        "thickThinSmallGap" | "thickThinMediumGap" | "thickThinLargeGap" => {
            BorderLineType::ThickThinDouble
        }
        "triple" | "thinThickThinSmallGap" => BorderLineType::ThinThickThinTriple,
        "wave" => BorderLineType::Wave,
        "doubleWave" => BorderLineType::DoubleWave,
        _ => BorderLineType::Solid,
    };
    let eighths = number(element, "sz").unwrap_or(4).clamp(0, 96);
    BorderLine {
        line_type,
        width: if line_type == BorderLineType::None {
            0
        } else {
            border_width_index(eighths as f64 / 8.0 * 25.4 / 72.0)
        },
        color: element.attribute("color").and_then(color).unwrap_or(0),
    }
}

pub(super) const NO_LINE: BorderLine = BorderLine {
    line_type: BorderLineType::None,
    width: 0,
    color: 0,
};

macro_rules! merge {
    ($into:ident, $from:ident, $($field:ident),+) => {
        $(if $from.$field.is_some() { $into.$field = $from.$field.clone(); })+
    };
}

#[derive(Clone, Default)]
pub(super) struct RunProps {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<(u8, bool)>,
    pub underline_color: Option<u32>,
    pub strike: Option<bool>,
    pub color: Option<u32>,
    /// Half points.
    pub size: Option<i64>,
    pub font_east: Option<String>,
    pub font_latin: Option<String>,
    /// Twips.
    pub spacing: Option<i64>,
    pub scale: Option<i64>,
    /// Half points, positive raises.
    pub position: Option<i64>,
    pub shade: Option<u32>,
    /// 0 baseline, 1 superscript, 2 subscript.
    pub vertical: Option<u8>,
    pub outline: Option<bool>,
    pub shadow: Option<bool>,
    pub emboss: Option<bool>,
    pub imprint: Option<bool>,
    pub emphasis: Option<bool>,
    pub hidden: Option<bool>,
}

/// Theme fonts by `asciiTheme` value.
pub(super) type Theme = HashMap<String, String>;

impl RunProps {
    pub fn parse(element: Option<&Element>, theme: &Theme) -> Self {
        let mut out = Self::default();
        let Some(element) = element else {
            return out;
        };
        for child in element.elements() {
            match child.name.as_str() {
                "b" => out.bold = Some(toggle(child)),
                "i" => out.italic = Some(toggle(child)),
                "u" => {
                    let style = match val(child) {
                        "dash" => 1,
                        "dotted" => 2,
                        "dotDash" => 3,
                        "dotDotDash" => 4,
                        "dashLong" => 5,
                        "double" => 7,
                        "wave" => 11,
                        _ => 0,
                    };
                    out.underline = Some((style, !matches!(val(child), "none" | "")));
                    out.underline_color = child.attribute("color").and_then(color);
                }
                "strike" | "dstrike" => out.strike = Some(toggle(child)),
                "color" => out.color = color(val(child)).or(Some(0)),
                "sz" => out.size = number(child, "val"),
                "rFonts" => {
                    let pick = |plain: &str, themed: &str| {
                        child
                            .attribute(plain)
                            .map(str::to_string)
                            .or_else(|| child.attribute(themed).and_then(|t| theme.get(t).cloned()))
                    };
                    out.font_east = pick("eastAsia", "eastAsiaTheme");
                    out.font_latin = pick("ascii", "asciiTheme");
                }
                "spacing" => out.spacing = number(child, "val"),
                "w" => out.scale = number(child, "val"),
                "position" => out.position = number(child, "val"),
                "shd" => out.shade = shade(child).or(out.shade),
                "highlight" => out.shade = highlight(val(child)).or(out.shade),
                "vertAlign" => {
                    out.vertical = Some(match val(child) {
                        "superscript" => 1,
                        "subscript" => 2,
                        _ => 0,
                    })
                }
                "outline" => out.outline = Some(toggle(child)),
                "shadow" => out.shadow = Some(toggle(child)),
                "emboss" => out.emboss = Some(toggle(child)),
                "imprint" => out.imprint = Some(toggle(child)),
                "em" => out.emphasis = Some(toggle(child)),
                "vanish" => out.hidden = Some(toggle(child)),
                _ => {}
            }
        }
        out
    }

    /// Applies `from` over `self`.
    pub fn merge(&mut self, from: &Self) {
        merge!(
            self,
            from,
            bold,
            italic,
            underline,
            underline_color,
            strike,
            color,
            size,
            font_east,
            font_latin,
            spacing,
            scale,
            position,
            shade,
            vertical,
            outline,
            shadow,
            emboss,
            imprint,
            emphasis,
            hidden
        );
    }

    /// Font size in HWPUNIT (100 per point).
    pub fn base_size(&self) -> i32 {
        (self.size.unwrap_or(20).clamp(2, 3276) * 50) as i32
    }
}

#[derive(Clone, Default)]
pub(super) struct ParaProps {
    pub align: Option<Alignment>,
    pub left: Option<i64>,
    pub right: Option<i64>,
    /// First line relative to `left`; negative hangs.
    pub first: Option<i64>,
    pub before: Option<i64>,
    pub after: Option<i64>,
    pub line: Option<(i64, LineSpacingType)>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub numbering: Option<(String, u8)>,
    pub borders: Option<[BorderLine; 4]>,
    pub shade: Option<u32>,
    pub tabs: Option<Vec<(i64, u8, u8)>>,
    pub outline: Option<u8>,
}

impl ParaProps {
    pub fn parse(element: Option<&Element>) -> Self {
        let mut out = Self::default();
        let Some(element) = element else {
            return out;
        };
        for child in element.elements() {
            match child.name.as_str() {
                "jc" => {
                    out.align = Some(match val(child) {
                        "center" => Alignment::Center,
                        "right" | "end" => Alignment::Right,
                        "both" => Alignment::Justify,
                        "distribute" => Alignment::Distribute,
                        _ => Alignment::Left,
                    })
                }
                "ind" => {
                    out.left = number(child, "left").or_else(|| number(child, "start"));
                    out.right = number(child, "right").or_else(|| number(child, "end"));
                    out.first = number(child, "hanging")
                        .map(|v| -v)
                        .or_else(|| number(child, "firstLine"));
                }
                "spacing" => {
                    out.before = number(child, "before");
                    out.after = number(child, "after");
                    out.line = number(child, "line").map(|line| {
                        let rule = match child.attribute("lineRule") {
                            Some("exact") => LineSpacingType::Fixed,
                            Some("atLeast") => LineSpacingType::Minimum,
                            _ => LineSpacingType::Percent,
                        };
                        (line, rule)
                    });
                }
                "keepNext" => out.keep_next = Some(toggle(child)),
                "keepLines" => out.keep_lines = Some(toggle(child)),
                "pageBreakBefore" => out.page_break_before = Some(toggle(child)),
                "numPr" => {
                    let id = child.child("numId").map(val).unwrap_or_default();
                    let level = child
                        .child("ilvl")
                        .and_then(|l| number(l, "val"))
                        .unwrap_or(0);
                    out.numbering = Some((id.to_string(), level.clamp(0, 8) as u8));
                }
                "pBdr" => {
                    let side =
                        |name: &str| child.child(name).map_or(NO_LINE, |line| border_line(line));
                    out.borders = Some([side("left"), side("right"), side("top"), side("bottom")]);
                }
                "shd" => out.shade = shade(child),
                "tabs" => {
                    let tabs = child
                        .children_named("tab")
                        .filter(|tab| val(tab) != "clear")
                        .map(|tab| {
                            let kind = match val(tab) {
                                "right" | "end" => 1,
                                "center" => 2,
                                "decimal" => 3,
                                _ => 0,
                            };
                            let leader = match tab.attribute("leader") {
                                Some("underscore") => 1,
                                Some("hyphen") => 2,
                                Some("dot" | "middleDot") => 3,
                                _ => 0,
                            };
                            (number(tab, "pos").unwrap_or(0), kind, leader)
                        })
                        .collect();
                    out.tabs = Some(tabs);
                }
                "outlineLvl" => {
                    out.outline = number(child, "val")
                        .filter(|&v| (0..9).contains(&v))
                        .map(|v| v as u8)
                }
                _ => {}
            }
        }
        out
    }

    pub fn merge(&mut self, from: &Self) {
        merge!(
            self,
            from,
            align,
            left,
            right,
            first,
            before,
            after,
            line,
            keep_next,
            keep_lines,
            page_break_before,
            numbering,
            borders,
            shade,
            tabs,
            outline
        );
    }
}

/// A style of `styles.xml` with its parents applied.
#[derive(Clone, Default)]
pub(super) struct StyleDef {
    pub name: String,
    pub character: bool,
    pub run: RunProps,
    pub paragraph: ParaProps,
    pub table: Option<Element>,
    pub next: Option<String>,
}

#[derive(Default)]
pub(super) struct StyleSheet {
    pub run_default: RunProps,
    pub paragraph_default: ParaProps,
    /// Style ids in document order.
    pub order: Vec<String>,
    pub styles: HashMap<String, StyleDef>,
    pub default_paragraph: Option<String>,
    pub default_table: Option<String>,
}

pub(super) fn style_sheet(
    root: Option<&Element>,
    theme: &Theme,
    report: &mut LossReport,
) -> StyleSheet {
    let mut sheet = StyleSheet::default();
    let Some(root) = root else {
        return sheet;
    };
    if let Some(defaults) = root.child("docDefaults") {
        sheet.run_default = RunProps::parse(
            defaults.child("rPrDefault").and_then(|d| d.child("rPr")),
            theme,
        );
        sheet.paragraph_default =
            ParaProps::parse(defaults.child("pPrDefault").and_then(|d| d.child("pPr")));
    }
    let raw: HashMap<&str, &Element> = root
        .children_named("style")
        .filter_map(|style| Some((style.attribute("styleId")?, style)))
        .collect();
    for style in root.children_named("style") {
        let Some(id) = style.attribute("styleId") else {
            continue;
        };
        let kind = style.attribute("type").unwrap_or("paragraph");
        // Parents first; a cycle ends at the depth limit.
        let mut chain = vec![style];
        while chain.len() < 20 {
            let parent = chain
                .last()
                .and_then(|s| s.child("basedOn"))
                .and_then(|b| raw.get(val(b)).copied());
            let Some(parent) = parent else { break };
            chain.push(parent);
        }
        let mut def = StyleDef {
            name: style.child("name").map(val).unwrap_or(id).to_string(),
            character: kind == "character",
            next: style.child("next").map(|n| val(n).to_string()),
            ..Default::default()
        };
        for item in chain.iter().rev() {
            def.run.merge(&RunProps::parse(item.child("rPr"), theme));
            def.paragraph.merge(&ParaProps::parse(item.child("pPr")));
            if let Some(table) = item.child("tblPr") {
                if table.child("tblBorders").is_some() || def.table.is_none() {
                    def.table = Some(table.clone());
                }
            }
            if kind == "table" && item.child("tblStylePr").is_some() {
                report.add(
                    "table.conditionalStyle",
                    "header, band or edge formatting of a table style",
                );
            }
        }
        let is_default = style.attribute("default") == Some("1");
        match kind {
            "paragraph" if is_default => sheet.default_paragraph = Some(id.to_string()),
            "table" if is_default => sheet.default_table = Some(id.to_string()),
            _ => {}
        }
        if kind != "numbering" {
            sheet.order.push(id.to_string());
            sheet.styles.insert(id.to_string(), def);
        }
    }
    sheet
}

/// One level of a list.
#[derive(Clone)]
pub(super) struct Level {
    pub format: String,
    pub text: String,
    pub start: u32,
    pub paragraph: ParaProps,
}

/// Levels of each `w:num`.
pub(super) fn lists(root: Option<&Element>) -> HashMap<String, Vec<Level>> {
    let mut out = HashMap::new();
    let Some(root) = root else {
        return out;
    };
    let level = |element: &Element| Level {
        format: element
            .child("numFmt")
            .map(val)
            .unwrap_or("decimal")
            .to_string(),
        text: element
            .child("lvlText")
            .map(val)
            .unwrap_or_default()
            .to_string(),
        start: element
            .child("start")
            .and_then(|s| number(s, "val"))
            .unwrap_or(1)
            .clamp(0, 30_000) as u32,
        paragraph: ParaProps::parse(element.child("pPr")),
    };
    let blank = Level {
        format: "decimal".into(),
        text: String::new(),
        start: 1,
        paragraph: ParaProps::default(),
    };
    let mut abstracts: HashMap<&str, Vec<Level>> = HashMap::new();
    for definition in root.children_named("abstractNum") {
        let mut levels = vec![blank.clone(); 9];
        for element in definition.children_named("lvl") {
            if let Some(index) = number(element, "ilvl").filter(|i| (0..9).contains(i)) {
                levels[index as usize] = level(element);
            }
        }
        if let Some(id) = definition.attribute("abstractNumId") {
            abstracts.insert(id, levels);
        }
    }
    for instance in root.children_named("num") {
        let (Some(id), Some(of)) = (
            instance.attribute("numId"),
            instance.child("abstractNumId").map(val),
        ) else {
            continue;
        };
        let Some(mut levels) = abstracts.get(of).cloned() else {
            continue;
        };
        for override_ in instance.children_named("lvlOverride") {
            let Some(index) = number(override_, "ilvl").filter(|i| (0..9).contains(i)) else {
                continue;
            };
            if let Some(element) = override_.child("lvl") {
                levels[index as usize] = level(element);
            }
            if let Some(start) = override_
                .child("startOverride")
                .and_then(|s| number(s, "val"))
            {
                levels[index as usize].start = start.clamp(0, 30_000) as u32;
            }
        }
        out.insert(id.to_string(), levels);
    }
    out
}

/// HWP number format code of a Word number format.
fn format_code(name: &str) -> Option<u8> {
    Some(match name {
        "decimal" | "decimalZero" | "none" => 0,
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" => 1,
        "upperRoman" => 2,
        "lowerRoman" => 3,
        "upperLetter" => 4,
        "lowerLetter" => 5,
        "ganada" => 8,
        "chosung" => 10,
        "koreanDigital" | "koreanCounting" => 12,
        "chineseCounting" | "ideographDigital" | "japaneseCounting" => 13,
        "ideographTraditional" => 16,
        "chicago" => 0x80,
        _ => return None,
    })
}

/// The tables of the model that paragraphs and runs refer to, without duplicates.
pub(super) struct Tables {
    pub info: DocInfo,
    fonts: Vec<String>,
    chars: HashMap<String, u32>,
    paragraphs: HashMap<String, u16>,
    fills: HashMap<String, u16>,
    tabs: HashMap<String, u16>,
    numberings: HashMap<String, u16>,
    bullets: HashMap<(String, u8), u16>,
}

impl Tables {
    pub fn new() -> Self {
        let mut tables = Self {
            info: DocInfo::default(),
            fonts: Vec::new(),
            chars: HashMap::new(),
            paragraphs: HashMap::new(),
            fills: HashMap::new(),
            tabs: HashMap::new(),
            numberings: HashMap::new(),
            bullets: HashMap::new(),
        };
        tables.info.font_faces = vec![Vec::new(); 7];
        // Id 1 is "no border, no background"; tab definition 0 is empty.
        tables.border_fill([NO_LINE; 4], None);
        tables.tab_def(&[]);
        tables
    }

    fn font(&mut self, name: &str) -> u16 {
        if let Some(index) = self.fonts.iter().position(|f| f == name) {
            return index as u16;
        }
        self.fonts.push(name.to_string());
        for faces in &mut self.info.font_faces {
            faces.push(Font {
                name: name.to_string(),
                alt_type: 1,
                ..Default::default()
            });
        }
        (self.fonts.len() - 1) as u16
    }

    /// Id (1-based) of a border and background combination.
    pub fn border_fill(&mut self, borders: [BorderLine; 4], background: Option<u32>) -> u16 {
        let fill = match background {
            Some(value) => Fill {
                fill_type: FillType::Solid,
                solid: Some(SolidFill {
                    background_color: value,
                    ..Default::default()
                }),
                ..Default::default()
            },
            None => Fill::default(),
        };
        let border_fill = BorderFill {
            borders,
            fill,
            ..Default::default()
        };
        let key = format!("{border_fill:?}");
        if let Some(&id) = self.fills.get(&key) {
            return id;
        }
        self.info.border_fills.push(border_fill);
        let id = self.info.border_fills.len() as u16;
        self.fills.insert(key, id);
        id
    }

    fn tab_def(&mut self, tabs: &[(i64, u8, u8)]) -> u16 {
        let key = format!("{tabs:?}");
        if let Some(&id) = self.tabs.get(&key) {
            return id;
        }
        self.info.tab_defs.push(TabDef {
            tabs: tabs
                .iter()
                .map(|&(position, tab_type, fill_type)| TabItem {
                    // Stored doubled, like paragraph margins.
                    position: (hu(position.max(0)) * 2) as u32,
                    tab_type,
                    fill_type,
                })
                .collect(),
            ..Default::default()
        });
        let id = (self.info.tab_defs.len() - 1) as u16;
        self.tabs.insert(key, id);
        id
    }

    pub fn char_shape(&mut self, props: &RunProps) -> u32 {
        const FALLBACK: &str = "함초롬바탕";
        let east = props
            .font_east
            .clone()
            .or_else(|| props.font_latin.clone())
            .unwrap_or_else(|| FALLBACK.into());
        let latin = props.font_latin.clone().unwrap_or_else(|| east.clone());
        let east = self.font(&east);
        let latin = self.font(&latin);
        let base = props.base_size();
        let mut shape = CharShape {
            font_ids: [east, latin, east, east, east, latin, east],
            base_size: base,
            bold: props.bold.unwrap_or(false),
            italic: props.italic.unwrap_or(false),
            strikethrough: props.strike.unwrap_or(false),
            text_color: props.color.unwrap_or(0),
            border_fill_id: 1,
            superscript: props.vertical == Some(1),
            subscript: props.vertical == Some(2),
            outline_type: u8::from(props.outline == Some(true)),
            shadow_type: u8::from(props.shadow == Some(true)),
            shadow_color: 0x00B2B2B2,
            emboss: props.emboss == Some(true),
            engrave: props.imprint == Some(true),
            emphasis_dot: u8::from(props.emphasis == Some(true)),
            ..Default::default()
        };
        if let Some((style, true)) = props.underline {
            shape.underline_type = UnderlineType::Bottom;
            shape.underline_shape = style;
            shape.underline_color = props.underline_color.unwrap_or(shape.text_color);
        }
        if let Some(value) = props.shade {
            shape.shade_color = value;
        }
        let spacing = props.spacing.unwrap_or(0) * 500 / i64::from(base);
        shape.spacings = [spacing.clamp(-50, 50) as i8; 7];
        shape.ratios = [props.scale.unwrap_or(100).clamp(50, 200) as u8; 7];
        let offset = -(props.position.unwrap_or(0) * 5000 / i64::from(base));
        shape.char_offsets = [offset.clamp(-100, 100) as i8; 7];
        self.add_char_shape(shape)
    }

    fn add_char_shape(&mut self, shape: CharShape) -> u32 {
        let key = format!("{shape:?}");
        if let Some(&id) = self.chars.get(&key) {
            return id;
        }
        self.info.char_shapes.push(shape);
        let id = (self.info.char_shapes.len() - 1) as u32;
        self.chars.insert(key, id);
        id
    }

    pub fn para_shape(&mut self, props: &ParaProps, list: Option<(HeadType, u16, u8)>) -> u16 {
        // Paragraph margins are stored as twice the HWPUNIT value, and must be even.
        let margin = |twips: i64| (hu(twips) * 2).clamp(-2_000_000, 2_000_000) as i32;
        let first = props.first.unwrap_or(0);
        let left = props.left.unwrap_or(0) + first.min(0);
        let (line_spacing_type, line_spacing) = match props.line {
            Some((line, LineSpacingType::Percent)) => {
                (LineSpacingType::Percent, (line / 2).clamp(50, 500) as i32)
            }
            Some((line, rule)) => (rule, margin(line.max(1))),
            None => (LineSpacingType::Percent, 120),
        };
        let border_fill_id = match props.borders {
            Some(borders) => self.border_fill(borders, props.shade),
            None => match props.shade {
                Some(shade) => self.border_fill([NO_LINE; 4], Some(shade)),
                None => 1,
            },
        };
        let tab_def_id = self.tab_def(props.tabs.as_deref().unwrap_or_default());
        let (head_type, numbering_id, level) = list.unwrap_or((HeadType::None, 0, 0));
        let mut attr1 = (1 << 7) | (1 << 8);
        if props.keep_next == Some(true) {
            attr1 |= 1 << 17;
        }
        if props.keep_lines == Some(true) {
            attr1 |= 1 << 18;
        }
        if props.page_break_before == Some(true) {
            attr1 |= 1 << 19;
        }
        let shape = ParaShape {
            attr1,
            margin_left: margin(left),
            margin_right: margin(props.right.unwrap_or(0)),
            indent: margin(first),
            spacing_before: margin(props.before.unwrap_or(0).max(0)),
            spacing_after: margin(props.after.unwrap_or(0).max(0)),
            line_spacing,
            line_spacing_type,
            alignment: props.align.unwrap_or(Alignment::Left),
            tab_def_id,
            numbering_id,
            border_fill_id,
            head_type,
            para_level: level.min(6),
            ..Default::default()
        };
        self.add_para_shape(shape)
    }

    fn add_para_shape(&mut self, shape: ParaShape) -> u16 {
        let key = format!("{shape:?}");
        if let Some(&id) = self.paragraphs.get(&key) {
            return id;
        }
        self.info.para_shapes.push(shape);
        let id = (self.info.para_shapes.len() - 1) as u16;
        self.paragraphs.insert(key, id);
        id
    }

    /// Makes paragraphs without content fit into `room` HWPUNIT, if they do not already.
    pub fn fit_blank(&mut self, paragraphs: &mut [Paragraph], room: i64) {
        let size = |tables: &Self, p: &Paragraph| {
            let id = p.char_shapes.first().map_or(0, |c| c.char_shape_id);
            i64::from(tables.info.char_shapes[id as usize].base_size)
        };
        let needed: i64 = paragraphs
            .iter()
            .map(|p| {
                let shape = &self.info.para_shapes[usize::from(p.para_shape_id)];
                let line = match shape.line_spacing_type {
                    LineSpacingType::Percent => 0,
                    _ => i64::from(shape.line_spacing) / 2,
                };
                let around = i64::from(shape.spacing_before) + i64::from(shape.spacing_after);
                size(self, p).max(line) + around / 2
            })
            .sum();
        if needed <= room {
            return;
        }
        // One point is the smallest text size there is.
        let share = (room / paragraphs.len() as i64).max(100);
        for paragraph in paragraphs {
            let line = size(self, paragraph).min(share) as i32;
            for reference in &mut paragraph.char_shapes {
                let mut shape = self.info.char_shapes[reference.char_shape_id as usize].clone();
                shape.base_size = line;
                reference.char_shape_id = self.add_char_shape(shape);
            }
            let mut shape = self.info.para_shapes[usize::from(paragraph.para_shape_id)].clone();
            shape.spacing_before = 0;
            shape.spacing_after = 0;
            shape.line_spacing_type = LineSpacingType::Fixed;
            // Stored doubled, like the margins.
            shape.line_spacing = line * 2;
            paragraph.para_shape_id = self.add_para_shape(shape);
        }
    }

    /// The model's list reference for level `level` of list `id`.
    pub fn list(
        &mut self,
        id: &str,
        level: u8,
        levels: &[Level],
        report: &mut LossReport,
    ) -> Option<(HeadType, u16, u8)> {
        let current = levels.get(usize::from(level))?;
        if level > 6 {
            report.add("numbering.level", "list levels below the seventh");
        }
        if current.format == "bullet" {
            let key = (id.to_string(), level);
            if let Some(&found) = self.bullets.get(&key) {
                return Some((HeadType::Bullet, found, level));
            }
            let mut mark = current.text.chars().next().unwrap_or('•');
            // Symbol-font bullets have no meaning without that font.
            if ('\u{E000}'..='\u{F8FF}').contains(&mark) || mark < ' ' {
                mark = match mark {
                    '\u{F0A7}' => '▪',
                    '\u{F0D8}' => '➢',
                    '\u{F0FC}' => '✓',
                    _ => '•',
                };
            }
            self.info.bullets.push(Bullet {
                bullet_char: mark,
                text_distance: 50,
                char_shape_id: u32::MAX,
                ..Default::default()
            });
            let found = self.info.bullets.len() as u16;
            self.info.bullet_count = u32::from(found);
            self.bullets.insert(key, found);
            return Some((HeadType::Bullet, found, level));
        }
        if let Some(&found) = self.numberings.get(id) {
            return Some((HeadType::Number, found, level));
        }
        let mut numbering = Numbering {
            start_number: 1,
            ..Default::default()
        };
        for (index, item) in levels.iter().enumerate().take(numbering.heads.len()) {
            let code = format_code(&item.format).unwrap_or_else(|| {
                report.add("numbering.format", "list number style HWP lacks");
                0
            });
            numbering.heads[index].number_format = code;
            numbering.heads[index].attr = u32::from(code & 0x0F) << 5;
            numbering.heads[index].text_distance = 50;
            numbering.heads[index].char_shape_id = u32::MAX;
            numbering.level_start_numbers[index] = item.start;
            let mut format = String::new();
            let mut chars = item.text.chars().peekable();
            while let Some(c) = chars.next() {
                match (c, chars.peek()) {
                    ('%', Some('1'..='9')) => format.push('^'),
                    ('^', _) => format.push_str("^^"),
                    _ => format.push(c),
                }
            }
            numbering.level_formats[index] = format;
        }
        self.info.numberings.push(numbering);
        let found = self.info.numberings.len() as u16;
        self.numberings.insert(id.to_string(), found);
        Some((HeadType::Number, found, level))
    }
}
