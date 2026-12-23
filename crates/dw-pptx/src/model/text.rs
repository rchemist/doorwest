//! Text bodies (`p:txBody` / `a:txBody`): body properties, list styles, paragraphs, runs.
use crate::color::Color;
use crate::model::fill::Fill;
use crate::model::shape::Span;

/// `a:bodyPr` attributes; `None` = not set here (inherit).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyPr {
    pub l_ins: Option<i64>,
    pub t_ins: Option<i64>,
    pub r_ins: Option<i64>,
    pub b_ins: Option<i64>,
    /// `t|ctr|b|just|dist`
    pub anchor: Option<String>,
    pub anchor_ctr: Option<bool>,
    /// `square|none`
    pub wrap: Option<String>,
    /// `horz|vert|vert270|wordArtVert|eaVert|mongolianVert|wordArtVertRtl`
    pub vert: Option<String>,
    pub rot: Option<i64>,
    pub rtl_col: Option<bool>,
    pub num_col: Option<u32>,
    pub spc_col: Option<i64>,
    pub autofit: Option<Autofit>,
    /// `a:prstTxWarp prst`
    pub warp: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Autofit {
    None,
    /// `a:normAutofit`: `fontScale` and `lnSpcReduction` in 1/1000 %, as stored (defaults 100000 / 0).
    Normal {
        font_scale: Option<i64>,
        ln_spc_reduction: Option<i64>,
    },
    Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Spacing {
    /// `a:spcPct` 1/1000 %
    Pct(i64),
    /// `a:spcPts` 1/100 pt
    Pts(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Bullet {
    None,
    Char(String),
    AutoNum {
        kind: String,
        start_at: Option<i64>,
    },
    /// Picture bullet: relationship id and resolved part.
    Blip {
        embed: String,
        part: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabStop {
    pub pos: i64,
    pub algn: String,
}

/// `a:pPr` (and the `a:lvlNpPr` of list styles). `None` = inherit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParaProps {
    pub lvl: Option<u32>,
    pub algn: Option<String>,
    pub mar_l: Option<i64>,
    pub mar_r: Option<i64>,
    pub indent: Option<i64>,
    pub rtl: Option<bool>,
    pub ea_ln_brk: Option<bool>,
    pub latin_ln_brk: Option<bool>,
    pub hanging_punct: Option<bool>,
    pub font_algn: Option<String>,
    pub def_tab_sz: Option<i64>,
    pub ln_spc: Option<Spacing>,
    pub spc_bef: Option<Spacing>,
    pub spc_aft: Option<Spacing>,
    pub bu_clr: Option<Color>,
    /// `a:buSzPct` 1/1000 %
    pub bu_sz_pct: Option<i64>,
    pub bu_font: Option<String>,
    pub bullet: Option<Bullet>,
    pub tabs: Vec<TabStop>,
    /// `a:defRPr`
    pub def_rpr: Option<RunProps>,
}

/// `a:rPr` / `a:defRPr` / `a:endParaRPr`. `None` = inherit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunProps {
    pub lang: Option<String>,
    /// 1/100 pt
    pub sz: Option<i64>,
    pub b: Option<bool>,
    pub i: Option<bool>,
    /// `none|sng|dbl|...`
    pub u: Option<String>,
    /// `noStrike|sngStrike|dblStrike`
    pub strike: Option<String>,
    /// 1/100 pt
    pub spc: Option<i64>,
    pub kern: Option<i64>,
    /// 1/1000 %
    pub baseline: Option<i64>,
    pub cap: Option<String>,
    pub fill: Option<Fill>,
    pub highlight: Option<Color>,
    pub latin: Option<String>,
    pub ea: Option<String>,
    pub cs: Option<String>,
    pub sym: Option<String>,
    /// `a:ln` width on the glyph outline (EMU) when present.
    pub outline_w: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunKind {
    /// `a:r`
    Text,
    /// `a:fld`
    Field { kind: String },
    /// `a:br`
    Break,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub kind: RunKind,
    /// Text of `a:t` (unescaped); empty for breaks.
    pub text: String,
    pub props: Option<RunProps>,
    pub span: Span,
    /// Byte range of the `a:t` element when present.
    pub t_span: Option<Span>,
    /// Byte range of the run's `a:rPr` element when present.
    pub props_span: Option<Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub props: Option<ParaProps>,
    pub runs: Vec<Run>,
    pub end_props: Option<RunProps>,
    /// Paragraph holds something the engine must not rewrite (field, math, unknown inline element).
    pub locked: bool,
    pub span: Span,
    /// Between `<a:p>` and `</a:p>` (empty for `<a:p/>`).
    pub inner: Span,
    /// Byte range of `a:pPr` / `a:endParaRPr` when present.
    pub props_span: Option<Span>,
    pub end_props_span: Option<Span>,
}

impl Paragraph {
    /// Plain text: runs joined, `a:br` as `\n`, field cached text included.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for r in &self.runs {
            match r.kind {
                RunKind::Break => s.push('\n'),
                _ => s.push_str(&r.text),
            }
        }
        s
    }
}

/// `a:lstStyle`: level 1..9 paragraph properties plus `a:defPPr`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListStyle {
    pub def: Option<ParaProps>,
    pub levels: [Option<Box<ParaProps>>; 9],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBody {
    pub body_pr: BodyPr,
    pub list_style: ListStyle,
    pub paragraphs: Vec<Paragraph>,
    pub span: Span,
}
