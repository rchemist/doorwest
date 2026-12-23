//! Theme (`ppt/theme/themeN.xml`) and the master's color map.
use crate::color::{Color, SchemeColor};
use crate::model::fill::{Fill, Line};

/// The 12 theme color slots in `a:clrScheme` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSlot {
    Dk1,
    Lt1,
    Dk2,
    Lt2,
    Accent1,
    Accent2,
    Accent3,
    Accent4,
    Accent5,
    Accent6,
    Hlink,
    FolHlink,
}

impl ThemeSlot {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "dk1" => Self::Dk1,
            "lt1" => Self::Lt1,
            "dk2" => Self::Dk2,
            "lt2" => Self::Lt2,
            "accent1" => Self::Accent1,
            "accent2" => Self::Accent2,
            "accent3" => Self::Accent3,
            "accent4" => Self::Accent4,
            "accent5" => Self::Accent5,
            "accent6" => Self::Accent6,
            "hlink" => Self::Hlink,
            "folHlink" => Self::FolHlink,
            _ => return None,
        })
    }
}

/// Resolved RGB values of the theme color scheme.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeColors {
    pub name: String,
    pub rgb: [(u8, u8, u8); 12],
}

impl ThemeColors {
    pub fn get(&self, slot: ThemeSlot) -> (u8, u8, u8) {
        self.rgb[slot as usize]
    }
}

/// `bg1`/`tx1`/`bg2`/`tx2`/`accent*`/`hlink`/`folHlink` → theme slot (`p:clrMap`).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorMap {
    pub bg1: ThemeSlot,
    pub tx1: ThemeSlot,
    pub bg2: ThemeSlot,
    pub tx2: ThemeSlot,
    pub accent1: ThemeSlot,
    pub accent2: ThemeSlot,
    pub accent3: ThemeSlot,
    pub accent4: ThemeSlot,
    pub accent5: ThemeSlot,
    pub accent6: ThemeSlot,
    pub hlink: ThemeSlot,
    pub fol_hlink: ThemeSlot,
}

impl ColorMap {
    /// The map PowerPoint writes for light themes.
    pub fn default_map() -> Self {
        ColorMap {
            bg1: ThemeSlot::Lt1,
            tx1: ThemeSlot::Dk1,
            bg2: ThemeSlot::Lt2,
            tx2: ThemeSlot::Dk2,
            accent1: ThemeSlot::Accent1,
            accent2: ThemeSlot::Accent2,
            accent3: ThemeSlot::Accent3,
            accent4: ThemeSlot::Accent4,
            accent5: ThemeSlot::Accent5,
            accent6: ThemeSlot::Accent6,
            hlink: ThemeSlot::Hlink,
            fol_hlink: ThemeSlot::FolHlink,
        }
    }

    /// Theme slot behind a scheme color name (`phClr` has none; it maps to Dk1 as a safe fallback).
    pub fn slot(&self, c: SchemeColor) -> ThemeSlot {
        match c {
            SchemeColor::Bg1 => self.bg1,
            SchemeColor::Tx1 => self.tx1,
            SchemeColor::Bg2 => self.bg2,
            SchemeColor::Tx2 => self.tx2,
            SchemeColor::Accent1 => self.accent1,
            SchemeColor::Accent2 => self.accent2,
            SchemeColor::Accent3 => self.accent3,
            SchemeColor::Accent4 => self.accent4,
            SchemeColor::Accent5 => self.accent5,
            SchemeColor::Accent6 => self.accent6,
            SchemeColor::Hlink => self.hlink,
            SchemeColor::FolHlink => self.fol_hlink,
            SchemeColor::Dk1 | SchemeColor::PhClr => ThemeSlot::Dk1,
            SchemeColor::Lt1 => ThemeSlot::Lt1,
            SchemeColor::Dk2 => ThemeSlot::Dk2,
            SchemeColor::Lt2 => ThemeSlot::Lt2,
        }
    }

    /// Set one entry by attribute name (`bg1`, `tx1`, ...).
    pub fn set(&mut self, name: &str, v: ThemeSlot) {
        match name {
            "bg1" => self.bg1 = v,
            "tx1" => self.tx1 = v,
            "bg2" => self.bg2 = v,
            "tx2" => self.tx2 = v,
            "accent1" => self.accent1 = v,
            "accent2" => self.accent2 = v,
            "accent3" => self.accent3 = v,
            "accent4" => self.accent4 = v,
            "accent5" => self.accent5 = v,
            "accent6" => self.accent6 = v,
            "hlink" => self.hlink = v,
            "folHlink" => self.fol_hlink = v,
            _ => {}
        }
    }
}

/// One `a:majorFont` / `a:minorFont`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontSet {
    pub latin: String,
    pub ea: String,
    pub cs: String,
    /// `<a:font script="Hang" typeface="..."/>` entries.
    pub scripts: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontScheme {
    pub name: String,
    pub major: FontSet,
    pub minor: FontSet,
}

/// `a:fmtScheme` lists referenced by 1-based style-matrix indices (`fillRef idx`, `lnRef idx`, `bgFillStyleLst`).
/// Colors inside use `phClr`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormatScheme {
    pub fills: Vec<Fill>,
    pub lines: Vec<Line>,
    pub bg_fills: Vec<Fill>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub colors: ThemeColors,
    pub fonts: FontScheme,
    pub format: FormatScheme,
}

impl Theme {
    /// Office default theme colors, used when a deck has no readable theme.
    pub fn office_default() -> Self {
        let rgb = |h: u32| {
            (
                ((h >> 16) & 255) as u8,
                ((h >> 8) & 255) as u8,
                (h & 255) as u8,
            )
        };
        Theme {
            name: "Office Theme".into(),
            colors: ThemeColors {
                name: "Office".into(),
                rgb: [
                    rgb(0x000000),
                    rgb(0xFFFFFF),
                    rgb(0x44546A),
                    rgb(0xE7E6E6),
                    rgb(0x4472C4),
                    rgb(0xED7D31),
                    rgb(0xA5A5A5),
                    rgb(0xFFC000),
                    rgb(0x5B9BD5),
                    rgb(0x70AD47),
                    rgb(0x0563C1),
                    rgb(0x954F72),
                ],
            },
            fonts: FontScheme::default(),
            format: FormatScheme::default(),
        }
    }
}

#[allow(unused)]
fn _color_is_used(_: &Color) {}
