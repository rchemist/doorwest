//! Style inheritance for text: run `rPr` → paragraph `defRPr` → the shape's
//! `lstStyle` → placeholder `lstStyle` in the layout, then the master → master `txStyles` →
//! `defaultTextStyle` → theme fonts. `bodyPr` merges in the same order.
use crate::color::{Color, ColorBase, ColorContext, Rgba, SchemeColor};
use crate::model::fill::Fill;
use crate::model::text::{
    Autofit, BodyPr, Bullet, ListStyle, ParaProps, RunProps, Spacing, TextBody,
};
use crate::model::theme::{ColorMap, Theme};
use crate::style::{merge_para_props, merge_run_props, resolve_level};

pub const EMU_PER_PX: f64 = 9525.0;

pub fn emu_px(v: i64) -> f64 {
    v as f64 / EMU_PER_PX
}

/// Everything outside the text body that decides how its text looks.
pub struct TextEnv<'a> {
    pub theme: &'a Theme,
    pub color_map: &'a ColorMap,
    /// List styles after the body's own, most specific first: layout placeholder, master
    /// placeholder, master `txStyles` list, `defaultTextStyle`.
    pub inherited: Vec<&'a ListStyle>,
    /// `bodyPr` of the layout and master placeholders, most specific first.
    pub inherited_body: Vec<&'a BodyPr>,
    /// `p:style/a:fontRef` color of the shape (text color when nothing else says).
    pub font_ref_color: Option<Color>,
    /// For `slidenum` fields.
    pub slide_number: Option<u32>,
}

impl<'a> TextEnv<'a> {
    pub fn plain(theme: &'a Theme, color_map: &'a ColorMap) -> Self {
        TextEnv {
            theme,
            color_map,
            inherited: Vec::new(),
            inherited_body: Vec::new(),
            font_ref_color: None,
            slide_number: None,
        }
    }

    pub fn rgba(&self, c: &Color) -> Rgba {
        c.resolve(&ColorContext {
            theme: self.theme,
            map: self.color_map,
            ph_color: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vert {
    Horz,
    /// Whole body rotated 90° clockwise (`vert`, `mongolianVert`).
    Rot90,
    Rot270,
    /// CJK upright, other text rotated (`eaVert`).
    EaVert,
    /// Every character upright, columns left to right (`wordArtVert`).
    Stacked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BodyStyle {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
    pub anchor: Anchor,
    pub anchor_ctr: bool,
    pub wrap: bool,
    pub vert: Vert,
    pub autofit: Autofit,
}

pub fn body_style(env: &TextEnv, own: &BodyPr) -> BodyStyle {
    let chain: Vec<&BodyPr> = std::iter::once(own)
        .chain(env.inherited_body.iter().copied())
        .collect();
    macro_rules! pick {
        ($f:ident) => {
            chain.iter().find_map(|b| b.$f.clone())
        };
    }
    BodyStyle {
        l: emu_px(pick!(l_ins).unwrap_or(91440)),
        t: emu_px(pick!(t_ins).unwrap_or(45720)),
        r: emu_px(pick!(r_ins).unwrap_or(91440)),
        b: emu_px(pick!(b_ins).unwrap_or(45720)),
        anchor: match pick!(anchor).as_deref() {
            Some("ctr") => Anchor::Center,
            Some("b") => Anchor::Bottom,
            _ => Anchor::Top,
        },
        anchor_ctr: pick!(anchor_ctr).unwrap_or(false),
        wrap: pick!(wrap).as_deref() != Some("none"),
        vert: match pick!(vert).as_deref() {
            Some("vert") | Some("mongolianVert") => Vert::Rot90,
            Some("vert270") => Vert::Rot270,
            Some("eaVert") => Vert::EaVert,
            Some("wordArtVert") | Some("wordArtVertRtl") => Vert::Stacked,
            _ => Vert::Horz,
        },
        autofit: pick!(autofit).unwrap_or(Autofit::None),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algn {
    Left,
    Center,
    Right,
    Justify,
    Distribute,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineSpacing {
    /// Multiple of the natural line height.
    Pct(f64),
    /// Exact line height, px.
    Exact(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParaStyle {
    pub lvl: usize,
    pub algn: Algn,
    pub mar_l: f64,
    pub mar_r: f64,
    pub indent: f64,
    pub rtl: bool,
    pub ea_ln_brk: bool,
    pub latin_ln_brk: bool,
    pub hanging_punct: bool,
    pub def_tab: f64,
    pub ln_spc: LineSpacing,
    /// Space before / after in px; percentages resolve against the first run's size.
    pub spc_bef: LineSpacing,
    pub spc_aft: LineSpacing,
    pub bullet: Bullet,
    pub bu_clr: Option<Color>,
    pub bu_sz_pct: Option<i64>,
    pub bu_font: Option<String>,
    /// Tab stops `(position px, align)`; align `l|ctr|r|dec`.
    pub tabs: Vec<(f64, String)>,
    pub def_rpr: RunProps,
}

fn spacing(s: &Option<Spacing>, default: LineSpacing) -> LineSpacing {
    match s {
        Some(Spacing::Pct(v)) => LineSpacing::Pct(*v as f64 / 100000.0),
        // 1/100 pt → px
        Some(Spacing::Pts(v)) => LineSpacing::Exact(*v as f64 / 100.0 * 96.0 / 72.0),
        None => default,
    }
}

/// Resolved paragraph properties: the paragraph's own `pPr` over the list-style chain.
pub fn para_style(env: &TextEnv, body: &TextBody, own: Option<&ParaProps>) -> ParaStyle {
    let lvl = own.and_then(|p| p.lvl).unwrap_or(0).min(8) as usize;
    let mut chain: Vec<&ListStyle> = Vec::with_capacity(env.inherited.len() + 1);
    chain.push(&body.list_style);
    chain.extend(env.inherited.iter().copied());
    let base = resolve_level(&chain, lvl);
    let p = match own {
        Some(o) => merge_para_props(o, &base),
        None => base,
    };
    ParaStyle {
        lvl,
        algn: match p.algn.as_deref() {
            Some("ctr") => Algn::Center,
            Some("r") => Algn::Right,
            Some("just") | Some("justLow") | Some("thaiDist") => Algn::Justify,
            Some("dist") => Algn::Distribute,
            _ => Algn::Left,
        },
        mar_l: emu_px(p.mar_l.unwrap_or(0)),
        mar_r: emu_px(p.mar_r.unwrap_or(0)),
        indent: emu_px(p.indent.unwrap_or(0)),
        rtl: p.rtl.unwrap_or(false),
        ea_ln_brk: p.ea_ln_brk.unwrap_or(true),
        latin_ln_brk: p.latin_ln_brk.unwrap_or(false),
        hanging_punct: p.hanging_punct.unwrap_or(false),
        def_tab: emu_px(p.def_tab_sz.unwrap_or(914400)),
        ln_spc: spacing(&p.ln_spc, LineSpacing::Pct(1.0)),
        spc_bef: spacing(&p.spc_bef, LineSpacing::Exact(0.0)),
        spc_aft: spacing(&p.spc_aft, LineSpacing::Exact(0.0)),
        bullet: p.bullet.clone().unwrap_or(Bullet::None),
        bu_clr: p.bu_clr.clone(),
        bu_sz_pct: p.bu_sz_pct,
        bu_font: p.bu_font.clone(),
        tabs: p
            .tabs
            .iter()
            .map(|t| (emu_px(t.pos), t.algn.clone()))
            .collect(),
        def_rpr: p.def_rpr.clone().unwrap_or_default(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caps {
    None,
    All,
    Small,
}

/// A run's properties with every inheritance level applied and defaults filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct RunStyle {
    /// Points, before autofit scaling.
    pub size_pt: f64,
    pub bold: bool,
    pub italic: bool,
    /// `sng|dbl|heavy|...`; `None` = no underline.
    pub underline: Option<String>,
    pub strike: Option<String>,
    /// Extra advance per character, px.
    pub spc_px: f64,
    pub kerning: bool,
    /// 1/1000 % of the size the baseline moves up (negative = down).
    pub baseline: i64,
    pub caps: Caps,
    pub color: Rgba,
    pub highlight: Option<Rgba>,
    pub latin: Option<String>,
    pub ea: Option<String>,
    pub cs: Option<String>,
    pub lang: String,
    /// Glyph outline width, px.
    pub outline_px: Option<f64>,
}

fn fill_color(env: &TextEnv, f: &Fill) -> Option<Rgba> {
    match f {
        Fill::Solid(c) => Some(env.rgba(c)),
        Fill::Gradient { stops, .. } => stops.first().map(|s| env.rgba(&s.color)),
        Fill::Pattern { fg, .. } => Some(env.rgba(fg)),
        Fill::None => Some(Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        }),
        _ => None,
    }
}

pub fn run_style(env: &TextEnv, para: &ParaStyle, own: Option<&RunProps>) -> RunStyle {
    let p = match own {
        Some(o) => merge_run_props(o, &para.def_rpr),
        None => para.def_rpr.clone(),
    };
    let default_color = || {
        env.font_ref_color
            .as_ref()
            .map(|c| env.rgba(c))
            .unwrap_or_else(|| {
                env.rgba(&Color {
                    base: ColorBase::Scheme(SchemeColor::Tx1),
                    transforms: vec![],
                })
            })
    };
    let size_pt = p.sz.map(|v| v as f64 / 100.0).unwrap_or(18.0);
    RunStyle {
        size_pt,
        bold: p.b.unwrap_or(false),
        italic: p.i.unwrap_or(false),
        underline: p.u.clone().filter(|u| u != "none"),
        strike: p.strike.clone().filter(|s| s != "noStrike"),
        spc_px: p.spc.map(|v| v as f64 / 100.0 * 96.0 / 72.0).unwrap_or(0.0),
        kerning: p
            .kern
            .map(|k| k > 0 && size_pt >= k as f64 / 100.0)
            .unwrap_or(false),
        baseline: p.baseline.unwrap_or(0),
        caps: match p.cap.as_deref() {
            Some("all") => Caps::All,
            Some("small") => Caps::Small,
            _ => Caps::None,
        },
        color: p
            .fill
            .as_ref()
            .and_then(|f| fill_color(env, f))
            .unwrap_or_else(default_color),
        highlight: p.highlight.as_ref().map(|c| env.rgba(c)),
        latin: p.latin.clone(),
        ea: p.ea.clone(),
        cs: p.cs.clone(),
        lang: p.lang.clone().unwrap_or_else(|| "ko-KR".to_string()),
        outline_px: p.outline_w.map(emu_px),
    }
}
