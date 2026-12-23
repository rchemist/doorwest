//! Charts of one slide: finds every chart frame (through groups), works out its box in slide
//! pixels, parses the chart part and lays it out. A chart that cannot be read yields an empty
//! layout with a `Skip`, never an error: one bad chart must not stop the slide.
use super::layout::layout;
use super::model;
use super::out::{to_json, ChartLayout, Item};
use super::style::Env;
use crate::deck::{Deck, SlideContext};
use crate::error::Result;
use crate::model::shape::{FrameContent, Shape, Xfrm};
use crate::model::theme::ColorMap;
use crate::style::{effective_color_map, effective_xfrm, inherited};
use crate::text::json::n as num;
use crate::text::measure::Measurer;
use crate::text::slide::BoxPx;

const EMU_PER_PX: f64 = 9525.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ChartBox {
    pub shape_id: u32,
    pub name: String,
    pub rect: BoxPx,
    pub layout: ChartLayout,
}

/// Axis-aligned map from a group's child space to its parent (EMU).
#[derive(Clone, Copy)]
struct Map {
    sx: f64,
    sy: f64,
    ox: f64,
    oy: f64,
}

impl Map {
    const ID: Map = Map {
        sx: 1.0,
        sy: 1.0,
        ox: 0.0,
        oy: 0.0,
    };
    fn child(&self, g: &Xfrm) -> Map {
        let sx = if g.ch_ext_cx != 0 {
            g.ext_cx as f64 / g.ch_ext_cx as f64
        } else {
            1.0
        };
        let sy = if g.ch_ext_cy != 0 {
            g.ext_cy as f64 / g.ch_ext_cy as f64
        } else {
            1.0
        };
        let (ox, oy) = (
            g.off_x as f64 - g.ch_off_x as f64 * sx,
            g.off_y as f64 - g.ch_off_y as f64 * sy,
        );
        Map {
            sx: self.sx * sx,
            sy: self.sy * sy,
            ox: self.ox + self.sx * ox,
            oy: self.oy + self.sy * oy,
        }
    }
}

fn walk(
    deck: &Deck,
    ctx: &SlideContext,
    env: &Env,
    shapes: &[Shape],
    map: &Map,
    out: &mut Vec<ChartBox>,
) {
    for s in shapes {
        match s {
            Shape::Group(g) => {
                let m = match &g.base.props.xfrm {
                    Some(x) => map.child(x),
                    None => *map,
                };
                walk(deck, ctx, env, &g.children, &m, out);
            }
            Shape::Frame(f) => {
                let FrameContent::Chart { part, .. } = &f.content else {
                    continue;
                };
                let inh = f
                    .base
                    .ph
                    .as_ref()
                    .map(|ph| inherited(ph, ctx.layout.as_deref(), ctx.master.as_deref()))
                    .unwrap_or_default();
                let Some(x) = f.xfrm.or_else(|| effective_xfrm(&f.base, &inh)) else {
                    continue;
                };
                let (w, h) = (x.ext_cx as f64 * map.sx, x.ext_cy as f64 * map.sy);
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                let rect = BoxPx {
                    x: (map.ox + map.sx * x.off_x as f64) / EMU_PER_PX,
                    y: (map.oy + map.sy * x.off_y as f64) / EMU_PER_PX,
                    w: w / EMU_PER_PX,
                    h: h / EMU_PER_PX,
                    rot_deg: 0.0,
                    flip_h: false,
                    flip_v: false,
                };
                let layout = match part
                    .as_deref()
                    .map(|p| chart_layout(deck, p, rect.w, rect.h, env))
                {
                    Some(Ok(l)) => l,
                    Some(Err(e)) => empty(rect.w, rect.h, format!("chart unreadable: {e}")),
                    None => empty(rect.w, rect.h, "chart part missing".into()),
                };
                out.push(ChartBox {
                    shape_id: f.base.id,
                    name: f.base.name.clone(),
                    rect,
                    layout,
                });
            }
            _ => {}
        }
    }
}

fn empty(w: f64, h: f64, why: String) -> ChartLayout {
    ChartLayout {
        width: w,
        height: h,
        plot: None,
        items: vec![Item::Skip(why)],
    }
}

fn chart_layout(deck: &Deck, part: &str, w: f64, h: f64, env: &Env) -> Result<ChartLayout> {
    let bytes = deck.part(part)?;
    let cs = model::parse_bytes(&bytes)?;
    Ok(layout(&cs, w, h, env))
}

/// Laid-out charts of slide `i`, in drawing order.
pub fn layout_slide_charts(deck: &Deck, i: usize, m: &dyn Measurer) -> Result<Vec<ChartBox>> {
    let ctx = deck.slide_context(i)?;
    let map: ColorMap = effective_color_map(
        ctx.slide.color_map_override.as_ref(),
        ctx.layout
            .as_ref()
            .and_then(|l| l.color_map_override.as_ref()),
        ctx.master
            .as_ref()
            .map(|m| &m.color_map)
            .unwrap_or(&ColorMap::default_map()),
    );
    let env = Env {
        theme: &ctx.theme,
        map: &map,
        m,
    };
    let mut out = Vec::new();
    walk(
        deck,
        &ctx,
        &env,
        &ctx.slide.common.shapes,
        &Map::ID,
        &mut out,
    );
    Ok(out)
}

/// `[{"id":..,"name":..,"x":..,"y":..,"w":..,"h":..,"chart":{..}}, ...]`
pub fn to_json_list(boxes: &[ChartBox]) -> String {
    let mut o = String::from("[");
    for (k, b) in boxes.iter().enumerate() {
        if k > 0 {
            o.push(',');
        }
        o.push_str("{\"id\":");
        o.push_str(&b.shape_id.to_string());
        for (k, v) in [
            ("x", b.rect.x),
            ("y", b.rect.y),
            ("w", b.rect.w),
            ("h", b.rect.h),
        ] {
            o.push_str(",\"");
            o.push_str(k);
            o.push_str("\":");
            num(&mut o, v);
        }
        o.push_str(",\"chart\":");
        o.push_str(&to_json(&b.layout));
        o.push('}');
    }
    o.push(']');
    o
}
