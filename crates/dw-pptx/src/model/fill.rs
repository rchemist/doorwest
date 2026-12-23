//! Fills and lines (DrawingML `a:*Fill`, `a:ln`). Raw OOXML units: percentages 100000 = 100 %,
//! angles in 60000ths of a degree, lengths in EMU.
use crate::color::Color;

/// How a picture or gradient is anchored, `a:fillRect`/`a:srcRect`/`a:tileRect` edges (1/1000 %).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectPct {
    pub l: i64,
    pub t: i64,
    pub r: i64,
    pub b: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GradStop {
    /// 1/1000 percent along the gradient.
    pub pos: i64,
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GradKind {
    /// `a:lin ang scaled`
    Linear { ang: i64, scaled: bool },
    /// `a:path path="circle|rect|shape"` with `a:fillToRect`.
    Path { path: String, fill_to: RectPct },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub tx: i64,
    pub ty: i64,
    /// 1/1000 percent
    pub sx: i64,
    pub sy: i64,
    pub flip: String,
    pub algn: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlipMode {
    /// `a:stretch` with optional `a:fillRect`.
    Stretch(Option<RectPct>),
    Tile(Tile),
}

/// A picture reference (`a:blip` + fill mode).
#[derive(Clone, Debug, PartialEq)]
pub struct Blip {
    /// `r:embed` relationship id, as written.
    pub embed: String,
    /// Resolved package part (`ppt/media/image1.png`); `None` when the relationship is missing or external.
    pub part: Option<String>,
    /// `alphaModFix amt`, 1/1000 percent (100000 = opaque).
    pub alpha_mod_fix: Option<i64>,
    pub src_rect: Option<RectPct>,
    pub mode: BlipMode,
    pub rot_with_shape: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    /// `a:noFill`
    None,
    Solid(Color),
    Gradient {
        stops: Vec<GradStop>,
        kind: Option<GradKind>,
        rot_with_shape: bool,
    },
    Blip(Blip),
    Pattern {
        prst: String,
        fg: Color,
        bg: Color,
    },
    /// `a:grpFill`: take the fill of the enclosing group.
    Group,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dash {
    Preset(String),
    /// `a:custDash`: (dash, space) pairs in 1/1000 percent of the line width.
    Custom(Vec<(i64, i64)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineEnd {
    /// `none|triangle|stealth|diamond|oval|arrow`
    pub kind: String,
    pub w: String,
    pub len: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LineJoin {
    Round,
    Bevel,
    /// miter limit in 1/1000 percent (`None` = default)
    Miter(Option<i64>),
}

/// `a:ln`. A field that is `None` is not set here and is inherited (style matrix, then master).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub w: Option<i64>,
    pub cap: Option<String>,
    pub cmpd: Option<String>,
    pub fill: Option<Fill>,
    pub dash: Option<Dash>,
    pub join: Option<LineJoin>,
    pub head_end: Option<LineEnd>,
    pub tail_end: Option<LineEnd>,
}
