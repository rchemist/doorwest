//! Presentation-level model: slide size, slides, layouts, masters.
use crate::color::Color;
use crate::model::fill::Fill;
use crate::model::shape::Shape;
use crate::model::text::ListStyle;
use crate::model::theme::ColorMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlideSize {
    /// EMU
    pub cx: i64,
    pub cy: i64,
}

/// `p:bg`
#[derive(Clone, Debug, PartialEq)]
pub enum Background {
    /// `p:bgPr` fill
    Fill(Fill),
    /// `p:bgRef idx` into the theme's background fill list, with its `phClr` color.
    Ref { idx: i64, color: Option<Color> },
}

/// What slide, layout and master share: `p:cSld`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommonSlide {
    pub name: String,
    pub background: Option<Background>,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    /// Part name without leading slash, e.g. `ppt/slides/slide1.xml`.
    pub path: String,
    pub layout_path: Option<String>,
    pub common: CommonSlide,
    /// `p:clrMapOvr/a:overrideClrMapping`; `None` = master mapping.
    pub color_map_override: Option<ColorMap>,
    /// `show` attribute of `p:sld` (false = hidden slide).
    pub show: bool,
    pub show_master_shapes: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub path: String,
    pub master_path: Option<String>,
    /// `p:sldLayout type`
    pub kind: Option<String>,
    pub common: CommonSlide,
    pub color_map_override: Option<ColorMap>,
    pub show_master_shapes: bool,
}

/// `p:txStyles`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyles {
    pub title: ListStyle,
    pub body: ListStyle,
    pub other: ListStyle,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    pub path: String,
    pub theme_path: Option<String>,
    pub color_map: ColorMap,
    pub common: CommonSlide,
    pub text_styles: TextStyles,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presentation {
    pub slide_size: SlideSize,
    /// Slide parts in `p:sldIdLst` order.
    pub slide_paths: Vec<String>,
    pub master_paths: Vec<String>,
    /// `p:defaultTextStyle`
    pub default_text_style: ListStyle,
}
