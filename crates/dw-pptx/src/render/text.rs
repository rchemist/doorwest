//! Laid-out text → drawing commands: one `Text` per glyph run (plus highlight rectangles and
//! picture bullets), in the box space of the text body.
use super::{Cmd, Decor, Paint, Rect, TextRun};
use crate::geom::Mat;
use crate::text::layout::{GlyphRun, LaidOutBody, Line};
use crate::text::slide::BoxPx;

fn rot(deg: f64) -> Mat {
    let (s, c) = deg.to_radians().sin_cos();
    Mat {
        a: c as f32,
        b: s as f32,
        c: -s as f32,
        d: c as f32,
        e: 0.0,
        f: 0.0,
    }
}

/// Underline and strike segments of a run whose baseline is at `y`.
fn decor(r: &GlyphRun, y: f32) -> Vec<Decor> {
    let size = r.size_px as f32;
    let (x0, x1) = (r.x as f32, (r.x + r.width) as f32);
    let mut out = Vec::new();
    if let Some(u) = r.underline.as_deref() {
        let th = (size / 16.0).max(0.75) * if u.contains("eavy") { 2.0 } else { 1.0 };
        let dash = if u.contains("wavy") {
            3
        } else if u.contains("dash") || u.contains("Dash") {
            2
        } else if u.contains("dot") {
            1
        } else {
            0
        };
        let at = y + size * 0.12 + th / 2.0;
        out.push(Decor {
            x0,
            x1,
            y: at,
            w: th,
            dash,
        });
        if u == "dbl" || u == "wavyDbl" {
            out.push(Decor {
                x0,
                x1,
                y: at + th * 2.0,
                w: th,
                dash,
            });
        }
    }
    if let Some(s) = r.strike.as_deref() {
        let th = (size / 18.0).max(0.75);
        let at = y - size * 0.3;
        if s == "dblStrike" {
            for d in [-th, th] {
                out.push(Decor {
                    x0,
                    x1,
                    y: at + d,
                    w: th,
                    dash: 0,
                });
            }
        } else {
            out.push(Decor {
                x0,
                x1,
                y: at,
                w: th,
                dash: 0,
            });
        }
    }
    out
}

fn run_cmds(cmds: &mut Vec<Cmd>, r: &GlyphRun, line: &Line, upright_at: Option<f32>) {
    let (x, y) = match upright_at {
        // Upright glyph in turned text: the origin is the cell centre, set by the caller.
        Some(off) => (-(r.width as f32) / 2.0, off),
        None => (r.x as f32, (line.baseline - r.rise) as f32),
    };
    if let Some(img) = &r.image {
        let size = r.size_px as f32;
        cmds.push(Cmd::Image {
            media: img.clone(),
            dst: Rect {
                x,
                y: y - size * 0.8,
                w: (r.width as f32).max(size * 0.5),
                h: size,
            },
            src: None,
            alpha: r.color.a as f32 / 255.0,
        });
        return;
    }
    if let (Some(h), None) = (r.highlight, upright_at) {
        cmds.push(Cmd::Rect {
            rect: Rect {
                x,
                y: line.y as f32,
                w: r.width as f32,
                h: line.height as f32,
            },
            paint: Some(Paint::Solid(h)),
            stroke: None,
        });
    }
    if r.text.trim().is_empty() && r.underline.is_none() && r.strike.is_none() {
        return;
    }
    cmds.push(Cmd::Text(Box::new(TextRun {
        text: r.text.clone(),
        x,
        y,
        font: r.font.clone(),
        color: r.color,
        letter_spacing: r.letter_spacing as f32,
        kerning: r.kerning,
        rtl: r.rtl,
        outline: r.outline.map(|o| o as f32),
        decor: if upright_at.is_some() {
            Vec::new()
        } else {
            decor(r, y)
        },
    })));
}

/// Commands for one laid-out body placed in `b` (slide px, or table-frame px); `outer` maps
/// that space on to the slide (identity for shapes, the frame's transform for table cells). The body's own
/// rotation (vertical text) and the box's rotation are applied; a vertical flip turns the
/// text upside down, a horizontal one leaves it alone (as PowerPoint does).
pub(crate) fn body(cmds: &mut Vec<Cmd>, body: &LaidOutBody, b: &BoxPx, outer: &Mat) {
    if body.lines.is_empty() {
        return;
    }
    let theta = b.rot_deg + if b.flip_v { 180.0 } else { 0.0 };
    let (cx, cy) = ((b.x + b.w / 2.0) as f32, (b.y + b.h / 2.0) as f32);
    let (lw, lh) = (body.width as f32, body.height as f32);
    let turn = body.rotation as f64;
    // layout space → slide: centre on the origin, turn the body, turn the box, move
    let m = Mat::translate(-lw / 2.0, -lh / 2.0)
        .then(&rot(turn))
        .then(&rot(theta))
        .then(&Mat::translate(cx, cy))
        .then(outer);
    cmds.push(Cmd::Transform(m));
    let mut turned: Vec<(&Line, &GlyphRun)> = Vec::new();
    for line in &body.lines {
        for r in &line.runs {
            if r.upright && body.rotation != 0 {
                turned.push((line, r));
            } else {
                run_cmds(cmds, r, line, None);
            }
        }
    }
    for (line, r) in turned {
        // Cell centre in layout space → box space, then upright in the box's own turn.
        let (px, py) = (
            r.x as f32 + r.width as f32 / 2.0 - lw / 2.0,
            (line.y + line.height / 2.0) as f32 - lh / 2.0,
        );
        let at = Mat::translate(px, py)
            .then(&rot(turn))
            .then(&rot(theta))
            .then(&Mat::translate(cx, cy));
        let (ox, oy) = (at.e, at.f);
        cmds.push(Cmd::Transform(
            rot(theta).then(&Mat::translate(ox, oy)).then(outer),
        ));
        run_cmds(
            cmds,
            r,
            line,
            Some((line.baseline - (line.y + line.height / 2.0)) as f32),
        );
    }
}
