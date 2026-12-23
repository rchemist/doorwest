//! XML → model. Reads only what the engine models; everything else is skipped without
//! being touched (saving never re-serializes this data).
use crate::color::{Color, ColorBase, ColorTransform as T, SchemeColor};
use crate::model::deck::*;
use crate::model::fill::*;
use crate::model::shape::*;
use crate::model::table::*;
use crate::model::text::*;
use crate::model::theme::*;
use crate::opc::{self, Rels};
use crate::xml::Elem;

pub const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const NS_C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The part being parsed and its relationships.
pub struct Ctx<'a> {
    pub part: &'a str,
    pub rels: &'a Rels,
}

impl Ctx<'_> {
    pub fn target(&self, rid: &str) -> Option<String> {
        let r = self.rels.by_id(rid)?;
        if r.external {
            return None;
        }
        Some(opc::resolve(self.part, &r.target))
    }
}

fn num(e: &Elem, name: &str) -> Option<i64> {
    e.attr(name).and_then(|v| v.trim().parse::<i64>().ok())
}

fn flag(e: &Elem, name: &str) -> Option<bool> {
    e.attr(name).map(|v| matches!(v, "1" | "true" | "on"))
}

fn span(e: &Elem) -> Span {
    e.span
}

// ── colors ────────────────────────────────────────────────────────────────

pub fn is_color_elem(e: &Elem) -> bool {
    e.ns == NS_A
        && matches!(
            e.local.as_str(),
            "srgbClr" | "scrgbClr" | "hslClr" | "sysClr" | "prstClr" | "schemeClr"
        )
}

fn hex3(s: &str) -> Option<(u8, u8, u8)> {
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// Parse a color element itself (`a:srgbClr` ...).
pub fn color_elem(e: &Elem) -> Option<Color> {
    let val = e.attr("val").unwrap_or("");
    let base = match e.local.as_str() {
        "srgbClr" => {
            let (r, g, b) = hex3(val)?;
            ColorBase::Srgb(r, g, b)
        }
        "scrgbClr" => ColorBase::ScRgb(num(e, "r")?, num(e, "g")?, num(e, "b")?),
        "hslClr" => ColorBase::Hsl {
            hue: num(e, "hue")?,
            sat: num(e, "sat")?,
            lum: num(e, "lum")?,
        },
        "sysClr" => ColorBase::Sys {
            name: val.to_string(),
            last: e.attr("lastClr").and_then(hex3),
        },
        "prstClr" => ColorBase::Prst(val.to_string()),
        "schemeClr" => ColorBase::Scheme(SchemeColor::parse(val)?),
        _ => return None,
    };
    let mut transforms = Vec::new();
    for t in e.elems().filter(|t| t.ns == NS_A) {
        let v = num(t, "val").unwrap_or(0);
        transforms.push(match t.local.as_str() {
            "tint" => T::Tint(v),
            "shade" => T::Shade(v),
            "comp" => T::Comp,
            "inv" => T::Inv,
            "gray" => T::Gray,
            "alpha" => T::Alpha(v),
            "alphaOff" => T::AlphaOff(v),
            "alphaMod" => T::AlphaMod(v),
            "hue" => T::Hue(v),
            "hueOff" => T::HueOff(v),
            "hueMod" => T::HueMod(v),
            "sat" => T::Sat(v),
            "satOff" => T::SatOff(v),
            "satMod" => T::SatMod(v),
            "lum" => T::Lum(v),
            "lumOff" => T::LumOff(v),
            "lumMod" => T::LumMod(v),
            "red" => T::Red(v),
            "redOff" => T::RedOff(v),
            "redMod" => T::RedMod(v),
            "green" => T::Green(v),
            "greenOff" => T::GreenOff(v),
            "greenMod" => T::GreenMod(v),
            "blue" => T::Blue(v),
            "blueOff" => T::BlueOff(v),
            "blueMod" => T::BlueMod(v),
            "gamma" => T::Gamma,
            "invGamma" => T::InvGamma,
            _ => continue,
        });
    }
    Some(Color { base, transforms })
}

/// First color child of `parent`.
pub fn color_child(parent: &Elem) -> Option<Color> {
    parent
        .elems()
        .filter(|c| is_color_elem(c))
        .find_map(color_elem)
}

// ── fills and lines ─────────────────────────────────────────────────────

fn rect_pct(e: &Elem) -> RectPct {
    RectPct {
        l: num(e, "l").unwrap_or(0),
        t: num(e, "t").unwrap_or(0),
        r: num(e, "r").unwrap_or(0),
        b: num(e, "b").unwrap_or(0),
    }
}

pub fn is_fill_elem(e: &Elem) -> bool {
    e.ns == NS_A
        && matches!(
            e.local.as_str(),
            "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
        )
        || e.ns == NS_P && e.local == "blipFill"
}

pub fn fill_elem(e: &Elem, cx: &Ctx) -> Option<Fill> {
    Some(match e.local.as_str() {
        "noFill" => Fill::None,
        "grpFill" => Fill::Group,
        "solidFill" => Fill::Solid(color_child(e)?),
        "gradFill" => {
            let mut stops = Vec::new();
            if let Some(gs) = e.child(NS_A, "gsLst") {
                for s in gs.elems().filter(|s| s.is(NS_A, "gs")) {
                    if let Some(color) = color_child(s) {
                        stops.push(GradStop {
                            pos: num(s, "pos").unwrap_or(0),
                            color,
                        });
                    }
                }
            }
            let kind = if let Some(l) = e.child(NS_A, "lin") {
                Some(GradKind::Linear {
                    ang: num(l, "ang").unwrap_or(0),
                    scaled: flag(l, "scaled").unwrap_or(false),
                })
            } else {
                e.child(NS_A, "path").map(|p| GradKind::Path {
                    path: p.attr("path").unwrap_or("circle").to_string(),
                    fill_to: p
                        .child(NS_A, "fillToRect")
                        .map(rect_pct)
                        .unwrap_or_default(),
                })
            };
            Fill::Gradient {
                stops,
                kind,
                rot_with_shape: flag(e, "rotWithShape").unwrap_or(false),
            }
        }
        "pattFill" => Fill::Pattern {
            prst: e.attr("prst").unwrap_or("").to_string(),
            fg: e
                .child(NS_A, "fgClr")
                .and_then(color_child)
                .unwrap_or(Color::srgb(0, 0, 0)),
            bg: e
                .child(NS_A, "bgClr")
                .and_then(color_child)
                .unwrap_or(Color::srgb(255, 255, 255)),
        },
        "blipFill" => Fill::Blip(blip_fill(e, cx)?),
        _ => return None,
    })
}

pub fn blip_fill(e: &Elem, cx: &Ctx) -> Option<Blip> {
    let b = e.child(NS_A, "blip")?;
    let embed = b.attr_ns(NS_R, "embed").unwrap_or("").to_string();
    let part = if embed.is_empty() {
        None
    } else {
        cx.target(&embed)
    };
    let mode = if let Some(t) = e.child(NS_A, "tile") {
        BlipMode::Tile(Tile {
            tx: num(t, "tx").unwrap_or(0),
            ty: num(t, "ty").unwrap_or(0),
            sx: num(t, "sx").unwrap_or(100000),
            sy: num(t, "sy").unwrap_or(100000),
            flip: t.attr("flip").unwrap_or("none").to_string(),
            algn: t.attr("algn").unwrap_or("tl").to_string(),
        })
    } else {
        BlipMode::Stretch(
            e.child(NS_A, "stretch")
                .and_then(|s| s.child(NS_A, "fillRect"))
                .map(rect_pct),
        )
    };
    Some(Blip {
        embed,
        part,
        alpha_mod_fix: b
            .child(NS_A, "alphaModFix")
            .map(|a| num(a, "amt").unwrap_or(100000)),
        src_rect: e.child(NS_A, "srcRect").map(rect_pct),
        mode,
        rot_with_shape: flag(e, "rotWithShape").unwrap_or(false),
    })
}

/// First fill child of `parent`, parsed.
pub fn fill_child(parent: &Elem, cx: &Ctx) -> Option<Fill> {
    parent
        .elems()
        .find(|c| is_fill_elem(c))
        .and_then(|c| fill_elem(c, cx))
}

fn line_end(e: &Elem) -> LineEnd {
    LineEnd {
        kind: e.attr("type").unwrap_or("none").to_string(),
        w: e.attr("w").unwrap_or("med").to_string(),
        len: e.attr("len").unwrap_or("med").to_string(),
    }
}

pub fn line(e: &Elem, cx: &Ctx) -> Line {
    let mut l = Line {
        w: num(e, "w"),
        cap: e.attr("cap").map(str::to_string),
        cmpd: e.attr("cmpd").map(str::to_string),
        fill: fill_child(e, cx),
        ..Default::default()
    };
    if let Some(d) = e.child(NS_A, "prstDash") {
        l.dash = Some(Dash::Preset(d.attr("val").unwrap_or("solid").to_string()));
    } else if let Some(d) = e.child(NS_A, "custDash") {
        l.dash = Some(Dash::Custom(
            d.elems()
                .filter(|x| x.is(NS_A, "ds"))
                .map(|x| (num(x, "d").unwrap_or(0), num(x, "sp").unwrap_or(0)))
                .collect(),
        ));
    }
    if e.child(NS_A, "round").is_some() {
        l.join = Some(LineJoin::Round);
    } else if e.child(NS_A, "bevel").is_some() {
        l.join = Some(LineJoin::Bevel);
    } else if let Some(m) = e.child(NS_A, "miter") {
        l.join = Some(LineJoin::Miter(num(m, "lim")));
    }
    l.head_end = e.child(NS_A, "headEnd").map(line_end);
    l.tail_end = e.child(NS_A, "tailEnd").map(line_end);
    l
}

// ── geometry ────────────────────────────────────────────────────────────

pub fn xfrm(e: &Elem) -> Xfrm {
    let mut x = Xfrm {
        rot: num(e, "rot").unwrap_or(0),
        flip_h: flag(e, "flipH").unwrap_or(false),
        flip_v: flag(e, "flipV").unwrap_or(false),
        ..Default::default()
    };
    for c in e.elems().filter(|c| c.ns == NS_A) {
        match c.local.as_str() {
            "off" => {
                x.off_x = num(c, "x").unwrap_or(0);
                x.off_y = num(c, "y").unwrap_or(0);
            }
            "ext" => {
                x.ext_cx = num(c, "cx").unwrap_or(0);
                x.ext_cy = num(c, "cy").unwrap_or(0);
            }
            "chOff" => {
                x.ch_off_x = num(c, "x").unwrap_or(0);
                x.ch_off_y = num(c, "y").unwrap_or(0);
            }
            "chExt" => {
                x.ch_ext_cx = num(c, "cx").unwrap_or(0);
                x.ch_ext_cy = num(c, "cy").unwrap_or(0);
            }
            _ => {}
        }
    }
    x
}

fn guides(e: &Elem) -> Vec<Guide> {
    e.elems()
        .filter(|g| g.is(NS_A, "gd"))
        .map(|g| Guide {
            name: g.attr("name").unwrap_or("").to_string(),
            fmla: g.attr("fmla").unwrap_or("").to_string(),
        })
        .collect()
}

fn path_pt(e: &Elem) -> Option<PathPt> {
    let p = e.child(NS_A, "pt")?;
    Some(PathPt {
        x: p.attr("x")?.to_string(),
        y: p.attr("y")?.to_string(),
    })
}

fn pts(e: &Elem) -> Vec<PathPt> {
    e.elems()
        .filter(|p| p.is(NS_A, "pt"))
        .filter_map(|p| {
            Some(PathPt {
                x: p.attr("x")?.to_string(),
                y: p.attr("y")?.to_string(),
            })
        })
        .collect()
}

fn cust_geom(e: &Elem) -> CustGeom {
    let mut g = CustGeom::default();
    if let Some(a) = e.child(NS_A, "avLst") {
        g.av_lst = guides(a);
    }
    if let Some(a) = e.child(NS_A, "gdLst") {
        g.gd_lst = guides(a);
    }
    if let Some(pl) = e.child(NS_A, "pathLst") {
        for p in pl.elems().filter(|p| p.is(NS_A, "path")) {
            let mut cmds = Vec::new();
            for c in p.elems().filter(|c| c.ns == NS_A) {
                match c.local.as_str() {
                    "moveTo" => {
                        if let Some(pt) = path_pt(c) {
                            cmds.push(PathCmd::MoveTo(pt));
                        }
                    }
                    "lnTo" => {
                        if let Some(pt) = path_pt(c) {
                            cmds.push(PathCmd::LineTo(pt));
                        }
                    }
                    "arcTo" => cmds.push(PathCmd::ArcTo {
                        w_r: c.attr("wR").unwrap_or("0").to_string(),
                        h_r: c.attr("hR").unwrap_or("0").to_string(),
                        st_ang: c.attr("stAng").unwrap_or("0").to_string(),
                        sw_ang: c.attr("swAng").unwrap_or("0").to_string(),
                    }),
                    "quadBezTo" => {
                        let v = pts(c);
                        if v.len() == 2 {
                            let mut it = v.into_iter();
                            cmds.push(PathCmd::QuadBezTo(it.next().unwrap(), it.next().unwrap()));
                        }
                    }
                    "cubicBezTo" => {
                        let v = pts(c);
                        if v.len() == 3 {
                            let mut it = v.into_iter();
                            cmds.push(PathCmd::CubicBezTo(
                                it.next().unwrap(),
                                it.next().unwrap(),
                                it.next().unwrap(),
                            ));
                        }
                    }
                    "close" => cmds.push(PathCmd::Close),
                    _ => {}
                }
            }
            g.paths.push(GeomPath {
                w: num(p, "w").unwrap_or(0),
                h: num(p, "h").unwrap_or(0),
                fill: p.attr("fill").map(str::to_string),
                stroke: p
                    .attr("stroke")
                    .map(|v| !matches!(v, "0" | "false"))
                    .unwrap_or(true),
                extrusion_ok: p
                    .attr("extrusionOk")
                    .map(|v| !matches!(v, "0" | "false"))
                    .unwrap_or(true),
                cmds,
            });
        }
    }
    g
}

fn shape_props(sp_pr: &Elem, cx: &Ctx) -> ShapeProps {
    let mut p = ShapeProps::default();
    for c in sp_pr.elems() {
        if c.ns == NS_A {
            match c.local.as_str() {
                "xfrm" => p.xfrm = Some(xfrm(c)),
                "prstGeom" => {
                    p.geometry = Some(Geometry::Preset {
                        name: c.attr("prst").unwrap_or("rect").to_string(),
                        adjust: c.child(NS_A, "avLst").map(guides).unwrap_or_default(),
                    })
                }
                "custGeom" => p.geometry = Some(Geometry::Custom(cust_geom(c))),
                "ln" => p.line = Some(line(c, cx)),
                "effectLst" | "effectDag" | "scene3d" | "sp3d" => p.has_effects = true,
                _ if is_fill_elem(c) => p.fill = fill_elem(c, cx),
                _ => {}
            }
        }
    }
    p
}

// ── text ────────────────────────────────────────────────────────────────

fn spacing(e: &Elem) -> Option<Spacing> {
    if let Some(p) = e.child(NS_A, "spcPct") {
        return Some(Spacing::Pct(num(p, "val").unwrap_or(0)));
    }
    e.child(NS_A, "spcPts")
        .map(|p| Spacing::Pts(num(p, "val").unwrap_or(0)))
}

pub fn run_props(e: &Elem, cx: &Ctx) -> RunProps {
    let mut r = RunProps {
        lang: e.attr("lang").map(str::to_string),
        sz: num(e, "sz"),
        b: flag(e, "b"),
        i: flag(e, "i"),
        u: e.attr("u").map(str::to_string),
        strike: e.attr("strike").map(str::to_string),
        spc: num(e, "spc"),
        kern: num(e, "kern"),
        baseline: num(e, "baseline"),
        cap: e.attr("cap").map(str::to_string),
        ..Default::default()
    };
    for c in e.elems() {
        if c.ns != NS_A {
            continue;
        }
        match c.local.as_str() {
            "latin" => r.latin = c.attr("typeface").map(str::to_string),
            "ea" => r.ea = c.attr("typeface").map(str::to_string),
            "cs" => r.cs = c.attr("typeface").map(str::to_string),
            "sym" => r.sym = c.attr("typeface").map(str::to_string),
            "highlight" => r.highlight = color_child(c),
            "ln" => r.outline_w = Some(num(c, "w").unwrap_or(12700)),
            _ if is_fill_elem(c) => r.fill = fill_elem(c, cx),
            _ => {}
        }
    }
    r
}

pub fn para_props(e: &Elem, cx: &Ctx) -> ParaProps {
    let mut p = ParaProps {
        lvl: num(e, "lvl").map(|v| v as u32),
        algn: e.attr("algn").map(str::to_string),
        mar_l: num(e, "marL"),
        mar_r: num(e, "marR"),
        indent: num(e, "indent"),
        rtl: flag(e, "rtl"),
        ea_ln_brk: flag(e, "eaLnBrk"),
        latin_ln_brk: flag(e, "latinLnBrk"),
        hanging_punct: flag(e, "hangingPunct"),
        font_algn: e.attr("fontAlgn").map(str::to_string),
        def_tab_sz: num(e, "defTabSz"),
        ..Default::default()
    };
    for c in e.elems().filter(|c| c.ns == NS_A) {
        match c.local.as_str() {
            "lnSpc" => p.ln_spc = spacing(c),
            "spcBef" => p.spc_bef = spacing(c),
            "spcAft" => p.spc_aft = spacing(c),
            "buClr" => p.bu_clr = color_child(c),
            "buSzPct" => p.bu_sz_pct = num(c, "val"),
            "buFont" => p.bu_font = c.attr("typeface").map(str::to_string),
            "buNone" => p.bullet = Some(Bullet::None),
            "buChar" => p.bullet = Some(Bullet::Char(c.attr("char").unwrap_or("").to_string())),
            "buAutoNum" => {
                p.bullet = Some(Bullet::AutoNum {
                    kind: c.attr("type").unwrap_or("arabicPeriod").to_string(),
                    start_at: num(c, "startAt"),
                })
            }
            "buBlip" => {
                if let Some(b) = c.child(NS_A, "blip") {
                    let embed = b.attr_ns(NS_R, "embed").unwrap_or("").to_string();
                    let part = cx.target(&embed);
                    p.bullet = Some(Bullet::Blip { embed, part });
                }
            }
            "tabLst" => {
                p.tabs = c
                    .elems()
                    .filter(|t| t.is(NS_A, "tab"))
                    .map(|t| TabStop {
                        pos: num(t, "pos").unwrap_or(0),
                        algn: t.attr("algn").unwrap_or("l").to_string(),
                    })
                    .collect()
            }
            "defRPr" => p.def_rpr = Some(run_props(c, cx)),
            _ => {}
        }
    }
    p
}

pub fn list_style(e: &Elem, cx: &Ctx) -> ListStyle {
    let mut ls = ListStyle::default();
    for c in e.elems().filter(|c| c.ns == NS_A) {
        if c.local == "defPPr" {
            ls.def = Some(para_props(c, cx));
        } else if let Some(n) = c
            .local
            .strip_prefix("lvl")
            .and_then(|r| r.strip_suffix("pPr"))
        {
            if let Ok(i) = n.parse::<usize>() {
                if (1..=9).contains(&i) {
                    ls.levels[i - 1] = Some(Box::new(para_props(c, cx)));
                }
            }
        }
    }
    ls
}

fn body_pr(e: &Elem) -> BodyPr {
    let mut b = BodyPr {
        l_ins: num(e, "lIns"),
        t_ins: num(e, "tIns"),
        r_ins: num(e, "rIns"),
        b_ins: num(e, "bIns"),
        anchor: e.attr("anchor").map(str::to_string),
        anchor_ctr: flag(e, "anchorCtr"),
        wrap: e.attr("wrap").map(str::to_string),
        vert: e.attr("vert").map(str::to_string),
        rot: num(e, "rot"),
        rtl_col: flag(e, "rtlCol"),
        num_col: num(e, "numCol").map(|v| v as u32),
        spc_col: num(e, "spcCol"),
        autofit: None,
        warp: e
            .child(NS_A, "prstTxWarp")
            .and_then(|w| w.attr("prst"))
            .map(str::to_string),
    };
    if e.child(NS_A, "noAutofit").is_some() {
        b.autofit = Some(Autofit::None);
    } else if let Some(n) = e.child(NS_A, "normAutofit") {
        b.autofit = Some(Autofit::Normal {
            font_scale: num(n, "fontScale"),
            ln_spc_reduction: num(n, "lnSpcReduction"),
        });
    } else if e.child(NS_A, "spAutoFit").is_some() {
        b.autofit = Some(Autofit::Shape);
    }
    b
}

fn paragraph(p: &Elem, cx: &Ctx) -> Paragraph {
    let mut para = Paragraph {
        props: None,
        runs: Vec::new(),
        end_props: None,
        locked: false,
        span: span(p),
        inner: p.inner,
        props_span: None,
        end_props_span: None,
    };
    for c in p.elems() {
        if c.ns != NS_A {
            para.locked = true; // math, alternate content, extension elements inside a paragraph
            continue;
        }
        match c.local.as_str() {
            "pPr" => {
                para.props = Some(para_props(c, cx));
                para.props_span = Some(span(c));
            }
            "endParaRPr" => {
                para.end_props = Some(run_props(c, cx));
                para.end_props_span = Some(span(c));
            }
            "r" | "fld" | "br" => {
                let t = c.child(NS_A, "t");
                let rpr = c.child(NS_A, "rPr");
                let kind = match c.local.as_str() {
                    "r" => RunKind::Text,
                    "br" => RunKind::Break,
                    _ => {
                        para.locked = true;
                        RunKind::Field {
                            kind: c.attr("type").unwrap_or("").to_string(),
                        }
                    }
                };
                para.runs.push(Run {
                    kind,
                    text: t.map(|t| t.text()).unwrap_or_default(),
                    props: rpr.map(|r| run_props(r, cx)),
                    span: span(c),
                    t_span: t.map(span),
                    props_span: rpr.map(span),
                });
            }
            _ => para.locked = true,
        }
    }
    para
}

pub fn text_body(e: &Elem, cx: &Ctx) -> TextBody {
    TextBody {
        body_pr: e.child(NS_A, "bodyPr").map(body_pr).unwrap_or_default(),
        list_style: e
            .child(NS_A, "lstStyle")
            .map(|l| list_style(l, cx))
            .unwrap_or_default(),
        paragraphs: e
            .elems()
            .filter(|p| p.is(NS_A, "p"))
            .map(|p| paragraph(p, cx))
            .collect(),
        span: span(e),
    }
}

// ── shapes ──────────────────────────────────────────────────────────────

fn placeholder(e: &Elem) -> Placeholder {
    Placeholder {
        kind: e.attr("type").map(str::to_string),
        idx: num(e, "idx").map(|v| v as u32),
        size: e.attr("sz").map(str::to_string),
        orient: e.attr("orient").map(str::to_string),
        has_custom_prompt: flag(e, "hasCustomPrompt").unwrap_or(false),
    }
}

fn style_ref(e: &Elem) -> StyleRef {
    StyleRef {
        idx: num(e, "idx").unwrap_or(0),
        color: color_child(e),
    }
}

fn shape_style(e: &Elem) -> ShapeStyle {
    let mut s = ShapeStyle::default();
    for c in e.elems().filter(|c| c.ns == NS_A) {
        match c.local.as_str() {
            "lnRef" => s.ln_ref = Some(style_ref(c)),
            "fillRef" => s.fill_ref = Some(style_ref(c)),
            "effectRef" => s.effect_ref = Some(style_ref(c)),
            "fontRef" => {
                s.font_ref = Some((c.attr("idx").unwrap_or("minor").to_string(), color_child(c)))
            }
            _ => {}
        }
    }
    s
}

/// Common `nv*Pr` reading: id, name, placeholder, hidden.
fn nv(e: &Elem, nv_name: &str, base: &mut ShapeBase) -> Option<()> {
    let nvpr = e.child(NS_P, nv_name)?;
    if let Some(c) = nvpr.child(NS_P, "cNvPr") {
        base.id = num(c, "id").unwrap_or(0) as u32;
        base.name = c.attr("name").unwrap_or("").to_string();
        base.descr = c.attr("descr").unwrap_or("").to_string();
        base.hidden = flag(c, "hidden").unwrap_or(false);
    }
    if let Some(pv) = nvpr.child(NS_P, "nvPr") {
        base.ph = pv.child(NS_P, "ph").map(placeholder);
    }
    Some(())
}

pub fn shape(e: &Elem, cx: &Ctx) -> Option<Shape> {
    if e.ns != NS_P {
        return Some(Shape::Unknown {
            name: format!("{}:{}", e.prefix, e.local),
            span: span(e),
        });
    }
    let mut base = ShapeBase {
        span: span(e),
        ..Default::default()
    };
    match e.local.as_str() {
        "sp" => {
            nv(e, "nvSpPr", &mut base);
            if let Some(p) = e.child(NS_P, "spPr") {
                base.props = Box::new(shape_props(p, cx));
            }
            base.style = e.child(NS_P, "style").map(|s| Box::new(shape_style(s)));
            let is_text_box = e
                .child(NS_P, "nvSpPr")
                .and_then(|n| n.child(NS_P, "cNvSpPr"))
                .and_then(|c| flag(c, "txBox"))
                .unwrap_or(false);
            let text = e.child(NS_P, "txBody").map(|t| Box::new(text_body(t, cx)));
            Some(Shape::Sp(Sp {
                base,
                is_text_box,
                text,
            }))
        }
        "pic" => {
            nv(e, "nvPicPr", &mut base);
            if let Some(p) = e.child(NS_P, "spPr") {
                base.props = Box::new(shape_props(p, cx));
            }
            base.style = e.child(NS_P, "style").map(|s| Box::new(shape_style(s)));
            let blip = e.child(NS_P, "blipFill").and_then(|b| blip_fill(b, cx));
            Some(Shape::Pic(Pic { base, blip }))
        }
        "cxnSp" => {
            nv(e, "nvCxnSpPr", &mut base);
            if let Some(p) = e.child(NS_P, "spPr") {
                base.props = Box::new(shape_props(p, cx));
            }
            base.style = e.child(NS_P, "style").map(|s| Box::new(shape_style(s)));
            // a:stCxn / a:endCxn (connected shape id and site index)
            let cxn = |name: &str| {
                e.child(NS_P, "nvCxnSpPr")
                    .and_then(|n| n.child(NS_P, "cNvCxnSpPr"))
                    .and_then(|c| c.child(NS_A, name))
                    .and_then(|c| Some((num(c, "id")? as u32, num(c, "idx").unwrap_or(0) as u32)))
            };
            Some(Shape::Cxn(Cxn {
                base,
                st_cxn: cxn("stCxn"),
                end_cxn: cxn("endCxn"),
            }))
        }
        "graphicFrame" => {
            nv(e, "nvGraphicFramePr", &mut base);
            let xf = e.child(NS_P, "xfrm").map(xfrm);
            base.props.xfrm = xf;
            let gd = e
                .child(NS_A, "graphic")
                .and_then(|g| g.child(NS_A, "graphicData"));
            let uri = gd.and_then(|g| g.attr("uri")).unwrap_or("").to_string();
            let content = match gd {
                Some(g) if g.child(NS_A, "tbl").is_some() => {
                    FrameContent::Table(table(g.child(NS_A, "tbl")?, cx))
                }
                Some(g) if g.child(NS_C, "chart").is_some() => {
                    let rid = g
                        .child(NS_C, "chart")?
                        .attr_ns(NS_R, "id")
                        .unwrap_or("")
                        .to_string();
                    let part = cx.target(&rid);
                    FrameContent::Chart { rid, part }
                }
                _ => FrameContent::Other { uri },
            };
            Some(Shape::Frame(GraphicFrame {
                base,
                xfrm: xf,
                content,
            }))
        }
        "grpSp" => {
            nv(e, "nvGrpSpPr", &mut base);
            if let Some(p) = e.child(NS_P, "grpSpPr") {
                base.props = Box::new(shape_props(p, cx));
            }
            let children = shape_list(e, cx);
            Some(Shape::Group(Group { base, children }))
        }
        _ => None,
    }
}

/// Children of an `spTree` / `grpSp`: only real shape elements (not `nv*`/`*Pr`).
fn shape_list(e: &Elem, cx: &Ctx) -> Vec<Shape> {
    e.elems()
        .filter(|c| {
            !(c.ns == NS_P && matches!(c.local.as_str(), "nvGrpSpPr" | "grpSpPr" | "extLst"))
        })
        .flat_map(|c| {
            if c.ns == NS_MC && c.local == "AlternateContent" {
                alt_shapes(c, cx)
            } else {
                shape(c, cx).into_iter().collect()
            }
        })
        .collect()
}

/// The shapes of one `mc:AlternateContent`: the `mc:Fallback` branch (plain shapes every reader
/// understands; a `Choice` may hold math or a chart the engine cannot draw), else the first
/// `mc:Choice`. They are drawn but flagged `alt`: not edit spots.
fn alt_shapes(e: &Elem, cx: &Ctx) -> Vec<Shape> {
    let branch = e
        .elems()
        .find(|c| c.ns == NS_MC && c.local == "Fallback")
        .or_else(|| e.elems().find(|c| c.ns == NS_MC && c.local == "Choice"));
    let Some(b) = branch else { return Vec::new() };
    let mut out = shape_list(b, cx);
    for s in &mut out {
        if let Some(base) = s.base_mut() {
            base.alt = true;
        }
    }
    out
}

// ── tables ──────────────────────────────────────────────────────────────

fn cell_props(e: &Elem, cx: &Ctx) -> CellProps {
    let mut p = CellProps {
        mar_l: num(e, "marL"),
        mar_r: num(e, "marR"),
        mar_t: num(e, "marT"),
        mar_b: num(e, "marB"),
        anchor: e.attr("anchor").map(str::to_string),
        vert: e.attr("vert").map(str::to_string),
        ..Default::default()
    };
    for c in e.elems().filter(|c| c.ns == NS_A) {
        match c.local.as_str() {
            "lnL" => p.ln_l = Some(line(c, cx)),
            "lnR" => p.ln_r = Some(line(c, cx)),
            "lnT" => p.ln_t = Some(line(c, cx)),
            "lnB" => p.ln_b = Some(line(c, cx)),
            "lnTlToBr" => p.ln_tl_to_br = Some(line(c, cx)),
            "lnBlToTr" => p.ln_bl_to_tr = Some(line(c, cx)),
            _ if is_fill_elem(c) => p.fill = fill_elem(c, cx),
            _ => {}
        }
    }
    p
}

pub fn table(t: &Elem, cx: &Ctx) -> Table {
    let mut tb = Table::default();
    if let Some(p) = t.child(NS_A, "tblPr") {
        tb.first_row = flag(p, "firstRow").unwrap_or(false);
        tb.first_col = flag(p, "firstCol").unwrap_or(false);
        tb.last_row = flag(p, "lastRow").unwrap_or(false);
        tb.last_col = flag(p, "lastCol").unwrap_or(false);
        tb.band_row = flag(p, "bandRow").unwrap_or(false);
        tb.band_col = flag(p, "bandCol").unwrap_or(false);
        tb.style_id = p
            .child(NS_A, "tableStyleId")
            .map(|s| s.text().trim().to_string());
    }
    if let Some(g) = t.child(NS_A, "tblGrid") {
        tb.cols = g
            .elems()
            .filter(|c| c.is(NS_A, "gridCol"))
            .map(|c| num(c, "w").unwrap_or(0))
            .collect();
    }
    for r in t.elems().filter(|r| r.is(NS_A, "tr")) {
        let cells = r
            .elems()
            .filter(|c| c.is(NS_A, "tc"))
            .map(|c| Cell {
                grid_span: num(c, "gridSpan").unwrap_or(1).max(1) as u32,
                row_span: num(c, "rowSpan").unwrap_or(1).max(1) as u32,
                h_merge: flag(c, "hMerge").unwrap_or(false),
                v_merge: flag(c, "vMerge").unwrap_or(false),
                props: c
                    .child(NS_A, "tcPr")
                    .map(|p| cell_props(p, cx))
                    .unwrap_or_default(),
                text: c.child(NS_A, "txBody").map(|t| text_body_a(t, cx)),
                span: span(c),
            })
            .collect();
        tb.rows.push(Row {
            h: num(r, "h").unwrap_or(0),
            cells,
        });
    }
    tb
}

/// Table cells' `a:txBody` (drawingml namespace, same layout as `p:txBody`).
fn text_body_a(e: &Elem, cx: &Ctx) -> TextBody {
    text_body(e, cx)
}

// ── slide-level parts ─────────────────────────────────────────────────

fn background(cs: &Elem, cx: &Ctx) -> Option<Background> {
    let bg = cs.child(NS_P, "bg")?;
    if let Some(pr) = bg.child(NS_P, "bgPr") {
        return fill_child(pr, cx).map(Background::Fill);
    }
    bg.child(NS_P, "bgRef").map(|r| Background::Ref {
        idx: num(r, "idx").unwrap_or(1001),
        color: color_child(r),
    })
}

fn common_slide(root: &Elem, cx: &Ctx) -> CommonSlide {
    let Some(cs) = root.child(NS_P, "cSld") else {
        return CommonSlide::default();
    };
    CommonSlide {
        name: cs.attr("name").unwrap_or("").to_string(),
        background: background(cs, cx),
        shapes: cs
            .child(NS_P, "spTree")
            .map(|t| shape_list(t, cx))
            .unwrap_or_default(),
    }
}

fn clr_map_from(e: &Elem) -> ColorMap {
    let mut m = ColorMap::default_map();
    for a in &e.attrs {
        if let Some(s) = ThemeSlot::parse(&a.value) {
            m.set(&a.local, s);
        }
    }
    m
}

fn clr_map_override(root: &Elem) -> Option<ColorMap> {
    root.child(NS_P, "clrMapOvr")?
        .child(NS_A, "overrideClrMapping")
        .map(clr_map_from)
}

pub fn slide(path: &str, root: &Elem, cx: &Ctx) -> Slide {
    let layout_path = cx
        .rels
        .first_of("slideLayout")
        .map(|r| opc::resolve(path, &r.target));
    Slide {
        path: path.to_string(),
        layout_path,
        common: common_slide(root, cx),
        color_map_override: clr_map_override(root),
        show: flag(root, "show").unwrap_or(true),
        show_master_shapes: flag(root, "showMasterSp").unwrap_or(true),
    }
}

pub fn layout(path: &str, root: &Elem, cx: &Ctx) -> Layout {
    Layout {
        path: path.to_string(),
        master_path: cx
            .rels
            .first_of("slideMaster")
            .map(|r| opc::resolve(path, &r.target)),
        kind: root.attr("type").map(str::to_string),
        common: common_slide(root, cx),
        color_map_override: clr_map_override(root),
        show_master_shapes: flag(root, "showMasterSp").unwrap_or(true),
    }
}

pub fn master(path: &str, root: &Elem, cx: &Ctx) -> Master {
    let mut text_styles = TextStyles::default();
    if let Some(ts) = root.child(NS_P, "txStyles") {
        if let Some(e) = ts.child(NS_P, "titleStyle") {
            text_styles.title = list_style(e, cx);
        }
        if let Some(e) = ts.child(NS_P, "bodyStyle") {
            text_styles.body = list_style(e, cx);
        }
        if let Some(e) = ts.child(NS_P, "otherStyle") {
            text_styles.other = list_style(e, cx);
        }
    }
    Master {
        path: path.to_string(),
        theme_path: cx
            .rels
            .first_of("theme")
            .map(|r| opc::resolve(path, &r.target)),
        color_map: root
            .child(NS_P, "clrMap")
            .map(clr_map_from)
            .unwrap_or_else(ColorMap::default_map),
        common: common_slide(root, cx),
        text_styles,
    }
}

pub fn presentation(root: &Elem, cx: &Ctx) -> Presentation {
    let mut p = Presentation::default();
    if let Some(s) = root.child(NS_P, "sldSz") {
        p.slide_size = SlideSize {
            cx: num(s, "cx").unwrap_or(9144000),
            cy: num(s, "cy").unwrap_or(6858000),
        };
    }
    if let Some(l) = root.child(NS_P, "sldIdLst") {
        for id in l.elems().filter(|e| e.is(NS_P, "sldId")) {
            if let Some(t) = id.attr_ns(NS_R, "id").and_then(|rid| cx.target(rid)) {
                p.slide_paths.push(t);
            }
        }
    }
    if let Some(l) = root.child(NS_P, "sldMasterIdLst") {
        for id in l.elems().filter(|e| e.is(NS_P, "sldMasterId")) {
            if let Some(t) = id.attr_ns(NS_R, "id").and_then(|rid| cx.target(rid)) {
                p.master_paths.push(t);
            }
        }
    }
    if let Some(d) = root.child(NS_P, "defaultTextStyle") {
        p.default_text_style = list_style(d, cx);
    }
    p
}

// ── theme ───────────────────────────────────────────────────────────────

fn font_set(e: &Elem) -> FontSet {
    let mut f = FontSet::default();
    for c in e.elems().filter(|c| c.ns == NS_A) {
        let face = c.attr("typeface").unwrap_or("").to_string();
        match c.local.as_str() {
            "latin" => f.latin = face,
            "ea" => f.ea = face,
            "cs" => f.cs = face,
            "font" => f
                .scripts
                .push((c.attr("script").unwrap_or("").to_string(), face)),
            _ => {}
        }
    }
    f
}

pub fn theme(root: &Elem, cx: &Ctx) -> Theme {
    let mut t = Theme::office_default();
    t.name = root.attr("name").unwrap_or("").to_string();
    let Some(te) = root.child(NS_A, "themeElements") else {
        return t;
    };
    if let Some(cs) = te.child(NS_A, "clrScheme") {
        t.colors.name = cs.attr("name").unwrap_or("").to_string();
        for c in cs.elems() {
            let Some(slot) = ThemeSlot::parse(&c.local) else {
                continue;
            };
            if let Some(k) = c.elems().find(|k| is_color_elem(k)) {
                if let Some(col) = color_elem(k) {
                    // Theme colors are plain values; resolve through a throwaway theme.
                    let tmp = Theme::office_default();
                    let map = ColorMap::default_map();
                    let rgb = col.resolve(&crate::color::ColorContext {
                        theme: &tmp,
                        map: &map,
                        ph_color: None,
                    });
                    t.colors.rgb[slot as usize] = (rgb.r, rgb.g, rgb.b);
                }
            }
        }
    }
    if let Some(fs) = te.child(NS_A, "fontScheme") {
        t.fonts.name = fs.attr("name").unwrap_or("").to_string();
        if let Some(m) = fs.child(NS_A, "majorFont") {
            t.fonts.major = font_set(m);
        }
        if let Some(m) = fs.child(NS_A, "minorFont") {
            t.fonts.minor = font_set(m);
        }
    }
    if let Some(fm) = te.child(NS_A, "fmtScheme") {
        if let Some(l) = fm.child(NS_A, "fillStyleLst") {
            t.format.fills = l
                .elems()
                .filter(|e| is_fill_elem(e))
                .filter_map(|e| fill_elem(e, cx))
                .collect();
        }
        if let Some(l) = fm.child(NS_A, "lnStyleLst") {
            t.format.lines = l
                .elems()
                .filter(|e| e.is(NS_A, "ln"))
                .map(|e| line(e, cx))
                .collect();
        }
        if let Some(l) = fm.child(NS_A, "bgFillStyleLst") {
            t.format.bg_fills = l
                .elems()
                .filter(|e| is_fill_elem(e))
                .filter_map(|e| fill_elem(e, cx))
                .collect();
        }
    }
    t
}

// ── table styles ──────────────────────────────────────────────────────

fn style_part(e: &Elem, cx: &Ctx) -> TableStylePart {
    let mut p = TableStylePart::default();
    if let Some(ts) = e.child(NS_A, "tcTxStyle") {
        p.bold = ts.attr("b").map(|v| v == "on");
        p.italic = ts.attr("i").map(|v| v == "on");
        p.text_color = color_child(ts).or_else(|| ts.child(NS_A, "fontRef").and_then(color_child));
    }
    if let Some(tc) = e.child(NS_A, "tcStyle") {
        if let Some(f) = tc.child(NS_A, "fill") {
            p.fill = fill_child(f, cx);
        }
        if let Some(b) = tc.child(NS_A, "tcBdr") {
            let ln = |name: &str| {
                b.child(NS_A, name)
                    .and_then(|x| x.child(NS_A, "ln"))
                    .map(|l| line(l, cx))
            };
            p.ln_l = ln("left");
            p.ln_r = ln("right");
            p.ln_t = ln("top");
            p.ln_b = ln("bottom");
            p.ln_inside_h = ln("insideH");
            p.ln_inside_v = ln("insideV");
        }
    }
    p
}

pub fn table_styles(root: &Elem, cx: &Ctx) -> Vec<TableStyle> {
    root.elems()
        .filter(|s| s.is(NS_A, "tblStyle"))
        .map(|s| {
            let part = |n: &str| s.child(NS_A, n).map(|e| style_part(e, cx));
            // `a:tblBg/a:fill`; a fill written straight under `a:tblBg` is read too.
            let bg = |s: &Elem| {
                s.child(NS_A, "tblBg").and_then(|b| {
                    b.child(NS_A, "fill")
                        .and_then(|f| fill_child(f, cx))
                        .or_else(|| fill_child(b, cx))
                })
            };
            TableStyle {
                id: s.attr("styleId").unwrap_or("").to_string(),
                name: s.attr("styleName").unwrap_or("").to_string(),
                whole_tbl: part("wholeTbl"),
                band1_h: part("band1H"),
                band2_h: part("band2H"),
                band1_v: part("band1V"),
                band2_v: part("band2V"),
                first_row: part("firstRow"),
                last_row: part("lastRow"),
                first_col: part("firstCol"),
                last_col: part("lastCol"),
                tbl_bg: bg(s),
                se_cell: part("seCell"),
                sw_cell: part("swCell"),
                ne_cell: part("neCell"),
                nw_cell: part("nwCell"),
            }
        })
        .collect()
}
