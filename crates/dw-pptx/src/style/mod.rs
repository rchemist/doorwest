//! Inheritance helpers: placeholder pairing (slide → layout → master), inherited geometry,
//! effective color map, and the paragraph-property chain for text.
use crate::model::deck::{Layout, Master, TextStyles};
use crate::model::shape::{Geometry, Placeholder, Shape, ShapeBase, Xfrm};
use crate::model::text::{ListStyle, ParaProps};
use crate::model::theme::ColorMap;

/// Placeholder kinds that share one inheritance line.
pub fn norm_kind(ph: &Placeholder) -> &str {
    match ph.kind.as_deref() {
        Some("ctrTitle") | Some("title") => "title",
        None | Some("body") | Some("subTitle") | Some("obj") => "body",
        Some(k) => k,
    }
}

fn find_ph<'a>(shapes: &'a [Shape], ph: &Placeholder) -> Option<&'a Shape> {
    let cands: Vec<(&Shape, &Placeholder)> = shapes
        .iter()
        .filter_map(|s| s.base().and_then(|b| b.ph.as_ref()).map(|p| (s, p)))
        .collect();
    let kind = norm_kind(ph);
    if let Some(idx) = ph.idx {
        if let Some((s, _)) = cands
            .iter()
            .find(|(_, p)| p.idx == Some(idx) && norm_kind(p) == kind)
        {
            return Some(s);
        }
    }
    if let Some((s, _)) = cands.iter().find(|(_, p)| {
        norm_kind(p) == kind && (ph.idx.is_none() || p.idx.is_none() || kind != "body")
    }) {
        return Some(s);
    }
    if let Some(idx) = ph.idx {
        if let Some((s, _)) = cands.iter().find(|(_, p)| p.idx == Some(idx)) {
            return Some(s);
        }
    }
    None
}

/// The layout and master shapes a slide placeholder inherits from.
#[derive(Default)]
pub struct Inherited<'a> {
    pub layout: Option<&'a Shape>,
    pub master: Option<&'a Shape>,
}

pub fn inherited<'a>(
    ph: &Placeholder,
    layout: Option<&'a Layout>,
    master: Option<&'a Master>,
) -> Inherited<'a> {
    let l = layout.and_then(|l| find_ph(&l.common.shapes, ph));
    let m_ph = l
        .and_then(|s| s.base())
        .and_then(|b| b.ph.clone())
        .unwrap_or_else(|| ph.clone());
    let m = master.and_then(|m| find_ph(&m.common.shapes, &m_ph));
    Inherited {
        layout: l,
        master: m,
    }
}

fn shape_xfrm(s: &Shape) -> Option<Xfrm> {
    s.base().and_then(|b| b.props.xfrm)
}

/// Position and size: the shape's own, else the layout's, else the master's.
pub fn effective_xfrm(base: &ShapeBase, inh: &Inherited) -> Option<Xfrm> {
    base.props
        .xfrm
        .or_else(|| inh.layout.and_then(shape_xfrm))
        .or_else(|| inh.master.and_then(shape_xfrm))
}

/// Geometry: the shape's own, else inherited.
pub fn effective_geometry(base: &ShapeBase, inh: &Inherited) -> Option<Geometry> {
    let g = |s: &Shape| s.base().and_then(|b| b.props.geometry.clone());
    base.props
        .geometry
        .clone()
        .or_else(|| inh.layout.and_then(g))
        .or_else(|| inh.master.and_then(g))
}

/// Color map in force: slide override, else layout override, else the master's.
pub fn effective_color_map(
    slide: Option<&ColorMap>,
    layout: Option<&ColorMap>,
    master: &ColorMap,
) -> ColorMap {
    slide.or(layout).unwrap_or(master).clone()
}

/// Which master `txStyles` list a shape's text starts from.
pub fn master_text_style<'a>(ph: Option<&Placeholder>, ts: &'a TextStyles) -> &'a ListStyle {
    match ph.map(norm_kind) {
        Some("title") => &ts.title,
        Some("body") => &ts.body,
        _ => &ts.other,
    }
}

/// Fill the gaps of `top` from `lower` (first value set wins), for paragraph properties.
pub fn merge_para_props(top: &ParaProps, lower: &ParaProps) -> ParaProps {
    macro_rules! pick {
        ($f:ident) => {
            top.$f.clone().or_else(|| lower.$f.clone())
        };
    }
    ParaProps {
        lvl: pick!(lvl),
        algn: pick!(algn),
        mar_l: pick!(mar_l),
        mar_r: pick!(mar_r),
        indent: pick!(indent),
        rtl: pick!(rtl),
        ea_ln_brk: pick!(ea_ln_brk),
        latin_ln_brk: pick!(latin_ln_brk),
        hanging_punct: pick!(hanging_punct),
        font_algn: pick!(font_algn),
        def_tab_sz: pick!(def_tab_sz),
        ln_spc: pick!(ln_spc),
        spc_bef: pick!(spc_bef),
        spc_aft: pick!(spc_aft),
        bu_clr: pick!(bu_clr),
        bu_sz_pct: pick!(bu_sz_pct),
        bu_font: pick!(bu_font),
        bullet: pick!(bullet),
        tabs: if top.tabs.is_empty() {
            lower.tabs.clone()
        } else {
            top.tabs.clone()
        },
        def_rpr: match (&top.def_rpr, &lower.def_rpr) {
            (Some(a), Some(b)) => Some(merge_run_props(a, b)),
            (Some(a), None) => Some(a.clone()),
            (None, b) => b.clone(),
        },
    }
}

pub fn merge_run_props(
    top: &crate::model::text::RunProps,
    lower: &crate::model::text::RunProps,
) -> crate::model::text::RunProps {
    macro_rules! pick {
        ($f:ident) => {
            top.$f.clone().or_else(|| lower.$f.clone())
        };
    }
    crate::model::text::RunProps {
        lang: pick!(lang),
        sz: pick!(sz),
        b: pick!(b),
        i: pick!(i),
        u: pick!(u),
        strike: pick!(strike),
        spc: pick!(spc),
        kern: pick!(kern),
        baseline: pick!(baseline),
        cap: pick!(cap),
        fill: pick!(fill),
        highlight: pick!(highlight),
        latin: pick!(latin),
        ea: pick!(ea),
        cs: pick!(cs),
        sym: pick!(sym),
        outline_w: pick!(outline_w),
    }
}

/// Paragraph properties for one level, from the most specific list style to the least:
/// `levels` is ordered shape → layout → master placeholder → master txStyles → defaultTextStyle.
pub fn resolve_level(levels: &[&ListStyle], lvl: usize) -> ParaProps {
    let mut out = ParaProps::default();
    for ls in levels {
        if let Some(p) = ls.levels.get(lvl).and_then(|p| p.as_deref()) {
            out = merge_para_props(&out, p);
        }
        if let Some(d) = &ls.def {
            out = merge_para_props(&out, d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_share_a_line() {
        let t = |k: Option<&str>| Placeholder {
            kind: k.map(String::from),
            ..Default::default()
        };
        assert_eq!(norm_kind(&t(Some("ctrTitle"))), "title");
        assert_eq!(norm_kind(&t(Some("subTitle"))), "body");
        assert_eq!(norm_kind(&t(None)), "body");
        assert_eq!(norm_kind(&t(Some("sldNum"))), "sldNum");
    }
}
