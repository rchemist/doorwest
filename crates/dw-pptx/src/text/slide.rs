//! Laying out the text of a whole slide: finds every text body (through groups), works out its
//! box in slide pixels, builds the style environment from the slide → layout → master chain,
//! and lays it out. Boxes without geometry get the fallback placement.
use super::layout::{layout_body, LaidOutBody, LayoutOpts};
use super::measure::Measurer;
use super::resolve::{TextEnv, EMU_PER_PX};
use crate::deck::{Deck, SlideContext};
use crate::error::Result;
use crate::model::deck::{Layout, Master};
use crate::model::shape::{Shape, Sp, Xfrm};
use crate::model::text::{BodyPr, ListStyle};
use crate::model::theme::ColorMap;
use crate::style::{effective_color_map, effective_xfrm, inherited, master_text_style};

/// A box in slide pixels: unrotated top-left and size, plus the transform around its center.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxPx {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub rot_deg: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    pub shape_id: u32,
    pub name: String,
    /// Placeholder type when the shape is one.
    pub placeholder: Option<String>,
    pub rect: BoxPx,
    pub body: LaidOutBody,
    /// Position came from the fallback rule because the shape has no geometry.
    pub fallback: bool,
}

/// 2D affine map `(x, y) → (a·x + c·y + e, b·x + d·y + f)`.
#[derive(Clone, Copy, Debug)]
struct Tf {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Tf {
    const ID: Tf = Tf {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };
    fn mul(&self, o: &Tf) -> Tf {
        Tf {
            a: self.a * o.a + self.c * o.b,
            b: self.b * o.a + self.d * o.b,
            c: self.a * o.c + self.c * o.d,
            d: self.b * o.c + self.d * o.d,
            e: self.a * o.e + self.c * o.f + self.e,
            f: self.b * o.e + self.d * o.f + self.f,
        }
    }
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
    fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }
}

/// Child space → parent space for a group's `xfrm`.
fn group_tf(x: &Xfrm) -> Tf {
    let sx = if x.ch_ext_cx != 0 {
        x.ext_cx as f64 / x.ch_ext_cx as f64
    } else {
        1.0
    };
    let sy = if x.ch_ext_cy != 0 {
        x.ext_cy as f64 / x.ch_ext_cy as f64
    } else {
        1.0
    };
    let (w, h) = (x.ext_cx as f64, x.ext_cy as f64);
    // child → group box (top-left origin)
    let to_box = Tf {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        e: -(x.ch_off_x as f64) * sx - w / 2.0,
        f: -(x.ch_off_y as f64) * sy - h / 2.0,
    };
    let fl = Tf {
        a: if x.flip_h { -1.0 } else { 1.0 },
        b: 0.0,
        c: 0.0,
        d: if x.flip_v { -1.0 } else { 1.0 },
        e: 0.0,
        f: 0.0,
    };
    let r = (x.rot as f64 / 60000.0).to_radians();
    let rot = Tf {
        a: r.cos(),
        b: r.sin(),
        c: -r.sin(),
        d: r.cos(),
        e: 0.0,
        f: 0.0,
    };
    let back = Tf {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: x.off_x as f64 + w / 2.0,
        f: x.off_y as f64 + h / 2.0,
    };
    back.mul(&rot).mul(&fl).mul(&to_box)
}

/// Box of a shape with transform `x`, living in a space mapped to the slide by `tf` (EMU).
fn place(x: &Xfrm, tf: &Tf) -> BoxPx {
    let cx = x.off_x as f64 + x.ext_cx as f64 / 2.0;
    let cy = x.off_y as f64 + x.ext_cy as f64 / 2.0;
    let (sx, sy) = tf.apply(cx, cy);
    let w = x.ext_cx as f64 * (tf.a * tf.a + tf.b * tf.b).sqrt();
    let h = x.ext_cy as f64 * (tf.c * tf.c + tf.d * tf.d).sqrt();
    let r = (x.rot as f64 / 60000.0).to_radians();
    // total linear map of the shape's own rotation after the group's
    let m_a = tf.a * r.cos() + tf.c * r.sin();
    let m_b = tf.b * r.cos() + tf.d * r.sin();
    let mirrored = tf.det() < 0.0;
    // A mirror (a flipped group) is factored out as `flip_h`; what is left is the turn.
    let rot = if mirrored {
        (-m_b).atan2(-m_a)
    } else {
        m_b.atan2(m_a)
    }
    .to_degrees()
    .rem_euclid(360.0);
    BoxPx {
        x: (sx - w / 2.0) / EMU_PER_PX,
        y: (sy - h / 2.0) / EMU_PER_PX,
        w: w / EMU_PER_PX,
        h: h / EMU_PER_PX,
        rot_deg: rot,
        flip_h: x.flip_h ^ mirrored,
        flip_v: x.flip_v,
    }
}

struct SlideEnv<'a> {
    theme: &'a crate::model::theme::Theme,
    map: ColorMap,
    default_style: &'a ListStyle,
    layout: Option<&'a Layout>,
    master: Option<&'a Master>,
    slide_number: u32,
}

fn sp_env<'a>(se: &'a SlideEnv<'a>, sp: &'a Sp, from_slide: bool) -> TextEnv<'a> {
    let mut env = TextEnv::plain(se.theme, &se.map);
    env.slide_number = Some(se.slide_number);
    env.font_ref_color = sp
        .base
        .style
        .as_ref()
        .and_then(|s| s.font_ref.as_ref())
        .and_then(|(_, c)| c.clone());
    if from_slide {
        if let Some(ph) = &sp.base.ph {
            let inh = inherited(ph, se.layout, se.master);
            let body_of = |s: Option<&'a Shape>| -> Option<(&'a ListStyle, &'a BodyPr)> {
                match s {
                    Some(Shape::Sp(x)) => x.text.as_ref().map(|t| (&t.list_style, &t.body_pr)),
                    _ => None,
                }
            };
            for src in [body_of(inh.layout), body_of(inh.master)]
                .into_iter()
                .flatten()
            {
                env.inherited.push(src.0);
                env.inherited_body.push(src.1);
            }
            if let Some(m) = se.master {
                env.inherited
                    .push(master_text_style(Some(ph), &m.text_styles));
            }
        }
    }
    env.inherited.push(se.default_style);
    env
}

fn has_visible_text(sp: &Sp) -> bool {
    sp.text
        .as_ref()
        .map(|t| {
            t.paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|r| !r.text.trim().is_empty()))
        })
        .unwrap_or(false)
}

struct Collector<'a> {
    se: &'a SlideEnv<'a>,
    m: &'a dyn Measurer,
    opts: &'a LayoutOpts,
    out: Vec<TextBox>,
    /// Shapes without usable geometry, to place afterwards: index into `out`.
    missing: Vec<usize>,
    /// Bottom of the existing top-level content, px.
    content_bottom: f64,
    from_slide: bool,
}

impl Collector<'_> {
    fn walk(&mut self, shapes: &[Shape], tf: &Tf, top: bool) {
        for s in shapes {
            match s {
                Shape::Group(g) => {
                    let x = g.base.props.xfrm.unwrap_or_default();
                    if top {
                        let b = place(&x, tf);
                        self.content_bottom = self.content_bottom.max(b.y + b.h);
                    }
                    let inner = tf.mul(&group_tf(&x));
                    self.walk(&g.children, &inner, false);
                }
                Shape::Sp(sp) => {
                    if sp.base.hidden {
                        continue;
                    }
                    if !self.from_slide && sp.base.ph.is_some() {
                        continue;
                    }
                    let inh = sp
                        .base
                        .ph
                        .as_ref()
                        .map(|ph| inherited(ph, self.se.layout, self.se.master))
                        .unwrap_or_default();
                    let xf = if self.from_slide {
                        effective_xfrm(&sp.base, &inh)
                    } else {
                        sp.base.props.xfrm
                    };
                    // Usable = at least 1 px wide on the slide (a group child's own extent is in
                    // child units and may be tiny before the group scales it).
                    let usable = xf.map(|x| (x, place(&x, tf))).filter(|(_, b)| b.w >= 1.0);
                    if let Some((_, b)) = usable {
                        if top {
                            self.content_bottom = self.content_bottom.max(b.y + b.h);
                        }
                        self.push(sp, b, false);
                    } else if top && self.from_slide && has_visible_text(sp) {
                        let vertical = sp
                            .text
                            .as_ref()
                            .and_then(|t| t.body_pr.vert.as_deref())
                            .map(|v| v != "horz")
                            .unwrap_or(false);
                        if !vertical {
                            let zero = BoxPx {
                                x: 0.0,
                                y: 0.0,
                                w: 0.0,
                                h: 0.0,
                                rot_deg: 0.0,
                                flip_h: false,
                                flip_v: false,
                            };
                            self.missing.push(self.out.len());
                            self.push(sp, zero, true);
                        }
                    }
                }
                Shape::Pic(p) => {
                    if top {
                        if let Some(x) = p.base.props.xfrm {
                            let b = place(&x, tf);
                            self.content_bottom = self.content_bottom.max(b.y + b.h);
                        }
                    }
                }
                Shape::Cxn(c) => {
                    if top {
                        if let Some(x) = c.base.props.xfrm {
                            let b = place(&x, tf);
                            self.content_bottom = self.content_bottom.max(b.y + b.h);
                        }
                    }
                }
                Shape::Frame(f) => {
                    if top {
                        if let Some(x) = f.xfrm {
                            let b = place(&x, tf);
                            self.content_bottom = self.content_bottom.max(b.y + b.h);
                        }
                    }
                }
                Shape::Unknown { .. } => {}
            }
        }
    }

    fn push(&mut self, sp: &Sp, rect: BoxPx, fallback: bool) {
        let Some(body) = &sp.text else { return };
        if body.paragraphs.is_empty() {
            return;
        }
        let env = sp_env(self.se, sp, self.from_slide);
        let laid = layout_body(body, &env, rect.w, rect.h, self.m, self.opts);
        self.out.push(TextBox {
            shape_id: sp.base.id,
            name: sp.base.name.clone(),
            placeholder: sp
                .base
                .ph
                .as_ref()
                .map(|p| p.kind.clone().unwrap_or_else(|| "obj".to_string())),
            rect,
            body: laid,
            fallback,
        });
    }
}

/// Shapes without geometry: full slide width, stacked from the bottom of the existing content.
fn place_missing(c: &mut Collector, slide_w: f64, slide_h: f64, sps: &[&Sp]) {
    let mut cursor = c.content_bottom;
    let idxs = std::mem::take(&mut c.missing);
    for (k, &i) in idxs.iter().enumerate() {
        let sp = sps[k];
        let env = sp_env(c.se, sp, c.from_slide);
        let body = sp.text.as_ref().unwrap();
        let avail = (slide_h - cursor).max(1.0);
        let first = layout_body(body, &env, slide_w, avail, c.m, c.opts);
        let h = first.fit_height.max(1.0);
        let laid = layout_body(body, &env, slide_w, h, c.m, c.opts);
        let b = BoxPx {
            x: 0.0,
            y: cursor,
            w: slide_w,
            h,
            rot_deg: 0.0,
            flip_h: false,
            flip_v: false,
        };
        c.out[i].rect = b;
        c.out[i].body = laid;
        cursor += h;
    }
}

fn collect_missing<'a>(
    shapes: &'a [Shape],
    layout: Option<&Layout>,
    master: Option<&Master>,
    out: &mut Vec<&'a Sp>,
) {
    for s in shapes {
        if let Shape::Sp(sp) = s {
            if sp.base.hidden || !has_visible_text(sp) {
                continue;
            }
            let inh = sp
                .base
                .ph
                .as_ref()
                .map(|ph| inherited(ph, layout, master))
                .unwrap_or_default();
            let ok = effective_xfrm(&sp.base, &inh).filter(|x| x.ext_cx as f64 / EMU_PER_PX >= 1.0);
            let vertical = sp
                .text
                .as_ref()
                .and_then(|t| t.body_pr.vert.as_deref())
                .map(|v| v != "horz")
                .unwrap_or(false);
            if ok.is_none() && !vertical {
                out.push(sp);
            }
        }
    }
}

fn slide_env<'a>(deck: &'a Deck, ctx: &'a SlideContext) -> SlideEnv<'a> {
    let map = effective_color_map(
        ctx.slide.color_map_override.as_ref(),
        ctx.layout
            .as_ref()
            .and_then(|l| l.color_map_override.as_ref()),
        ctx.master
            .as_ref()
            .map(|m| &m.color_map)
            .unwrap_or(&ColorMap::default_map()),
    );
    SlideEnv {
        theme: &ctx.theme,
        map,
        default_style: &deck.presentation().default_text_style,
        layout: ctx.layout.as_deref(),
        master: ctx.master.as_deref(),
        slide_number: ctx.index as u32 + 1,
    }
}

/// Laid-out text of every text shape on slide `i`, in drawing order.
pub fn layout_slide_text(
    deck: &Deck,
    i: usize,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Result<Vec<TextBox>> {
    let ctx = deck.slide_context(i)?;
    Ok(layout_context(deck, &ctx, m, opts))
}

pub fn layout_context(
    deck: &Deck,
    ctx: &SlideContext,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Vec<TextBox> {
    let se = slide_env(deck, ctx);
    let pres = deck.presentation();
    let sw = pres.slide_size.cx as f64 / EMU_PER_PX;
    let sh = pres.slide_size.cy as f64 / EMU_PER_PX;
    let mut c = Collector {
        se: &se,
        m,
        opts,
        out: Vec::new(),
        missing: Vec::new(),
        content_bottom: 0.0,
        from_slide: true,
    };
    let mut sps = Vec::new();
    collect_missing(&ctx.slide.common.shapes, se.layout, se.master, &mut sps);
    c.walk(&ctx.slide.common.shapes, &Tf::ID, true);
    // `walk` collects missing shapes in the same order as `collect_missing`
    place_missing(&mut c, sw, sh, &sps);
    c.out
}

/// Which layer of the slide an inherited shape list belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Master,
    Layout,
}

/// Text of the non-placeholder shapes of the master or the layout, when the slide shows them.
/// Same boxes as [`layout_inherited_text`], kept apart per layer so a drawing can pair each
/// shape with its text.
pub fn layout_layer_text(
    deck: &Deck,
    ctx: &SlideContext,
    layer: Layer,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Vec<TextBox> {
    if !ctx.slide.show_master_shapes {
        return Vec::new();
    }
    let shapes: &[Shape] = match layer {
        Layer::Master => match &ctx.master {
            Some(mm)
                if ctx
                    .layout
                    .as_ref()
                    .map(|l| l.show_master_shapes)
                    .unwrap_or(true) =>
            {
                &mm.common.shapes
            }
            _ => return Vec::new(),
        },
        Layer::Layout => match &ctx.layout {
            Some(l) => &l.common.shapes,
            None => return Vec::new(),
        },
    };
    let se = slide_env(deck, ctx);
    let mut c = Collector {
        se: &se,
        m,
        opts,
        out: Vec::new(),
        missing: Vec::new(),
        content_bottom: 0.0,
        from_slide: false,
    };
    c.walk(shapes, &Tf::ID, true);
    c.out
}

/// Text of non-placeholder shapes the layout and the master contribute to a slide.
pub fn layout_inherited_text(
    deck: &Deck,
    i: usize,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Result<Vec<TextBox>> {
    let ctx = deck.slide_context(i)?;
    let mut out = layout_layer_text(deck, &ctx, Layer::Master, m, opts);
    out.append(&mut layout_layer_text(deck, &ctx, Layer::Layout, m, opts));
    Ok(out)
}
