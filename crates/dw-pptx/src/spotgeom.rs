//! What the screen needs next to the drawing: where each editable spot sits (for tap → spot) and
//! the laid-out text lines of a slide (for find rectangles). Both are plain JSON of the same
//! layout the display list is drawn from, so a rectangle lands on the glyphs it names.
//!
//! Every text body is given with a matrix `m` from its layout space (origin at the body's
//! top-left corner, the space `text::layout` positions lines in) to slide px. The webview
//! inverts `m` to test a tap and applies it to turn a run's x range into a slide rectangle.
use crate::deck::Deck;
use crate::edit::{Spot, SpotKind};
use crate::error::Result;
use crate::model::shape::{FrameContent, Shape, Xfrm};
use crate::model::text::{Paragraph, TextBody};
use crate::table::{layout_slide_tables_ctx, TableBox};
use crate::text::json::{n as num, s as jstr};
use crate::text::layout::{LaidOutBody, LayoutOpts};
use crate::text::measure::Measurer;
use crate::text::resolve::EMU_PER_PX;
use crate::text::slide::{layout_context, layout_layer_text, BoxPx, Layer, TextBox};

/// 2D affine `(x, y) → (a·x + c·y + e, b·x + d·y + f)`.
type Aff = [f64; 6];
const ID: Aff = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `outer ∘ inner`: a point goes through `inner` first.
fn compose(o: &Aff, i: &Aff) -> Aff {
    [
        o[0] * i[0] + o[2] * i[1],
        o[1] * i[0] + o[3] * i[1],
        o[0] * i[2] + o[2] * i[3],
        o[1] * i[2] + o[3] * i[3],
        o[0] * i[4] + o[2] * i[5] + o[4],
        o[1] * i[4] + o[3] * i[5] + o[5],
    ]
}

fn trans(x: f64, y: f64) -> Aff {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

fn rot(deg: f64) -> Aff {
    let (s, c) = deg.to_radians().sin_cos();
    [c, s, -s, c, 0.0, 0.0]
}

/// Layout space of a body → slide: centre on the origin, turn the body (vertical text), turn the
/// box (a vertical flip reads as 180°), move to the box centre, then `outer`. Same chain as
/// `render::text::body`.
fn body_aff(b: &BoxPx, body: &LaidOutBody, outer: &Aff) -> Aff {
    let theta = b.rot_deg + if b.flip_v { 180.0 } else { 0.0 };
    let m = compose(
        &rot(body.rotation as f64),
        &trans(-body.width / 2.0, -body.height / 2.0),
    );
    let m = compose(&rot(theta), &m);
    let m = compose(&trans(b.x + b.w / 2.0, b.y + b.h / 2.0), &m);
    compose(outer, &m)
}

/// A table frame's own transform: flips and rotation around the frame's centre (cell rectangles
/// are slide px with the frame's offset already in them).
fn frame_aff(x: Option<&Xfrm>) -> Aff {
    let Some(x) = x else { return ID };
    let px = |v: i64| v as f64 / EMU_PER_PX;
    let (cx, cy) = (
        px(x.off_x) + px(x.ext_cx) / 2.0,
        px(x.off_y) + px(x.ext_cy) / 2.0,
    );
    let fl = [
        if x.flip_h { -1.0 } else { 1.0 },
        0.0,
        0.0,
        if x.flip_v { -1.0 } else { 1.0 },
        0.0,
        0.0,
    ];
    let m = compose(
        &rot(x.rot as f64 / 60000.0),
        &compose(&fl, &trans(-cx, -cy)),
    );
    compose(&trans(cx, cy), &m)
}

fn arr(out: &mut String, m: &[f64]) {
    out.push('[');
    for (i, v) in m.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        num(out, *v);
    }
    out.push(']');
}

/// Paragraph text with line breaks as spaces (what the edit field shows).
fn flat(p: &Paragraph) -> String {
    p.text().replace('\n', " ")
}

fn cell_flat(b: &TextBody) -> String {
    b.paragraphs.iter().map(flat).collect::<Vec<_>>().join("\n")
}

/// The caption of a paragraph: the words before a colon, else a short paragraph just above.
fn para_hint(text: &str, prev: Option<&str>) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for k in 1..=20usize {
        match chars.get(k) {
            Some(':') | Some('：') => return Some(chars[..k].iter().collect()),
            Some(_) => {}
            None => break,
        }
    }
    let p = prev?.trim();
    (!p.is_empty() && p.chars().count() <= 12).then(|| p.to_string())
}

fn find_shape(shapes: &[Shape], id: u32) -> Option<&Shape> {
    shapes.iter().find_map(|s| {
        if s.base().map(|b| b.id) == Some(id) {
            return Some(s);
        }
        match s {
            Shape::Group(g) => find_shape(&g.children, id),
            _ => None,
        }
    })
}

/// Band of paragraph `p` in the layout space of `body`: `[x1, x2, y1, y2]`.
fn band(body: &LaidOutBody, p: usize) -> [f64; 4] {
    let (x1, x2) = (
        body.inset[0],
        (body.width - body.inset[2]).max(body.inset[0] + 1.0),
    );
    let mut ys: Option<(f64, f64)> = None;
    for l in body.lines.iter().filter(|l| l.para == p) {
        let (a, b) = (l.y, l.y + l.height);
        ys = Some(ys.map_or((a, b), |(c, d)| (c.min(a), d.max(b))));
    }
    let (y1, y2) = ys.unwrap_or((
        body.inset[1],
        (body.height - body.inset[3]).max(body.inset[1] + 1.0),
    ));
    [x1, x2, y1, y2]
}

struct Entry<'a> {
    spot: &'a Spot,
    hint: Option<String>,
    multiline: bool,
    m: Aff,
    lw: f64,
    lh: f64,
    band: [f64; 4],
}

/// JSON array of the editable spots of slide `i` that have a place on the slide, in drawing
/// order (a tap goes to the last one it falls in):
/// `{id, kind, shapeId, name, text, locked, hint, multi, m, lw, lh, b:[x1,x2,y1,y2]}`.
/// A spot's rectangle is `b` in layout space; `m` maps layout space to slide px.
pub fn spots_json(deck: &Deck, i: usize, m: &dyn Measurer, opts: &LayoutOpts) -> Result<String> {
    let ctx = deck.slide_context(i)?;
    let spots = deck.spots(i)?;
    let texts = layout_context(deck, &ctx, m, opts);
    let tables = layout_slide_tables_ctx(deck, &ctx, m, opts);
    let slide = deck.slide(i)?;
    let mut entries: Vec<Entry> = Vec::new();
    for (k, sp) in spots.iter().enumerate() {
        match sp.cell {
            None => {
                let Some(tb) = texts.iter().find(|t| t.shape_id == sp.shape_id) else {
                    continue;
                };
                let Some(p) = sp
                    .id
                    .rsplit_once("/p")
                    .and_then(|(_, n)| n.parse::<usize>().ok())
                else {
                    continue;
                };
                let prev = (p > 0)
                    .then(|| k.checked_sub(1).and_then(|j| spots.get(j)))
                    .flatten()
                    .filter(|q| q.shape_id == sp.shape_id && q.cell.is_none())
                    .map(|q| q.text.replace('\n', " "));
                let text = sp.text.replace('\n', " ");
                entries.push(Entry {
                    spot: sp,
                    hint: para_hint(&text, prev.as_deref()),
                    multiline: false,
                    m: body_aff(&tb.rect, &tb.body, &ID),
                    lw: tb.body.width,
                    lh: tb.body.height,
                    band: band(&tb.body, p),
                });
            }
            Some((r, c)) => {
                let Some(t) = tables.iter().find(|t| t.shape_id == sp.shape_id) else {
                    continue;
                };
                let Some(cl) = t.layout.cells.iter().find(|x| x.row == r && x.col == c) else {
                    continue;
                };
                let frame = frame_aff(t.xfrm.as_ref());
                // The cell is the spot, not the text: its whole rectangle, unturned.
                let mm = compose(&frame, &trans(cl.rect.x, cl.rect.y));
                let hint = match find_shape(&slide.common.shapes, sp.shape_id) {
                    Some(Shape::Frame(f)) => match &f.content {
                        FrameContent::Table(tbl) => {
                            let label = |rr: usize, cc: usize| -> String {
                                tbl.rows
                                    .get(rr)
                                    .and_then(|row| row.cells.get(cc))
                                    .and_then(|x| x.text.as_ref())
                                    .map(|b| cell_flat(b).trim().to_string())
                                    .unwrap_or_default()
                            };
                            let left = if c > 0 {
                                label(r, c - 1)
                            } else {
                                String::new()
                            };
                            let top = if r > 0 { label(0, c) } else { String::new() };
                            [left, top].into_iter().find(|x| !x.is_empty())
                        }
                        _ => None,
                    },
                    _ => None,
                };
                entries.push(Entry {
                    spot: sp,
                    hint,
                    multiline: true,
                    m: mm,
                    lw: cl.rect.w,
                    lh: cl.rect.h,
                    band: [0.0, cl.rect.w, 0.0, cl.rect.h],
                });
            }
        }
    }
    let mut o = String::from("[");
    for (k, e) in entries.iter().enumerate() {
        if k > 0 {
            o.push(',');
        }
        let sp = e.spot;
        o.push_str("{\"id\":");
        jstr(&mut o, &sp.id);
        o.push_str(",\"kind\":");
        jstr(
            &mut o,
            match sp.kind {
                SpotKind::Shape => "shape",
                SpotKind::GroupChild => "group",
                SpotKind::Cell => "cell",
            },
        );
        o.push_str(&format!(",\"shapeId\":{},\"name\":", sp.shape_id));
        jstr(&mut o, &sp.shape_name);
        o.push_str(",\"text\":");
        let text = match (sp.cell, find_cell_text(&slide.common.shapes, sp)) {
            (Some(_), Some(t)) => t,
            _ => sp.text.replace('\n', " "),
        };
        jstr(&mut o, &text);
        o.push_str(&format!(",\"locked\":{},\"hint\":", sp.locked));
        match &e.hint {
            Some(h) => jstr(&mut o, h),
            None => o.push_str("null"),
        }
        o.push_str(&format!(",\"multi\":{},\"m\":", e.multiline));
        arr(&mut o, &e.m);
        o.push_str(",\"lw\":");
        num(&mut o, e.lw);
        o.push_str(",\"lh\":");
        num(&mut o, e.lh);
        o.push_str(",\"b\":");
        arr(&mut o, &e.band);
        o.push('}');
    }
    o.push(']');
    Ok(o)
}

/// A table cell's text with line breaks as spaces and paragraphs as lines.
fn find_cell_text(shapes: &[Shape], sp: &Spot) -> Option<String> {
    let (r, c) = sp.cell?;
    match find_shape(shapes, sp.shape_id)? {
        Shape::Frame(f) => match &f.content {
            FrameContent::Table(t) => t.rows.get(r)?.cells.get(c)?.text.as_ref().map(cell_flat),
            _ => None,
        },
        _ => None,
    }
}

fn lines_of(out: &mut Vec<String>, body: &LaidOutBody, m: &Aff, ms: &dyn Measurer) {
    for line in &body.lines {
        let runs: Vec<_> = line
            .runs
            .iter()
            .filter(|r| !r.bullet && r.image.is_none() && !r.text.is_empty())
            .collect();
        if runs.is_empty() {
            continue;
        }
        let mut o = String::from("{\"m\":");
        arr(&mut o, m);
        o.push_str(",\"r\":[");
        for (k, r) in runs.iter().enumerate() {
            if k > 0 {
                o.push(',');
            }
            let fm = ms.metrics(&r.font);
            o.push('[');
            jstr(&mut o, &r.text);
            for v in [
                r.x,
                r.width,
                r.letter_spacing,
                line.baseline - r.rise,
                fm.ascent,
                r.size_px * 0.24,
            ] {
                o.push(',');
                num(&mut o, v);
            }
            o.push(',');
            jstr(&mut o, &r.font);
            o.push(']');
        }
        o.push_str("]}");
        out.push(o);
    }
}

fn text_lines(out: &mut Vec<String>, boxes: &[TextBox], ms: &dyn Measurer) {
    for t in boxes {
        lines_of(out, &t.body, &body_aff(&t.rect, &t.body, &ID), ms);
    }
}

fn table_lines(out: &mut Vec<String>, tables: &[TableBox], ms: &dyn Measurer) {
    for t in tables {
        let frame = frame_aff(t.xfrm.as_ref());
        for c in &t.layout.cells {
            if let Some(b) = &c.text {
                let r = BoxPx {
                    x: c.rect.x,
                    y: c.rect.y,
                    w: c.rect.w,
                    h: c.rect.h,
                    rot_deg: 0.0,
                    flip_h: false,
                    flip_v: false,
                };
                lines_of(out, b, &body_aff(&r, b, &frame), ms);
            }
        }
    }
}

/// JSON array of the text lines of slide `i` that a search can match, in drawing order (master,
/// layout, slide shapes, tables): `{m, r:[[text, x, width, letterSpacing, baseline, ascent,
/// descent, font], …]}` with the runs' x and the baseline in the line's layout space and `m` from
/// there to slide px. Bullets and picture bullets are left out.
pub fn find_lines_json(
    deck: &Deck,
    i: usize,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Result<String> {
    let ctx = deck.slide_context(i)?;
    let mut lines = Vec::new();
    text_lines(
        &mut lines,
        &layout_layer_text(deck, &ctx, Layer::Master, m, opts),
        m,
    );
    text_lines(
        &mut lines,
        &layout_layer_text(deck, &ctx, Layer::Layout, m, opts),
        m,
    );
    text_lines(&mut lines, &layout_context(deck, &ctx, m, opts), m);
    table_lines(&mut lines, &layout_slide_tables_ctx(deck, &ctx, m, opts), m);
    Ok(format!("[{}]", lines.join(",")))
}
