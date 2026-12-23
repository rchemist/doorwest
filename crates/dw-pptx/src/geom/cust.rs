//! Custom geometry (`a:custGeom`): formulas are read as written (token strings) and evaluated
//! with a small name table, then the paths are walked like preset paths.
use super::{arc_to, at2, div, FillMode, Path, Pt, ShapeGeom, SubPath};
use crate::model::shape::{CustGeom, PathCmd};

/// Evaluate `g` in a box `w × h` (shape units). Path coordinates are scaled from each path's
/// own `w × h` space (`0 0` = shape units) to the box.
/// Set a named value, replacing an earlier one of that name.
fn set<'a>(names: &mut Vec<(&'a str, f32)>, n: &'a str, v: f32) {
    if let Some(e) = names.iter_mut().find(|(k, _)| *k == n) {
        e.1 = v;
    } else {
        names.push((n, v));
    }
}

pub fn custom(g: &CustGeom, w: f32, h: f32) -> ShapeGeom {
    // Names borrow the model; nothing here outlives `g`.
    let mut names: Vec<(&str, f32)> = Vec::new();
    for a in &g.av_lst {
        set(
            &mut names,
            &a.name,
            a.fmla
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.0),
        );
    }
    let mut ev = Eval { names, w, h };
    for a in &g.gd_lst {
        let v = ev.formula(&a.fmla);
        ev.set(&a.name, v);
    }
    let mut out = ShapeGeom::default();
    for path in &g.paths {
        let (sx, sy) = (
            if path.w > 0 { w / path.w as f32 } else { 1.0 },
            if path.h > 0 { h / path.h as f32 } else { 1.0 },
        );
        let fill = path
            .fill
            .as_deref()
            .map(FillMode::parse)
            .unwrap_or_default();
        let stroke = path.stroke;
        let flush = |sub: &mut Option<SubPath>, out: &mut ShapeGeom, closed: bool| {
            if let Some(mut s) = sub.take() {
                if closed {
                    s.path.close();
                }
                if !s.path.is_empty() {
                    out.paths.push(s);
                }
            }
        };
        let mut sub: Option<SubPath> = None;
        for c in &path.cmds {
            match c {
                PathCmd::Close => flush(&mut sub, &mut out, true),
                PathCmd::MoveTo(p) => {
                    flush(&mut sub, &mut out, false);
                    let mut sp = SubPath {
                        path: Path::default(),
                        fill,
                        stroke,
                    };
                    sp.path.move_to(Pt {
                        x: ev.num(&p.x) * sx,
                        y: ev.num(&p.y) * sy,
                    });
                    sub = Some(sp);
                }
                _ => {
                    if sub.is_none() {
                        continue;
                    }
                    let s = sub.as_mut().expect("subpath");
                    let f = |ev: &Eval, p: &crate::model::shape::PathPt| Pt {
                        x: ev.num(&p.x) * sx,
                        y: ev.num(&p.y) * sy,
                    };
                    match c {
                        PathCmd::LineTo(p) => {
                            let q = f(&ev, p);
                            s.path.line_to(q);
                        }
                        PathCmd::CubicBezTo(a, b, p) => {
                            let (qa, qb, qp) = (f(&ev, a), f(&ev, b), f(&ev, p));
                            s.path.curve_to(qa, qb, qp);
                        }
                        PathCmd::QuadBezTo(a, p) => {
                            let (q1, q2) = (f(&ev, a), f(&ev, p));
                            let p0 = s.path.pos().unwrap_or_default();
                            let c = |a: Pt, b: Pt| Pt {
                                x: a.x + 2.0 / 3.0 * (b.x - a.x),
                                y: a.y + 2.0 / 3.0 * (b.y - a.y),
                            };
                            s.path.curve_to(c(p0, q1), c(q2, q1), q2);
                        }
                        PathCmd::ArcTo {
                            w_r,
                            h_r,
                            st_ang,
                            sw_ang,
                        } => {
                            let (wr, hr, st, sw) = (
                                ev.num(w_r) * sx,
                                ev.num(h_r) * sy,
                                ev.num(st_ang),
                                ev.num(sw_ang),
                            );
                            let from = s.path.pos().unwrap_or_default();
                            arc_to(&mut s.path, from, wr, hr, st, sw);
                        }
                        _ => {}
                    }
                }
            }
        }
        flush(&mut sub, &mut out, false);
    }
    out
}

struct Eval<'a> {
    names: Vec<(&'a str, f32)>,
    w: f32,
    h: f32,
}

impl<'a> Eval<'a> {
    fn set(&mut self, n: &'a str, v: f32) {
        if let Some(e) = self.names.iter_mut().find(|(k, _)| *k == n) {
            e.1 = v;
        } else {
            self.names.push((n, v));
        }
    }
    /// Built-in names: `w h l t r b hc vc ss ls`, `3cd4`, `wd2`, `ssd8`.
    fn builtin(&self, t: &str) -> Option<f32> {
        let w = self.w;
        let h = self.h;
        Some(match t {
            "w" => w,
            "h" => h,
            "l" | "t" => 0.0,
            "r" => w,
            "b" => h,
            "hc" => w / 2.0,
            "vc" => h / 2.0,
            "ss" => w.min(h),
            "ls" => w.max(h),
            _ => self.frac_name(t)?,
        })
    }
    /// `3cd4` (3 quarter turns) and `wd2`/`hd4`/`ssd8` (a dimension over a divisor).
    fn frac_name(&self, t: &str) -> Option<f32> {
        if let Some((n, d)) = t.split_once("cd") {
            let n = if n.is_empty() { 1.0 } else { n.parse().ok()? };
            return Some(n * 21600000.0 / d.parse::<f32>().ok()?);
        }
        let i = t.find('d')?;
        let base = match &t[..i] {
            "w" => self.w,
            "h" => self.h,
            "ss" => self.w.min(self.h),
            _ => return None,
        };
        Some(div(base, t[i + 1..].parse().ok()?))
    }
    fn num(&self, t: &str) -> f32 {
        if let Ok(v) = t.parse::<f32>() {
            return v;
        }
        self.names
            .iter()
            .find(|(k, _)| *k == t)
            .map_or_else(|| self.builtin(t).unwrap_or(0.0), |(_, v)| *v)
    }
    /// One value from the token stream: number, name, or operator (with its arguments).
    fn val(&self, t: &mut std::str::SplitWhitespace<'_>) -> f32 {
        let tok = t.next().unwrap_or("0");
        match tok {
            "val" => self.val(t),
            "abs" => self.val(t).abs(),
            "sqrt" => self.val(t).sqrt(),
            "at2" => {
                let (x, y) = (self.val(t), self.val(t));
                at2(x, y)
            }
            "cos" | "sin" | "tan" | "max" | "min" => {
                let (x, y) = (self.val(t), self.val(t));
                match tok {
                    "cos" => x * super::rad(y).cos(),
                    "sin" => x * super::rad(y).sin(),
                    "tan" => {
                        let r = super::rad(y);
                        x * r.sin() / r.cos()
                    }
                    "max" => x.max(y),
                    _ => x.min(y),
                }
            }
            "*/" | "+-" | "+/" | "?:" | "mod" | "pin" | "cat2" | "sat2" => {
                let (x, y, z) = (self.val(t), self.val(t), self.val(t));
                match tok {
                    "*/" => div(x * y, z),
                    "+-" => x + y - z,
                    "+/" => div(x + y, z),
                    "?:" if x > 0.0 => y,
                    "?:" => z,
                    "mod" => (x * x + y * y + z * z).sqrt(),
                    "pin" => y.max(x).min(z),
                    "cat2" => x * super::rad(at2(y, z)).cos(),
                    _ => x * super::rad(at2(y, z)).sin(),
                }
            }
            _ => self.num(tok),
        }
    }
    fn formula(&self, f: &str) -> f32 {
        self.val(&mut f.split_whitespace())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: &str, y: &str) -> crate::model::shape::PathPt {
        crate::model::shape::PathPt {
            x: x.to_string(),
            y: y.to_string(),
        }
    }

    #[test]
    fn custom_path_scales_and_uses_guides() {
        // path space 1000×50 in a box 200×50; guide h/2 → 25
        let mut g = CustGeom::default();
        g.gd_lst.push(crate::model::shape::Guide {
            name: "mid".into(),
            fmla: "*/ h 1 2".into(),
        });
        g.paths.push(crate::model::shape::GeomPath {
            w: 1000,
            h: 50,
            fill: None,
            stroke: true,
            extrusion_ok: false,
            cmds: vec![
                PathCmd::MoveTo(p("0", "0")),
                PathCmd::LineTo(p("1000", "0")),
                PathCmd::LineTo(p("1000", "mid")),
                PathCmd::Close,
            ],
        });
        let out = custom(&g, 200.0, 50.0);
        let s = &out.paths[0].path.segs;
        assert!(matches!(s[2], crate::geom::Seg::Line(q) if q == Pt { x: 200.0, y: 25.0 }));
    }
}
