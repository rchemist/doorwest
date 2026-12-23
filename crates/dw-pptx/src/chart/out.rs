//! What chart layout produces: plain structs in the chart frame's own pixel space (origin at
//! its top-left corner, 96 dpi). The draw side only has to place and paint them.
use crate::color::Rgba;
use crate::text::json::n as num;

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub color: Rgba,
    pub width: f64,
    /// Dash lengths in px (empty = solid).
    pub dash: Vec<f64>,
    pub round: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// Anchor: horizontal per `align`, vertical is the baseline.
    pub x: f64,
    pub y: f64,
    pub text: String,
    /// CSS `font` shorthand, exactly the string the text was measured with.
    pub font: String,
    pub size_px: f64,
    pub color: Rgba,
    pub align: Align,
    /// Clockwise rotation around `(x, y)`, degrees.
    pub rot_deg: f64,
    pub width: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: Option<Rgba>,
        stroke: Option<Stroke>,
    },
    /// SVG path data (absolute `M L A C Z`).
    Path {
        d: String,
        fill: Option<Rgba>,
        stroke: Option<Stroke>,
    },
    Text(Text),
    /// A feature that was not drawn; the draw side logs it once.
    Skip(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartLayout {
    pub width: f64,
    pub height: f64,
    /// Inner plot area, when the chart has one.
    pub plot: Option<Rect>,
    pub items: Vec<Item>,
}

/// SVG path builder.
#[derive(Default)]
pub struct P(pub String);

impl P {
    fn pt(&mut self, x: f64, y: f64) {
        num(&mut self.0, x);
        self.0.push(' ');
        num(&mut self.0, y);
    }
    pub fn m(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push('M');
        self.pt(x, y);
        self
    }
    pub fn l(&mut self, x: f64, y: f64) -> &mut Self {
        self.0.push('L');
        self.pt(x, y);
        self
    }
    pub fn c(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) -> &mut Self {
        self.0.push('C');
        self.pt(x1, y1);
        self.0.push(' ');
        self.pt(x2, y2);
        self.0.push(' ');
        self.pt(x, y);
        self
    }
    /// Elliptical arc to `(x, y)`; `sweep` true = clockwise on screen.
    pub fn a(&mut self, rx: f64, ry: f64, large: bool, sweep: bool, x: f64, y: f64) -> &mut Self {
        self.0.push('A');
        self.pt(rx, ry);
        self.0.push_str(" 0 ");
        self.0.push(if large { '1' } else { '0' });
        self.0.push(' ');
        self.0.push(if sweep { '1' } else { '0' });
        self.0.push(' ');
        self.pt(x, y);
        self
    }
    pub fn z(&mut self) -> &mut Self {
        self.0.push('Z');
        self
    }
    pub fn circle(&mut self, cx: f64, cy: f64, r: f64) -> &mut Self {
        self.m(cx - r, cy);
        self.a(r, r, false, true, cx + r, cy);
        self.a(r, r, false, true, cx - r, cy);
        self.z()
    }
}

// ── JSON ─────────────────────────────────────────────────────────────────

fn s(out: &mut String, v: &str) {
    out.push('"');
    for c in v.chars() {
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

fn color(out: &mut String, c: &Rgba) {
    out.push('[');
    for (i, v) in [c.r, c.g, c.b].iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&v.to_string());
    }
    out.push(',');
    num(out, c.a as f64 / 255.0);
    out.push(']');
}

fn fill(out: &mut String, f: &Option<Rgba>) {
    out.push_str(",\"fill\":");
    match f {
        Some(c) => color(out, c),
        None => out.push_str("null"),
    }
}

fn stroke(out: &mut String, st: &Option<Stroke>) {
    out.push_str(",\"stroke\":");
    match st {
        None => out.push_str("null"),
        Some(k) => {
            out.push_str("{\"color\":");
            color(out, &k.color);
            out.push_str(",\"width\":");
            num(out, k.width);
            out.push_str(",\"dash\":[");
            for (i, d) in k.dash.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                num(out, *d);
            }
            out.push_str("],\"round\":");
            out.push_str(if k.round { "true" } else { "false" });
            out.push('}');
        }
    }
}

/// `{"w":..,"h":..,"plot":[x,y,w,h]|null,"items":[...]}`; item `t` is `rect|path|text|skip`.
pub fn to_json(l: &ChartLayout) -> String {
    let mut o = String::with_capacity(4096);
    o.push_str("{\"w\":");
    num(&mut o, l.width);
    o.push_str(",\"h\":");
    num(&mut o, l.height);
    o.push_str(",\"plot\":");
    match &l.plot {
        Some(r) => {
            o.push('[');
            for (i, v) in [r.x, r.y, r.w, r.h].iter().enumerate() {
                if i > 0 {
                    o.push(',');
                }
                num(&mut o, *v);
            }
            o.push(']');
        }
        None => o.push_str("null"),
    }
    o.push_str(",\"items\":[");
    for (i, it) in l.items.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        match it {
            Item::Rect {
                x,
                y,
                w,
                h,
                fill: f,
                stroke: st,
            } => {
                o.push_str("{\"t\":\"rect\"");
                for (k, v) in [("x", x), ("y", y), ("w", w), ("h", h)] {
                    o.push_str(",\"");
                    o.push_str(k);
                    o.push_str("\":");
                    num(&mut o, *v);
                }
                fill(&mut o, f);
                stroke(&mut o, st);
                o.push('}');
            }
            Item::Path {
                d,
                fill: f,
                stroke: st,
            } => {
                o.push_str("{\"t\":\"path\",\"d\":");
                s(&mut o, d);
                fill(&mut o, f);
                stroke(&mut o, st);
                o.push('}');
            }
            Item::Text(t) => {
                o.push_str("{\"t\":\"text\",\"x\":");
                num(&mut o, t.x);
                o.push_str(",\"y\":");
                num(&mut o, t.y);
                o.push_str(",\"text\":");
                s(&mut o, &t.text);
                o.push_str(",\"font\":");
                s(&mut o, &t.font);
                o.push_str(",\"size\":");
                num(&mut o, t.size_px);
                o.push_str(",\"color\":");
                color(&mut o, &t.color);
                o.push_str(",\"align\":\"");
                o.push_str(match t.align {
                    Align::Left => "left",
                    Align::Center => "center",
                    Align::Right => "right",
                });
                o.push_str("\",\"rot\":");
                num(&mut o, t.rot_deg);
                o.push_str(",\"width\":");
                num(&mut o, t.width);
                o.push('}');
            }
            Item::Skip(r) => {
                o.push_str("{\"t\":\"skip\",\"reason\":");
                s(&mut o, r);
                o.push('}');
            }
        }
    }
    o.push_str("]}");
    o
}
