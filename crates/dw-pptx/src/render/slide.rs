//! Slide → DisplayList: background, then the shapes of the master, the layout and the slide
//! (placeholders inherit position and looks from the layout and the master), each with its fill
//! and line resolved from `spPr`, the `p:style` references into the theme, and the group chain.
use crate::color::{Color, ColorContext, Rgba};
use crate::deck::{Deck, SlideContext};
use crate::error::Result;
use crate::geom::{custom, preset, FillMode, Mat, Path, Pt, Seg, ShapeGeom, SubPath, Xfrm as Box};
use crate::model::deck::{Background, Layout, Master};
use crate::model::fill::{Blip, BlipMode, Fill, GradKind, GradStop, Line};
use crate::model::shape::{
    FrameContent, Geometry, GraphicFrame, Guide, Shape, ShapeBase, ShapeStyle, Sp, Xfrm,
};
use crate::model::theme::{ColorMap, Theme};
use crate::render::{solid, table, text, Cmd, DisplayList, Paint, Rect, Stroke, Tile, EMU_PX};
use crate::style::{effective_color_map, effective_geometry, effective_xfrm, inherited, Inherited};
use crate::table::{layout_slide_tables_ctx as layout_slide_tables, TableBox};
use crate::text::layout::LayoutOpts;
use crate::text::measure::{FixedMeasurer, Measurer};
use crate::text::slide::{layout_context, layout_layer_text, Layer, TextBox};

/// One slide's display list, slide `i`, with text measured by the deterministic stand-in
/// measurer (tests, tools). The webview calls [`slide_with`] with its canvas measurer.
pub fn slide(deck: &Deck, i: usize) -> Result<DisplayList> {
    slide_with(deck, i, &FixedMeasurer, &LayoutOpts::default())
}

/// One slide's display list, slide `i`: shapes, text, tables and chart slots in drawing order.
pub fn slide_with(
    deck: &Deck,
    i: usize,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Result<DisplayList> {
    let ctx = deck.slide_context(i)?;
    Ok(context(deck, &ctx, m, opts))
}

pub fn context(
    deck: &Deck,
    ctx: &SlideContext,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> DisplayList {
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
    let size = deck.presentation().slide_size;
    let (w, h) = (size.cx as f32 / EMU_PX, size.cy as f32 / EMU_PX);
    let mut p = Painter {
        theme: &ctx.theme,
        map: &map,
        dl: DisplayList::new(w, h),
        layout: ctx.layout.as_deref(),
        master: ctx.master.as_deref(),
        roots: &ctx.slide.common.shapes,
        skips: Vec::new(),
        texts: Vec::new(),
        tables: Vec::new(),
        charts: 0,
    };
    p.background(ctx, w, h);
    if ctx.slide.show_master_shapes {
        let layout = ctx.layout.as_deref();
        let master_shapes = ctx
            .master
            .as_deref()
            .filter(|_| layout.map(|l| l.show_master_shapes).unwrap_or(true));
        if let Some(mm) = master_shapes {
            p.texts = layout_layer_text(deck, ctx, Layer::Master, m, opts);
            p.shapes(&mm.common.shapes, &Mat::IDENTITY, None, false, ROOT_UNIT);
        }
        if let Some(l) = layout {
            p.texts = layout_layer_text(deck, ctx, Layer::Layout, m, opts);
            p.shapes(&l.common.shapes, &Mat::IDENTITY, None, false, ROOT_UNIT);
        }
    }
    p.texts = layout_context(deck, ctx, m, opts);
    p.tables = layout_slide_tables(deck, ctx, m, opts);
    p.shapes(
        &ctx.slide.common.shapes,
        &Mat::IDENTITY,
        None,
        true,
        ROOT_UNIT,
    );
    p.dl
}

/// Model units per px of a top-level shape, which is written in EMU.
const ROOT_UNIT: f32 = EMU_PX;

/// Model `a:xfrm` → geometry box in px, given `unit` model units per px.
fn box_xfrm(x: &Xfrm, unit: f32) -> Box {
    let f = |v: i64| v as f32 / unit;
    Box {
        off_x: f(x.off_x),
        off_y: f(x.off_y),
        ext_cx: f(x.ext_cx),
        ext_cy: f(x.ext_cy),
        rot: x.rot as f32,
        flip_h: x.flip_h,
        flip_v: x.flip_v,
        // A group's child coordinate space is in its own units.
        child_off_x: x.ch_off_x as f32,
        child_off_y: x.ch_off_y as f32,
        child_cx: x.ch_ext_cx as f32,
        child_cy: x.ch_ext_cy as f32,
    }
}

/// 1/1000 percent → fraction.
fn pct(v: i64) -> f32 {
    v as f32 / 100000.0
}

/// `val n` of adjust guides.
fn adjusts(a: &[Guide]) -> Vec<(String, i64)> {
    a.iter()
        .filter_map(|g| {
            let v = g.fmla.split_whitespace().nth(1)?.parse::<i64>().ok()?;
            Some((g.name.clone(), v))
        })
        .collect()
}

fn has_text(sp: &Sp) -> bool {
    sp.text
        .as_ref()
        .map(|t| {
            t.paragraphs
                .iter()
                .any(|p| p.runs.iter().any(|r| !r.text.trim().is_empty()))
        })
        .unwrap_or(false)
}

/// Geometry of a shape `w × h` px. Without a geometry: a rectangle for a picture, nothing else.
fn geometry_of(g: Option<&Geometry>, w: f32, h: f32, is_picture: bool) -> ShapeGeom {
    match g {
        Some(Geometry::Preset { name, adjust }) => preset(name, w, h, &adjusts(adjust))
            .unwrap_or_else(|| {
                if is_picture {
                    crate::geom::rect()
                } else {
                    ShapeGeom::default()
                }
            }),
        Some(Geometry::Custom(c)) => custom(c, w, h),
        None => {
            if is_picture {
                crate::geom::rect()
            } else {
                ShapeGeom::default()
            }
        }
    }
}

/// First value set wins, field by field.
fn merge_line(top: &Line, lower: &Line) -> Line {
    macro_rules! pick {
        ($f:ident) => {
            top.$f.clone().or_else(|| lower.$f.clone())
        };
    }
    Line {
        w: pick!(w),
        cap: pick!(cap),
        cmpd: pick!(cmpd),
        fill: pick!(fill),
        dash: pick!(dash),
        join: pick!(join),
        head_end: pick!(head_end),
        tail_end: pick!(tail_end),
    }
}

/// Fill and line of one shape, resolved.
struct Style {
    fill: Option<Paint>,
    /// The fill must not turn with the shape (`rotWithShape="0"`).
    fixed_fill: bool,
    line: Option<Stroke>,
}

/// What one leaf shape draws besides fill and line.
#[derive(Clone, Copy)]
enum Leaf<'a> {
    Shape {
        text: bool,
    },
    /// Picture blip.
    Picture(&'a Blip),
    /// Connector: `(id, site)` of the shapes its ends are attached to.
    Connector {
        st: Option<(u32, u32)>,
        end: Option<(u32, u32)>,
    },
}

struct Painter<'a> {
    theme: &'a Theme,
    map: &'a ColorMap,
    dl: DisplayList,
    layout: Option<&'a Layout>,
    master: Option<&'a Master>,
    /// Top-level shapes of the slide, searched for the shapes a connector is attached to.
    roots: &'a [Shape],
    skips: Vec<&'static str>,
    /// Text of the layer being drawn, taken out one shape at a time.
    texts: Vec<TextBox>,
    /// Tables of the slide.
    tables: Vec<TableBox>,
    /// Chart frames seen so far (the index of the next one in the chart layout list).
    charts: u32,
}

impl<'a> Painter<'a> {
    fn rgba(&self, c: &Color, ph: Option<Rgba>) -> Rgba {
        c.resolve(&ColorContext {
            theme: self.theme,
            map: self.map,
            ph_color: ph,
        })
    }

    fn skip(&mut self, reason: &'static str) {
        if !self.skips.contains(&reason) {
            self.skips.push(reason);
            self.dl.cmds.push(Cmd::Skip(reason));
        }
    }

    /// `p:bg` of the slide, else the layout's, else the master's, over the whole slide.
    fn background(&mut self, ctx: &SlideContext, w: f32, h: f32) {
        let bg = ctx
            .slide
            .common
            .background
            .as_ref()
            .or(ctx
                .layout
                .as_ref()
                .and_then(|l| l.common.background.as_ref()))
            .or(ctx
                .master
                .as_ref()
                .and_then(|m| m.common.background.as_ref()));
        let (fill, ph): (Option<Fill>, Option<Rgba>) = match bg {
            None => return,
            Some(Background::Fill(f)) => (Some(f.clone()), None),
            Some(Background::Ref { idx, color }) => {
                let ph = color.as_ref().map(|c| self.rgba(c, None));
                let f = if *idx >= 1 {
                    self.theme.format.bg_fills.get((*idx - 1) as usize).cloned()
                } else {
                    None
                };
                (f, ph)
            }
        };
        let Some(f) = fill else { return };
        let paint = self.paint(&f, ph, w, h).map(|(p, _)| p);
        self.dl.cmds.push(Cmd::Rect {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            },
            paint,
            stroke: None,
        });
    }

    /// `parent` maps the shapes' px to the slide, `unit` is their model units per px: a
    /// group's children are written in the group's child units, which the group's matrix scales.
    fn shapes(
        &mut self,
        list: &[Shape],
        parent: &Mat,
        group: Option<&Fill>,
        slide_layer: bool,
        unit: f32,
    ) {
        for s in list {
            match s {
                Shape::Group(g) => {
                    if g.base.hidden {
                        if slide_layer {
                            self.charts += count_charts(&g.children);
                        }
                        continue;
                    }
                    let m = g
                        .base
                        .props
                        .xfrm
                        .as_ref()
                        .map(|x| Mat::group(&box_xfrm(x, unit)).then(parent))
                        .unwrap_or(*parent);
                    let fill = match g.base.props.fill.as_ref() {
                        Some(Fill::Group) | None => group,
                        f => f,
                    };
                    self.shapes(&g.children, &m, fill, slide_layer, 1.0);
                }
                Shape::Sp(sp) => self.leaf(
                    &sp.base,
                    parent,
                    group,
                    slide_layer,
                    unit,
                    Leaf::Shape { text: has_text(sp) },
                ),
                Shape::Pic(pic) => match pic.blip.as_ref() {
                    Some(b) => self.leaf(
                        &pic.base,
                        parent,
                        group,
                        slide_layer,
                        unit,
                        Leaf::Picture(b),
                    ),
                    None => self.skip("image-missing"),
                },
                Shape::Cxn(c) => self.leaf(
                    &c.base,
                    parent,
                    group,
                    slide_layer,
                    unit,
                    Leaf::Connector {
                        st: c.st_cxn,
                        end: c.end_cxn,
                    },
                ),
                Shape::Frame(f) => match &f.content {
                    FrameContent::Table(_) => {
                        if !f.base.hidden {
                            self.table(f.base.id, slide_layer, parent);
                        }
                    }
                    FrameContent::Chart { .. } => self.chart(f, parent, slide_layer, unit),
                    FrameContent::Other { .. } => {
                        if !f.base.hidden {
                            self.skip("frame");
                        }
                    }
                },
                Shape::Unknown { .. } => self.skip("unknown"),
            }
        }
    }

    /// One shape that is not a group: transform, picture, fill, line.
    fn leaf(
        &mut self,
        base: &ShapeBase,
        parent: &Mat,
        group: Option<&Fill>,
        slide_layer: bool,
        unit: f32,
        kind: Leaf,
    ) {
        if base.hidden {
            return;
        }
        // Placeholders are drawn on the slide only, and only with text (like the text side).
        if base.ph.is_some() && (!slide_layer || !matches!(kind, Leaf::Shape { text: true })) {
            return;
        }
        let inh = if slide_layer {
            base.ph
                .as_ref()
                .map(|p| inherited(p, self.layout, self.master))
                .unwrap_or_default()
        } else {
            Inherited::default()
        };
        let Some(x) = effective_xfrm(base, &inh) else {
            // No geometry: the text side placed the text anyway.
            self.text_of(base.id, &kind);
            return;
        };
        let (w, h) = (x.ext_cx as f32 / unit, x.ext_cy as f32 / unit);
        if w <= 0.0 && h <= 0.0 {
            self.text_of(base.id, &kind);
            return;
        }
        let mut bx = box_xfrm(&x, unit);
        let connector = matches!(kind, Leaf::Connector { .. });
        let mut geom = geometry_of(
            effective_geometry(base, &inh).as_ref(),
            w,
            h,
            matches!(kind, Leaf::Picture(_)),
        );
        if let Leaf::Connector { st, end } = kind {
            // A connector box written without flips is turned towards the shapes it joins.
            if !x.flip_h && !x.flip_v && x.rot == 0 {
                if let Some((fh, fv)) = self.connector_flips(st, end) {
                    bx.flip_h = fh;
                    bx.flip_v = fv;
                }
            }
            let point = geom
                .bounds()
                .map(|(lo, hi)| hi.x - lo.x < 0.01 && hi.y - lo.y < 0.01)
                .unwrap_or(false);
            if point && h > 0.0 {
                // A line between two points one above the other: the preset collapses; draw it.
                let mut path = Path::default();
                path.move_to(Pt::default());
                path.line_to(Pt { x: 0.0, y: h });
                geom = ShapeGeom {
                    paths: vec![SubPath {
                        path,
                        fill: FillMode::None,
                        stroke: true,
                    }],
                    ..ShapeGeom::default()
                };
            }
        }
        let tf = Mat::shape(&bx).then(parent);
        self.dl.cmds.push(Cmd::Transform(tf));
        if base.props.has_effects {
            self.skip("effects");
        }
        let mut st = self.style(base, &inh, group, connector, w, h);
        // Strokes are drawn in slide px (`pptx-draw.ts`), so a group's scale does not touch a
        // line's weight: it keeps the declared one, as PowerPoint does.
        if st.fixed_fill {
            if let Some(p) = &mut st.fill {
                fix_fill(p, parent, &bx);
            }
        }
        if let Leaf::Picture(blip) = kind {
            self.picture(blip, &geom, w, h);
        }
        let fill = !matches!(kind, Leaf::Picture(_));
        self.draw_fill(&geom, &st, fill);
        // fill, then text, then the line
        if self.text_of(base.id, &kind) {
            self.dl.cmds.push(Cmd::Transform(tf));
        }
        self.draw_line(&geom, &st);
    }

    /// The laid-out text of shape `id` of this layer, drawn. True when something was drawn.
    fn text_of(&mut self, id: u32, kind: &Leaf) -> bool {
        if !matches!(kind, Leaf::Shape { .. }) {
            return false;
        }
        let Some(i) = self.texts.iter().position(|t| t.shape_id == id) else {
            return false;
        };
        let t = self.texts.remove(i);
        let n = self.dl.cmds.len();
        text::body(&mut self.dl.cmds, &t.body, &t.rect, &Mat::IDENTITY);
        self.dl.cmds.len() > n
    }

    /// A table frame of the slide, from the layout done up front.
    fn table(&mut self, id: u32, slide_layer: bool, parent: &Mat) {
        let at = self.tables.iter().position(|t| t.shape_id == id);
        match at {
            Some(i) if slide_layer && *parent == Mat::IDENTITY => {
                let t = self.tables.remove(i);
                table::emit(&mut self.dl.cmds, &t);
            }
            _ => self.skip("table"),
        }
    }

    /// A chart frame: its place in the display list is a slot the chart drawer fills.
    fn chart(&mut self, f: &GraphicFrame, parent: &Mat, slide_layer: bool, unit: f32) {
        if !slide_layer {
            if !f.base.hidden {
                self.skip("chart");
            }
            return;
        }
        let inh = f
            .base
            .ph
            .as_ref()
            .map(|p| inherited(p, self.layout, self.master))
            .unwrap_or_default();
        let Some(x) = f.xfrm.or_else(|| effective_xfrm(&f.base, &inh)) else {
            return;
        };
        let (w, h) = (x.ext_cx as f32 / unit, x.ext_cy as f32 / unit);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let index = self.charts;
        self.charts += 1;
        if f.base.hidden {
            return;
        }
        let tf = Mat::shape(&box_xfrm(&x, unit)).then(parent);
        self.dl.cmds.push(Cmd::Transform(tf));
        self.dl.cmds.push(Cmd::Chart {
            index,
            id: f.base.id,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            },
        });
    }

    /// Fill and line of one shape: its own `spPr`, then the `p:style` theme references, then
    /// (placeholders) the layout's and the master's, then the enclosing group's fill.
    fn style(
        &mut self,
        base: &ShapeBase,
        inh: &Inherited,
        group: Option<&Fill>,
        connector: bool,
        w: f32,
        h: f32,
    ) -> Style {
        let refs = base.style.as_deref();
        let mut own = base.props.fill.clone();
        let mut theme_fill = None;
        if own.is_none() {
            match refs.and_then(|s| s.fill_ref.as_ref()) {
                Some(r) if r.idx >= 1 => {
                    let fills = &self.theme.format.fills;
                    if !fills.is_empty() {
                        let f = &fills[(r.idx - 1) as usize % fills.len()];
                        let ph = r.color.as_ref().map(|c| self.rgba(c, None));
                        theme_fill = self.paint(f, ph, w, h);
                    }
                }
                // `idx="0"`: no fill unless the shape sets its own.
                Some(_) => own = Some(Fill::None),
                None => {}
            }
        }
        if own.is_none() {
            let inherited = |s: &Shape| s.base().and_then(|b| b.props.fill.clone());
            own = inh
                .layout
                .and_then(inherited)
                .or_else(|| inh.master.and_then(inherited));
        }
        if matches!(own, Some(Fill::Group)) || (own.is_none() && group.is_some()) {
            own = group.cloned();
        }
        let mut fixed_fill = false;
        let fill = match &own {
            Some(f) => {
                fixed_fill = match f {
                    Fill::Gradient { rot_with_shape, .. } => !*rot_with_shape,
                    Fill::Blip(b) => !b.rot_with_shape,
                    _ => false,
                };
                self.paint(f, None, w, h).map(|(p, _)| p)
            }
            None => theme_fill.map(|(p, _)| p),
        };
        Style {
            fill,
            fixed_fill,
            line: self.line(base, inh, refs, connector, w, h),
        }
    }

    /// `a:ln`: own fields, then the `lnRef` theme line, then the layout's and the master's.
    /// `idx="0"` means no line. A connector without any line colour gets a hairline.
    fn line(
        &mut self,
        base: &ShapeBase,
        inh: &Inherited,
        refs: Option<&ShapeStyle>,
        connector: bool,
        w: f32,
        h: f32,
    ) -> Option<Stroke> {
        let mut own = base.props.line.clone();
        let mut theme_line = None;
        if let Some(r) = refs.and_then(|s| s.ln_ref.as_ref()) {
            let lines = &self.theme.format.lines;
            if r.idx >= 1 && !lines.is_empty() {
                let t = &lines[(r.idx - 1) as usize % lines.len()];
                let ph = r.color.as_ref().map(|c| self.rgba(c, None));
                theme_line = t
                    .fill
                    .as_ref()
                    .and_then(|f| self.paint(f, ph, w, h))
                    .map(|(p, _)| p);
                let rest = Line {
                    fill: None,
                    ..t.clone()
                };
                own = Some(match own {
                    Some(o) => merge_line(&o, &rest),
                    None => rest,
                });
            } else if r.idx < 1 && own.is_none() {
                own = Some(Line {
                    fill: Some(Fill::None),
                    ..Line::default()
                });
            }
        }
        for lower in [inh.layout, inh.master].into_iter().flatten() {
            let inherited = lower.base().and_then(|b| b.props.line.clone());
            if let (Some(o), Some(l)) = (own.clone(), inherited) {
                own = Some(merge_line(&o, &l));
            }
        }
        let own = own?;
        let paint = match own.fill.as_ref() {
            Some(f) => self.paint(f, None, w, h).map(|(p, _)| p)?,
            None => match theme_line {
                Some(p) => p,
                None if connector => solid(Rgba::rgb(0, 0, 0)),
                None => return None,
            },
        };
        Some(Stroke {
            width: own.w.unwrap_or(9525).max(0) as f32 / EMU_PX,
            paint,
            dash: own.dash.clone(),
            cap: own.cap.clone().unwrap_or_else(|| "butt".to_string()),
            join: own.join.clone(),
            head: own.head_end.clone(),
            tail: own.tail_end.clone(),
        })
    }

    /// `p:blipFill` of a picture: the image over the shape box, clipped to the geometry.
    fn picture(&mut self, blip: &Blip, geom: &ShapeGeom, w: f32, h: f32) {
        let Some(part) = blip.part.as_deref() else {
            self.skip("image-missing");
            return;
        };
        let clip = geom.to_svg();
        // A plain rectangle needs no clip; its corners are the box's.
        let plain = matches!(
            geom.paths.as_slice(),
            [SubPath {
                path: Path { segs, .. },
                fill: FillMode::Norm,
                ..
            }] if matches!(
                segs.as_slice(),
                [Seg::Move(a), Seg::Line(b), Seg::Line(c), Seg::Line(d), Seg::Close]
                if near2(a, 0.0, 0.0) && near2(b, w, 0.0) && near2(c, w, h) && near2(d, 0.0, h)
            )
        );
        if !plain {
            if clip.is_empty() {
                return;
            }
            self.dl.cmds.push(Cmd::Save);
            self.dl.cmds.push(Cmd::Clip(clip));
        }
        let crop = blip.src_rect.map(|r| Rect {
            x: pct(r.l),
            y: pct(r.t),
            w: pct(r.r),
            h: pct(r.b),
        });
        let dst = match &blip.mode {
            BlipMode::Stretch(Some(r)) => Rect {
                x: pct(r.l) * w,
                y: pct(r.t) * h,
                w: (1.0 - pct(r.l) - pct(r.r)) * w,
                h: (1.0 - pct(r.t) - pct(r.b)) * h,
            },
            _ => Rect {
                x: 0.0,
                y: 0.0,
                w,
                h,
            },
        };
        let empty = |r: &Rect| r.w <= 0.0 || r.h <= 0.0;
        let gone = crop
            .as_ref()
            .map(|r| r.x + r.w >= 1.0 || r.y + r.h >= 1.0)
            .unwrap_or(false)
            || empty(&dst);
        if !gone {
            self.dl.cmds.push(Cmd::Image {
                media: part.to_string(),
                dst,
                src: crop,
                alpha: blip.alpha_mod_fix.map(pct).unwrap_or(1.0).clamp(0.0, 1.0),
            });
        }
        if !plain {
            self.dl.cmds.push(Cmd::Restore);
        }
    }

    /// Fill commands by path fill mode, then the stroke. Every filled path gets the shape
    /// fill; `lighten`/`darken` paths carry it with the luminance changed. The pairs are
    /// `lumMod`/`lumOff` (measured on the PowerPoint and LibreOffice renders; the tint and
    /// shade choices of the theme are the same pairs).
    fn draw_fill(&mut self, geom: &ShapeGeom, st: &Style, fill: bool) {
        if fill {
            if let Some(p) = &st.fill {
                let modes = [
                    (FillMode::Norm, 1.0, 0.0),
                    (FillMode::LightenLess, 0.8, 0.2),
                    (FillMode::Lighten, 0.6, 0.4),
                    (FillMode::DarkenLess, 0.8, 0.0),
                    (FillMode::Darken, 0.5, 0.0),
                ];
                for (mode, mul, off) in modes {
                    let d = geom.svg_where(|sp| sp.fill == mode);
                    if d.is_empty() {
                        continue;
                    }
                    let paint = if mul == 1.0 {
                        p.clone()
                    } else {
                        lumed(p, mul, off)
                    };
                    self.dl.cmds.push(Cmd::Fill { path: d, paint });
                }
            }
        }
    }

    fn draw_line(&mut self, geom: &ShapeGeom, st: &Style) {
        let Some(s) = &st.line else { return };
        let d = geom.stroke_svg();
        if !d.is_empty() {
            self.dl.cmds.push(Cmd::Stroke {
                path: d,
                stroke: s.clone(),
            });
        }
    }

    /// A fill as paint in the shape's box (`w × h`). The second value is the colour a
    /// solid fill resolved to. `None` for no fill.
    fn paint(
        &mut self,
        f: &Fill,
        ph: Option<Rgba>,
        w: f32,
        h: f32,
    ) -> Option<(Paint, Option<Rgba>)> {
        match f {
            Fill::None | Fill::Group => None,
            Fill::Solid(c) => {
                let c = self.rgba(c, ph);
                Some((solid(c), Some(c)))
            }
            // A pattern is drawn as its background colour and reported.
            Fill::Pattern { bg, .. } => {
                self.skip("pattern");
                let c = self.rgba(bg, ph);
                Some((solid(c), Some(c)))
            }
            Fill::Blip(b) => self.blip(b, w, h).map(|p| (p, None)),
            Fill::Gradient { stops, kind, .. } => {
                let g = self.gradient(stops, kind, ph, w, h);
                g.map(|p| (p, None))
            }
        }
    }

    /// Gradient in the shape's box. A linear axis is clockwise from `+x` on the slide (`5400000`
    /// runs top to bottom); unscaled it follows the box's own axes, scaled it spans the box's
    /// projection on the axis. A path gradient runs from the `fillToRect` focus to the edge.
    fn gradient(
        &mut self,
        stops: &[GradStop],
        kind: &Option<GradKind>,
        ph: Option<Rgba>,
        w: f32,
        h: f32,
    ) -> Option<Paint> {
        let stops: Vec<(f32, Rgba)> = stops
            .iter()
            .map(|s| (pct(s.pos).clamp(0.0, 1.0), self.rgba(&s.color, ph)))
            .collect();
        match stops.len() {
            0 => return None,
            1 => return Some(solid(stops[0].1)),
            _ => {}
        }
        match kind {
            Some(GradKind::Linear { ang, scaled }) => {
                let (cs, sn) = (
                    crate::geom::rad(*ang as f32).cos(),
                    crate::geom::rad(*ang as f32).sin(),
                );
                let (vx, vy) = if *scaled {
                    let l = (w * cs.abs() + h * sn.abs()) / 2.0;
                    (l * cs, l * sn)
                } else {
                    (w * cs / 2.0, h * sn / 2.0)
                };
                Some(Paint::Linear {
                    from: (w / 2.0 - vx, h / 2.0 - vy),
                    to: (w / 2.0 + vx, h / 2.0 + vy),
                    stops,
                })
            }
            Some(GradKind::Path { path, fill_to }) => {
                let (fl, fr, ft, fb) = (
                    pct(fill_to.l),
                    pct(fill_to.r),
                    pct(fill_to.t),
                    pct(fill_to.b),
                );
                let (fx, fy) = ((fl + 1.0 - fr) / 2.0 * w, (ft + 1.0 - fb) / 2.0 * h);
                let (rx, ry) = if path == "shape" {
                    let r = w.min(h) / 2.0;
                    (r, r)
                } else {
                    (fx.max(w - fx), fy.max(h - fy))
                };
                Some(Paint::Radial {
                    from: (fx, fy, 0.0),
                    to: (w / 2.0, h / 2.0, rx, ry),
                    stops,
                    square: path == "rect",
                })
            }
            None => Some(Paint::Linear {
                from: (w / 2.0, h),
                to: (w / 2.0, 0.0),
                stops,
            }),
        }
    }

    /// A picture fill: stretched over the box (or its `fillRect`), or tiled.
    fn blip(&mut self, b: &Blip, w: f32, h: f32) -> Option<Paint> {
        let part = b.part.as_deref()?;
        let alpha = b.alpha_mod_fix.map(pct).unwrap_or(1.0).clamp(0.0, 1.0);
        let crop = b.src_rect.map(|r| Rect {
            x: pct(r.l),
            y: pct(r.t),
            w: pct(r.r),
            h: pct(r.b),
        });
        Some(match &b.mode {
            BlipMode::Stretch(Some(r)) => Paint::Image {
                media: part.to_string(),
                dst: Rect {
                    x: pct(r.l) * w,
                    y: pct(r.t) * h,
                    w: (1.0 - pct(r.l) - pct(r.r)) * w,
                    h: (1.0 - pct(r.t) - pct(r.b)) * h,
                },
                src: crop,
                alpha,
            },
            BlipMode::Stretch(None) => Paint::Image {
                media: part.to_string(),
                dst: Rect {
                    x: 0.0,
                    y: 0.0,
                    w,
                    h,
                },
                src: crop,
                alpha,
            },
            BlipMode::Tile(t) => Paint::Tiled {
                media: part.to_string(),
                alpha,
                tile: Tile {
                    x: t.tx as f32 / EMU_PX,
                    y: t.ty as f32 / EMU_PX,
                    sx: if t.sx > 0 { pct(t.sx) } else { 1.0 },
                    sy: if t.sy > 0 { pct(t.sy) } else { 1.0 },
                    flip: t.flip.clone(),
                },
            },
        })
    }

    /// The shape `id` on the slide: its matrix from local px to slide px, its geometry and box.
    fn locate(
        &self,
        shapes: &[Shape],
        parent: &Mat,
        id: u32,
        unit: f32,
    ) -> Option<(Mat, ShapeGeom, f32, f32)> {
        for s in shapes {
            match s {
                Shape::Group(g) => {
                    if let Some(m) = g
                        .base
                        .props
                        .xfrm
                        .as_ref()
                        .map(|x| Mat::group(&box_xfrm(x, unit)).then(parent))
                    {
                        if let Some(r) = self.locate(&g.children, &m, id, 1.0) {
                            return Some(r);
                        }
                    }
                }
                _ => {
                    let b = s.base()?;
                    if b.id == id {
                        let bx = box_xfrm(b.props.xfrm.as_ref()?, unit);
                        let (w, h) = (bx.ext_cx, bx.ext_cy);
                        let geom = geometry_of(
                            b.props.geometry.as_ref(),
                            w,
                            h,
                            matches!(s, Shape::Pic(_)),
                        );
                        return Some((Mat::shape(&bx).then(parent), geom, w, h));
                    }
                }
            }
        }
        None
    }

    /// Flips that turn a connector towards the shapes its ends are attached to: the start of
    /// the preset path leaves its shape outwards, the end arrives at its shape from outside.
    fn connector_flips(
        &self,
        st: Option<(u32, u32)>,
        end: Option<(u32, u32)>,
    ) -> Option<(bool, bool)> {
        let (mut flip_h, mut flip_v): (Option<bool>, Option<bool>) = (None, None);
        for (start, site) in [(true, st), (false, end)] {
            let Some((id, idx)) = site else {
                continue;
            };
            let (m, g, w, h) = self.locate(self.roots, &Mat::IDENTITY, id, ROOT_UNIT)?;
            let Some(site) = g.sites.get(idx as usize) else {
                continue;
            };
            // Outward direction of the site in slide space.
            let (lx, ly) = (site.1.x - w / 2.0, site.1.y - h / 2.0);
            if lx.abs() < 1e-3 && ly.abs() < 1e-3 {
                continue;
            }
            let (dx, dy) = (m.a * lx + m.c * ly, m.b * lx + m.d * ly);
            let (h_flip, v_flip) = if start {
                (dx < 0.0, dy < 0.0)
            } else {
                (dx > 0.0, dy > 0.0)
            };
            if dx.abs() >= dy.abs() {
                if flip_h.is_none() {
                    flip_h = Some(h_flip);
                }
            } else if flip_v.is_none() {
                flip_v = Some(v_flip);
            }
        }
        if flip_h.is_none() && flip_v.is_none() {
            return None;
        }
        Some((flip_h.unwrap_or(false), flip_v.unwrap_or(false)))
    }
}

fn near2(p: &Pt, x: f32, y: f32) -> bool {
    (p.x - x).abs() < 1e-3 && (p.y - y).abs() < 1e-3
}

/// A colour with its HSL lightness scaled by `mul` and raised by `off` (alpha kept).
fn lumed_one(c: Rgba, mul: f32, off: f32) -> Rgba {
    let (h, sat, l) = crate::color::rgb_to_hsl(
        f64::from(c.r) / 255.0,
        f64::from(c.g) / 255.0,
        f64::from(c.b) / 255.0,
    );
    let ch = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let (r, g, b) = crate::color::hsl_to_rgb(
        h,
        sat,
        (l * f64::from(mul) + f64::from(off)).clamp(0.0, 1.0),
    );
    Rgba {
        r: ch(r),
        g: ch(g),
        b: ch(b),
        a: c.a,
    }
}

/// `lumMod`/`lumOff` on a paint. A gradient keeps its ramp; only its first stop changes.
fn lumed(p: &Paint, mul: f32, off: f32) -> Paint {
    let first = |stops: &[(f32, Rgba)]| {
        let mut s = stops.to_vec();
        if let Some(f) = s.first_mut() {
            f.1 = lumed_one(f.1, mul, off);
        }
        s
    };
    match p {
        Paint::Solid(c) => Paint::Solid(lumed_one(*c, mul, off)),
        Paint::Linear { from, to, stops } => Paint::Linear {
            from: *from,
            to: *to,
            stops: first(stops),
        },
        Paint::Radial {
            from,
            to,
            stops,
            square,
        } => Paint::Radial {
            from: *from,
            to: *to,
            stops: first(stops),
            square: *square,
        },
        other => other.clone(),
    }
}

/// `rotWithShape="0"`: the gradient keeps the direction it had before the shape was turned
/// or flipped. The box without flip and rotation, read in the shape's own space.
fn fix_fill(p: &mut Paint, parent: &Mat, bx: &Box) {
    let Some(inv) = Mat::shape(bx).inverse() else {
        return;
    };
    let u = parent.then(&Mat::translate(bx.off_x, bx.off_y)).then(&inv);
    let map = |x: f32, y: f32| {
        let q = u.apply(&Pt { x, y });
        (q.x, q.y)
    };
    match p {
        Paint::Linear { from, to, .. } => {
            *from = map(from.0, from.1);
            *to = map(to.0, to.1);
        }
        Paint::Radial { from, to, .. } => {
            *from = {
                let (x, y) = map(from.0, from.1);
                (x, y, from.2)
            };
            let (x, y) = map(to.0, to.1);
            *to = (x, y, to.2, to.3);
        }
        _ => {}
    }
}

/// Chart frames below `shapes` that the chart layout list has a place for.
fn count_charts(shapes: &[Shape]) -> u32 {
    shapes
        .iter()
        .map(|s| match s {
            Shape::Group(g) => count_charts(&g.children),
            Shape::Frame(f) if matches!(f.content, FrameContent::Chart { .. }) => {
                f.xfrm.is_some_and(|x| x.ext_cx > 0 && x.ext_cy > 0) as u32
            }
            _ => 0,
        })
        .sum()
}
