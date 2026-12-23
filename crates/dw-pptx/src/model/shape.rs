//! Shape tree of a slide, layout or master (`p:spTree`).
//!
//! Every shape carries `span` — the byte range of its element in the part's XML — so edit code
//! and tools can point back at the original bytes.
use crate::color::Color;
use crate::model::fill::{Fill, Line};
use crate::model::table::Table;
use crate::model::text::TextBody;

/// Byte range `[start, end)` into the part's bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// `a:xfrm` / `p:xfrm` / `a:grpSpPr/a:xfrm`. `child_*` only for groups (child coordinate system).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xfrm {
    pub off_x: i64,
    pub off_y: i64,
    pub ext_cx: i64,
    pub ext_cy: i64,
    /// 60000ths of a degree
    pub rot: i64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub ch_off_x: i64,
    pub ch_off_y: i64,
    pub ch_ext_cx: i64,
    pub ch_ext_cy: i64,
}

/// `a:gd name fmla`; fmla kept verbatim (`val 5400`, `*/ w 1 2`, ...).
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub name: String,
    pub fmla: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(PathPt),
    LineTo(PathPt),
    /// `wR hR stAng swAng`, each a number or guide name.
    ArcTo {
        w_r: String,
        h_r: String,
        st_ang: String,
        sw_ang: String,
    },
    QuadBezTo(PathPt, PathPt),
    CubicBezTo(PathPt, PathPt, PathPt),
    Close,
}

/// `a:pt x y`: each a literal number or a guide name.
#[derive(Clone, Debug, PartialEq)]
pub struct PathPt {
    pub x: String,
    pub y: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeomPath {
    pub w: i64,
    pub h: i64,
    /// `none|norm|lighten|lightenLess|darken|darkenLess`; `None` = attribute absent (= `norm`)
    pub fill: Option<String>,
    /// `a:path stroke`; default true
    pub stroke: bool,
    pub extrusion_ok: bool,
    pub cmds: Vec<PathCmd>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustGeom {
    pub av_lst: Vec<Guide>,
    pub gd_lst: Vec<Guide>,
    pub paths: Vec<GeomPath>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    /// `a:prstGeom prst` with adjust values from `a:avLst`.
    Preset {
        name: String,
        adjust: Vec<Guide>,
    },
    Custom(CustGeom),
}

/// `a:ln` etc. as written on one shape (`p:spPr`). `None` fields inherit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeProps {
    pub xfrm: Option<Xfrm>,
    pub geometry: Option<Geometry>,
    pub fill: Option<Fill>,
    pub line: Option<Line>,
    /// `true` when `a:effectLst`/`a:effectDag`/`a:scene3d`/`a:sp3d` are present (drawn effects not modelled).
    pub has_effects: bool,
}

/// `p:style` references (`lnRef`, `fillRef`, `effectRef`, `fontRef`).
#[derive(Clone, Debug, PartialEq)]
pub struct StyleRef {
    pub idx: i64,
    pub color: Option<Color>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeStyle {
    pub ln_ref: Option<StyleRef>,
    pub fill_ref: Option<StyleRef>,
    pub effect_ref: Option<StyleRef>,
    /// `a:fontRef idx` (`major|minor|none`) and its color
    pub font_ref: Option<(String, Option<Color>)>,
}

/// `p:nvPr/p:ph`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placeholder {
    /// `title|ctrTitle|body|subTitle|dt|ftr|sldNum|pic|chart|tbl|...`; `None` = attribute absent (= `obj`).
    pub kind: Option<String>,
    pub idx: Option<u32>,
    /// `full|half|quarter`
    pub size: Option<String>,
    /// `horz|vert`
    pub orient: Option<String>,
    pub has_custom_prompt: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeBase {
    /// `p:cNvPr id` (unique per part).
    pub id: u32,
    pub name: String,
    pub hidden: bool,
    pub descr: String,
    pub ph: Option<Placeholder>,
    pub props: Box<ShapeProps>,
    pub style: Option<Box<ShapeStyle>>,
    pub span: Span,
    /// Inside an `mc:AlternateContent` branch: drawn, but not an edit spot (the other branch
    /// would keep the old text).
    pub alt: bool,
}

/// `p:sp`
#[derive(Clone, Debug, PartialEq)]
pub struct Sp {
    pub base: ShapeBase,
    /// `p:cNvSpPr txBox`
    pub is_text_box: bool,
    pub text: Option<Box<TextBody>>,
}

/// `p:pic`
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    pub base: ShapeBase,
    pub blip: Option<crate::model::fill::Blip>,
}

/// `p:cxnSp`
#[derive(Clone, Debug, PartialEq)]
pub struct Cxn {
    pub base: ShapeBase,
    /// `p:nvCxnSpPr/p:cNvCxnSpPr/a:stCxn` (start) and `a:endCxn` (end): `(id, idx)` of the connected
    /// shape and its connection site. P2 renders connectors with these (flip side choice).
    pub st_cxn: Option<(u32, u32)>,
    pub end_cxn: Option<(u32, u32)>,
}

/// `p:graphicFrame`
#[derive(Clone, Debug, PartialEq)]
pub struct GraphicFrame {
    pub base: ShapeBase,
    /// `p:xfrm` of the frame.
    pub xfrm: Option<Xfrm>,
    pub content: FrameContent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FrameContent {
    Table(Table),
    /// `c:chart r:id`; `part` is the resolved chart part.
    Chart {
        rid: String,
        part: Option<String>,
    },
    /// SmartArt, OLE, anything else. `uri` is `a:graphicData/@uri`.
    Other {
        uri: String,
    },
}

/// `p:grpSp`
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub base: ShapeBase,
    pub children: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Sp(Sp),
    Pic(Pic),
    Cxn(Cxn),
    Frame(GraphicFrame),
    Group(Group),
    /// Element the engine does not model (`mc:AlternateContent`, `p:contentPart`, ...): left untouched.
    Unknown {
        name: String,
        span: Span,
    },
}

impl Shape {
    pub fn base(&self) -> Option<&ShapeBase> {
        match self {
            Shape::Sp(s) => Some(&s.base),
            Shape::Pic(s) => Some(&s.base),
            Shape::Cxn(s) => Some(&s.base),
            Shape::Frame(s) => Some(&s.base),
            Shape::Group(s) => Some(&s.base),
            Shape::Unknown { .. } => None,
        }
    }

    pub fn base_mut(&mut self) -> Option<&mut ShapeBase> {
        match self {
            Shape::Sp(s) => Some(&mut s.base),
            Shape::Pic(s) => Some(&mut s.base),
            Shape::Cxn(s) => Some(&mut s.base),
            Shape::Frame(s) => Some(&mut s.base),
            Shape::Group(s) => Some(&mut s.base),
            Shape::Unknown { .. } => None,
        }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    /// `Vec<Shape>` holds every shape inline: keep the enum small.
    #[test]
    fn shape_enum_stays_small() {
        assert!(
            std::mem::size_of::<Shape>() < 600,
            "{}",
            std::mem::size_of::<Shape>()
        );
    }
}
