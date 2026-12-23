//! DisplayList → JSON text. Written by hand like the text side (`crate::text::json`): no
//! serializer in the wasm binary, and numbers carry only the digits the canvas can use.
use super::{Cmd, DisplayList, Paint, Rect, Stroke};

/// A finite number with at most `dec` decimals, shortest form.
pub(crate) fn num(out: &mut String, v: f32, dec: u32) {
    if !v.is_finite() {
        out.push('0');
        return;
    }
    let k = 10f32.powi(dec as i32);
    let r = (v * k).round() / k;
    if r == 0.0 {
        out.push('0');
    } else {
        out.push_str(&format!("{r}"));
    }
}

pub(crate) fn rgba(out: &mut String, c: crate::color::Rgba) {
    out.push_str(&format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b));
}

/// `"text"` with JSON escaping.
pub(crate) fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn stops(out: &mut String, s: &[(f32, crate::color::Rgba)]) {
    out.push('[');
    for (i, (pos, c)) in s.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        num(out, *pos, 3);
        out.push(',');
        out.push('"');
        rgba(out, *c);
        out.push_str("\",");
        num(out, c.a as f32 / 255.0, 3);
    }
    out.push(']');
}

fn rect(out: &mut String, r: &Rect) {
    out.push('[');
    num(out, r.x, 3);
    out.push(',');
    num(out, r.y, 3);
    out.push(',');
    num(out, r.w, 3);
    out.push(',');
    num(out, r.h, 3);
    out.push(']');
}

/// Paint: `["#","#rrggbb",a]` solid, `["l",x0,y0,x1,y1,stops]` linear, `["r",x0,y0,r0,x1,y1,r1,stops]`
/// radial (the last radius pair is the end ellipse), `["g",…]` the same for a square (`rect`)
/// gradient whose edge is the rectangle around that ellipse, `["i",media,dst,src,a]` stretched
/// image, `["t",media,at,size,flip,a]` tiled image.
pub(crate) fn paint(out: &mut String, p: &Paint) {
    match p {
        Paint::Solid(c) => {
            out.push_str("[\"#\",\"");
            rgba(out, *c);
            out.push_str("\",");
            num(out, c.a as f32 / 255.0, 3);
            out.push(']');
        }
        Paint::Linear { from, to, stops: s } => {
            out.push_str("[\"l\",[");
            for (i, v) in [from.0, from.1, to.0, to.1].iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                num(out, *v, 3);
            }
            out.push_str("],");
            stops(out, s);
            out.push(']');
        }
        Paint::Radial {
            from,
            to,
            stops: s,
            square,
        } => {
            out.push_str(if *square { "[\"g\",[" } else { "[\"r\",[" });
            for (i, v) in [from.0, from.1, from.2, to.0, to.1, to.2, to.3]
                .iter()
                .enumerate()
            {
                if i > 0 {
                    out.push(',');
                }
                num(out, *v, 3);
            }
            out.push_str("],");
            stops(out, s);
            out.push(']');
        }
        Paint::Image {
            media,
            dst,
            src,
            alpha,
        } => {
            out.push_str("[\"i\",");
            string(out, media);
            out.push(',');
            rect(out, dst);
            out.push(',');
            opt_rect(out, src);
            out.push(',');
            num(out, *alpha, 3);
            out.push(']');
        }
        Paint::Tiled { media, alpha, tile } => {
            out.push_str("[\"t\",");
            string(out, media);
            out.push_str(",[");
            num(out, tile.x, 3);
            out.push(',');
            num(out, tile.y, 3);
            out.push_str("],[");
            num(out, tile.sx, 3);
            out.push(',');
            num(out, tile.sy, 3);
            out.push_str("],");
            string(out, &tile.flip);
            out.push(',');
            num(out, *alpha, 3);
            out.push(']');
        }
    }
}

fn opt_rect(out: &mut String, r: &Option<Rect>) {
    match r {
        Some(r) => rect(out, r),
        None => out.push_str("null"),
    }
}

/// Stroke: `[width, paint, dash, cap, join, head, tail]` — dash `null`, a preset name or
/// `[dash, gap, …]` in line widths; cap `b|r|s`; join `r|b|m`; an end `[kind, w, len]`.
pub(crate) fn stroke(out: &mut String, s: &Stroke) {
    out.push('[');
    num(out, s.width, 3);
    out.push(',');
    paint(out, &s.paint);
    out.push(',');
    match &s.dash {
        None => out.push_str("null"),
        Some(crate::model::fill::Dash::Preset(name)) => string(out, name),
        Some(crate::model::fill::Dash::Custom(pairs)) => {
            out.push('[');
            for (i, (d, g)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                num(out, *d as f32 / 100000.0, 3);
                out.push(',');
                num(out, *g as f32 / 100000.0, 3);
            }
            out.push(']');
        }
    }
    out.push_str(match s.cap.as_str() {
        "rnd" | "round" => ",\"r\"",
        "sq" | "square" => ",\"s\"",
        _ => ",\"b\"",
    });
    out.push_str(match s.join {
        Some(crate::model::fill::LineJoin::Round) => ",\"r\"",
        Some(crate::model::fill::LineJoin::Bevel) => ",\"b\"",
        _ => ",\"m\"",
    });
    for end in [&s.head, &s.tail] {
        match end {
            Some(e) => {
                out.push_str(",[");
                string(out, &e.kind);
                out.push(',');
                string(out, &e.w);
                out.push(',');
                string(out, &e.len);
                out.push(']');
            }
            None => out.push_str(",null"),
        }
    }
    out.push(']');
}

/// The whole list: `{"w":…,"h":…,"c":[…]}`.
pub fn to_json(dl: &DisplayList) -> String {
    let mut out = String::with_capacity(dl.cmds.len() * 48 + 64);
    out.push_str("{\"w\":");
    num(&mut out, dl.width, 3);
    out.push_str(",\"h\":");
    num(&mut out, dl.height, 3);
    out.push_str(",\"c\":[");
    for (i, c) in dl.cmds.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match c {
            Cmd::Transform(m) => {
                out.push_str("[\"x\",[");
                for (k, v) in [m.a, m.b, m.c, m.d, m.e, m.f].iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    num(&mut out, *v, 6);
                }
                out.push_str("]]");
            }
            Cmd::Save => out.push_str("[\"S\"]"),
            Cmd::Restore => out.push_str("[\"R\"]"),
            Cmd::Clip(p) => {
                out.push_str("[\"c\",");
                string(&mut out, p);
                out.push(']');
            }
            Cmd::Fill { path, paint: p } => {
                out.push_str("[\"f\",");
                string(&mut out, path);
                out.push(',');
                paint(&mut out, p);
                out.push(']');
            }
            Cmd::Stroke { path, stroke: s } => {
                out.push_str("[\"s\",");
                string(&mut out, path);
                out.push(',');
                stroke(&mut out, s);
                out.push(']');
            }
            Cmd::Image {
                media,
                dst,
                src,
                alpha,
            } => {
                out.push_str("[\"i\",");
                string(&mut out, media);
                out.push(',');
                rect(&mut out, dst);
                out.push(',');
                opt_rect(&mut out, src);
                out.push(',');
                num(&mut out, *alpha, 3);
                out.push(']');
            }
            Cmd::Rect {
                rect: r,
                paint: p,
                stroke: s,
            } => {
                out.push_str("[\"r\",");
                rect(&mut out, r);
                out.push(',');
                match p {
                    Some(p) => paint(&mut out, p),
                    None => out.push_str("null"),
                }
                out.push(',');
                match s {
                    Some(s) => stroke(&mut out, s),
                    None => out.push_str("null"),
                }
                out.push(']');
            }
            Cmd::Text(t) => {
                out.push_str("[\"T\",");
                string(&mut out, &t.text);
                out.push(',');
                num(&mut out, t.x, 3);
                out.push(',');
                num(&mut out, t.y, 3);
                out.push(',');
                string(&mut out, &t.font);
                out.push_str(",\"");
                rgba(&mut out, t.color);
                out.push_str("\",");
                num(&mut out, t.color.a as f32 / 255.0, 3);
                out.push(',');
                num(&mut out, t.letter_spacing, 3);
                out.push_str(if t.kerning { ",1" } else { ",0" });
                out.push_str(if t.rtl { ",1," } else { ",0," });
                match t.outline {
                    Some(w) => num(&mut out, w, 3),
                    None => out.push_str("null"),
                }
                out.push_str(",[");
                for (k, d) in t.decor.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    out.push('[');
                    for (j, v) in [d.x0, d.x1, d.y, d.w].iter().enumerate() {
                        if j > 0 {
                            out.push(',');
                        }
                        num(&mut out, *v, 3);
                    }
                    out.push(',');
                    num(&mut out, d.dash as f32, 0);
                    out.push(']');
                }
                out.push_str("]]");
            }
            Cmd::Chart { index, id, rect: r } => {
                out.push_str(&format!("[\"C\",{index},{id},"));
                rect(&mut out, r);
                out.push(']');
            }
            Cmd::Skip(r) => {
                out.push_str("[\"k\",");
                string(&mut out, r);
                out.push(']');
            }
        }
    }
    out.push_str("]}");
    out
}
