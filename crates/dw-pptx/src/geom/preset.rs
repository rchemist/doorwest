//! Preset shape interpreter over the generated table (`presets_gen.rs`, made by `gen/presets.mjs`
//! from ECMA-376 `presetShapeDefinitions.xml`). Bytecode layout: header of the generator.
use super::{arc_to, at2, div, FillMode, Path, Pt, ShapeGeom, SubPath};

#[path = "presets_gen.rs"]
mod table;

pub use table::PRESET_COUNT;

/// Names of all presets, sorted.
pub fn preset_names() -> impl Iterator<Item = &'static str> {
    let names = table::PRESET_NAMES.as_bytes();
    table::PRESET_INDEX
        .iter()
        .map(move |&(a, b, _, _)| std::str::from_utf8(&names[a as usize..b as usize]).unwrap_or(""))
}

fn lookup(name: &str) -> Option<usize> {
    let names = table::PRESET_NAMES.as_bytes();
    let idx = table::PRESET_INDEX;
    let (mut lo, mut hi) = (0usize, idx.len());
    while lo < hi {
        let m = (lo + hi) / 2;
        let (a, b) = (idx[m].0 as usize, idx[m].1 as usize);
        match names[a..b].cmp(name.as_bytes()) {
            std::cmp::Ordering::Equal => return Some(m),
            std::cmp::Ordering::Less => lo = m + 1,
            std::cmp::Ordering::Greater => hi = m,
        }
    }
    None
}

/// Evaluate the preset `name` in a box `w × h` (shape units). `adjust` holds `a:avLst` entries
/// as `(name, value)`; unknown names are ignored. `None` for a name that is not a preset.
pub fn preset(name: &str, w: f32, h: f32, adjust: &[(String, i64)]) -> Option<ShapeGeom> {
    let (_, _, ds, de) = table::PRESET_INDEX[lookup(name)?];
    let data = &table::PRESET_DATA[ds as usize..de as usize];
    let mut out = ShapeGeom::default();
    // A definition is evaluated in one coordinate space at a time. Connection sites, the text
    // rectangle and paths without `w h` live in the shape box; a path with `w h` (moon 21600,
    // cloud 43200, …) has its built-ins in that space, so the definition runs again for it.
    let mut spaces: Vec<(f32, f32)> = vec![(w, h)];
    let mut done: Vec<(f32, f32)> = Vec::new();
    let mut first = true;
    while let Some((cw, ch)) = spaces.pop() {
        let (sites, rect, groups) = run(data, cw, ch, adjust);
        if first {
            out.sites = sites;
            out.rect = rect;
            first = false;
        }
        for ((pw, ph), paths) in groups {
            let own = pw > 0.0 && ph > 0.0;
            if !own || (pw == cw && ph == ch) {
                let to_box = super::Mat {
                    a: w / cw,
                    d: h / ch,
                    ..super::Mat::IDENTITY
                };
                out.paths.extend(paths.into_iter().map(|sp| SubPath {
                    path: sp.path.transformed(to_box),
                    ..sp
                }));
            } else if !done.contains(&(pw, ph)) && !spaces.contains(&(pw, ph)) {
                spaces.push((pw, ph));
            }
        }
        done.push((cw, ch));
    }
    Some(out)
}

/// One pass over the definition in a `cw × ch` coordinate space: the connection sites, the text
/// rectangle and the paths grouped by the `w h` they declare.
#[allow(clippy::type_complexity)]
fn run(
    data: &[u8],
    w: f32,
    h: f32,
    adjust: &[(String, i64)],
) -> (
    Vec<(i64, Pt)>,
    Option<(f32, f32, f32, f32)>,
    Vec<((f32, f32), Vec<SubPath>)>,
) {
    let mut e = Ev {
        b: data,
        p: 0,
        v: Vec::new(),
    };
    let nvars = e.u8() as usize;
    e.v = vec![0.0; nvars];
    // adjusts (slots 0..n): name\0 + default; an `a:avLst` entry of the same name replaces it
    for slot in 0..e.u8() as usize {
        let an = e.name();
        let def = e.zig();
        let val = adjust
            .iter()
            .find(|(n, _)| n == &an)
            .map_or(def, |(_, x)| *x as f32);
        e.v[slot] = val;
    }
    // built-ins (slots after the local names): kind + value
    let nlocal = nvars;
    let nbuilt = e.u8() as usize;
    for i in 0..nbuilt {
        let kind = e.u8();
        let val = e.zig();
        let slot = nlocal - nbuilt + i; // built-ins sit after the local names, in sorted order
        e.v[slot] = match kind {
            0 => w,
            1 => h,
            2 | 3 => 0.0,
            4 => w,
            5 => h,
            6 => w / 2.0,
            7 => h / 2.0,
            8 => w.min(h),
            9 => w.max(h),
            11 => div(w, val),
            12 => div(h, val),
            13 => div(w.min(h), val),
            _ => val, // 10: constant (angle such as cd2)
        };
    }
    for _ in 0..e.sz() {
        let len = e.sz();
        let end = e.p + len;
        let slot = e.u8() as usize; // guide target: one byte
        let x = e.formula();
        e.v[slot] = x;
        e.p = end;
    }
    let mut sites = Vec::new();
    let mut rect = None;
    let mut groups: Vec<((f32, f32), Vec<SubPath>)> = Vec::new();
    for _ in 0..e.sz() {
        let len = e.sz();
        let end = e.p + len;
        let (ang, x, y) = (e.val(), e.val(), e.val());
        sites.push((ang.round() as i64, Pt { x, y }));
        e.p = end;
    }
    {
        let len = e.sz();
        let end = e.p + len;
        if len > 0 {
            let (l, t) = (e.val(), e.val());
            let (r, b) = (e.val(), e.val());
            rect = Some((l, t, r, b));
        }
        e.p = end;
    }
    for _ in 0..e.u8() {
        let mut group: Vec<SubPath> = Vec::new();
        let flags = e.u8();
        // `a:path w h`: the coordinate space of this path (0 = the shape box)
        let (pw, ph) = (e.zig(), e.zig());
        let len = e.sz();
        let end = e.p + len;
        let fill = match flags & 0x0f {
            1 => FillMode::None,
            2 => FillMode::Lighten,
            3 => FillMode::LightenLess,
            4 => FillMode::Darken,
            5 => FillMode::DarkenLess,
            _ => FillMode::Norm,
        };
        let stroke = flags & 0x80 != 0;
        let mut sub: Option<SubPath> = None;
        while e.p < end {
            let cmd = e.u8();
            if cmd == 0x02 {
                // close: the subpath is complete
                if let Some(mut s) = sub.take() {
                    s.path.close();
                    group.push(s);
                }
                e.end();
                continue;
            }
            if sub.is_none() {
                sub = Some(SubPath {
                    path: Path::default(),
                    fill,
                    stroke,
                });
            }
            let s = sub.as_mut().expect("subpath");
            match cmd {
                0x00 => {
                    // moveTo: starts a new subpath (the previous one, if open, ends here)
                    let (x, y) = (e.val(), e.val());
                    let prev = sub.replace(SubPath {
                        path: Path::default(),
                        fill,
                        stroke,
                    });
                    let s = sub.as_mut().expect("subpath");
                    if let Some(prev) = prev.filter(|p| !p.path.is_empty()) {
                        group.push(prev);
                    }
                    s.path.move_to(Pt { x, y });
                }
                0x01 => {
                    let (x, y) = (e.val(), e.val());
                    s.path.line_to(Pt { x, y });
                }
                0x03 => {
                    let v = [e.val(), e.val(), e.val(), e.val(), e.val(), e.val()];
                    s.path.curve_to(
                        Pt { x: v[0], y: v[1] },
                        Pt { x: v[2], y: v[3] },
                        Pt { x: v[4], y: v[5] },
                    );
                }
                0x04 => {
                    let v = [e.val(), e.val(), e.val(), e.val()];
                    let p0 = s.path.pos().unwrap_or_default();
                    let (q1, q2) = (Pt { x: v[0], y: v[1] }, Pt { x: v[2], y: v[3] });
                    let c = |a: Pt, b: Pt| Pt {
                        x: a.x + 2.0 / 3.0 * (b.x - a.x),
                        y: a.y + 2.0 / 3.0 * (b.y - a.y),
                    };
                    s.path.curve_to(c(p0, q1), c(q2, q1), q2);
                }
                0x05 => {
                    let v = [e.val(), e.val(), e.val(), e.val()];
                    let from = s.path.pos().unwrap_or_default();
                    arc_to(&mut s.path, from, v[0], v[1], v[2], v[3]);
                }
                _ => break,
            }
            e.end();
        }
        if let Some(s) = sub {
            if !s.path.is_empty() {
                group.push(s);
            }
        }
        e.p = end;
        groups.push(((pw, ph), group));
    }
    (sites, rect, groups)
}

/// Bytecode reader with the variable slots of the shape being evaluated.
struct Ev<'a> {
    b: &'a [u8],
    p: usize,
    v: Vec<f32>,
}

impl Ev<'_> {
    fn u8(&mut self) -> u8 {
        let x = self.b[self.p];
        self.p += 1;
        x
    }
    /// Wide variable slot, after a consumed `0x7c` tag: a little-endian u16.
    fn slot16(&mut self) -> usize {
        (self.u8() as usize) | ((self.u8() as usize) << 8)
    }
    /// zigzag LEB128 integer.
    fn zig(&mut self) -> f32 {
        let mut z = 0u64;
        let mut shift = 0;
        loop {
            let x = self.u8();
            z |= ((x & 0x7f) as u64) << shift;
            shift += 7;
            if x & 0x80 == 0 || shift >= 57 {
                break;
            }
        }
        (((z >> 1) as i64) ^ -((z & 1) as i64)) as f32
    }
    /// Length: 0..253 in one byte, 254 = u16 follows, 255 = u32 follows.
    fn sz(&mut self) -> usize {
        match self.u8() {
            254 => (self.u8() as usize) | ((self.u8() as usize) << 8),
            255 => {
                let b = [self.u8(), self.u8(), self.u8(), self.u8()];
                b[0] as usize | (b[1] as usize) << 8 | (b[2] as usize) << 16 | (b[3] as usize) << 24
            }
            n => n as usize,
        }
    }
    fn name(&mut self) -> String {
        let mut s = String::new();
        loop {
            let c = self.u8();
            if c == 0 {
                return s;
            }
            s.push(c as char);
        }
    }
    /// Formula end marker.
    fn end(&mut self) {
        debug_assert_eq!(self.b[self.p], 0xff);
        self.p += 1;
    }
    /// Value of the next operand: a variable or a constant. Path points and text rectangles are
    /// single operands.
    fn val(&mut self) -> f32 {
        match self.u8() {
            0x7c => {
                let i = self.slot16();
                self.v[i]
            }
            0x7d => self.zig(),
            t => self.v[t as usize],
        }
    }
    /// A guide formula up to (and including) its `0xff`: operands then operator, so a stack
    /// machine. Operators: 0xC0 val abs sqrt at2 cos sin tan max min, 0xC9 */ +- +/ ?: mod pin
    /// cat2, 0xD0 sat2.
    fn formula(&mut self) -> f32 {
        let mut st = [0.0f32; 8];
        let mut n = 0;
        loop {
            let t = self.u8();
            if t == 0xff {
                break;
            }
            if t < 0x7c {
                st[n] = self.v[t as usize];
                n += 1;
            } else if t == 0x7c {
                let i = self.slot16();
                st[n] = self.v[i];
                n += 1;
            } else if t == 0x7d {
                st[n] = self.zig();
                n += 1;
            } else {
                let arity = if (0xc3..=0xc8).contains(&t) {
                    2
                } else if t >= 0xc9 {
                    3
                } else {
                    1
                };
                n -= arity;
                let (a, b, c) = (
                    st[n],
                    st.get(n + 1).copied().unwrap_or(0.0),
                    st.get(n + 2).copied().unwrap_or(0.0),
                );
                st[n] = match t {
                    0xc0 => a,
                    0xc1 => a.abs(),
                    0xc2 => a.sqrt(),
                    0xc3 => at2(a, b),
                    0xc4 => a * super::rad(b).cos(),
                    0xc5 => a * super::rad(b).sin(),
                    0xc6 => {
                        let r = super::rad(b);
                        a * r.sin() / r.cos()
                    }
                    0xc7 => a.max(b),
                    0xc8 => a.min(b),
                    0xc9 => div(a * b, c),
                    0xcb => div(a + b, c),
                    0xca => a + b - c,
                    0xcc => {
                        if a > 0.0 {
                            b
                        } else {
                            c
                        }
                    }
                    0xcd => (a * a + b * b + c * c).sqrt(),
                    0xce => b.max(a).min(c),
                    0xcf => a * super::rad(at2(b, c)).cos(),
                    _ => a * super::rad(at2(b, c)).sin(),
                };
                n += 1;
            }
        }
        if n == 0 {
            0.0
        } else {
            st[n - 1]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        let b = table::PRESET_NAMES.as_bytes();
        table::PRESET_INDEX
            .iter()
            .map(|(a, e, _, _)| String::from_utf8_lossy(&b[*a as usize..*e as usize]).into_owned())
            .collect()
    }

    #[test]
    fn every_preset_builds_finite_paths() {
        let mut total = 0;
        for name in names() {
            for (w, h) in [(1000.0, 1000.0), (400.0, 90.0)] {
                let g = preset(&name, w, h, &[]).expect("preset");
                assert!(!g.paths.is_empty(), "{name}: no paths");
                let (lo, hi) = g.bounds().expect("bounds");
                for v in [lo.x, lo.y, hi.x, hi.y] {
                    assert!(v.is_finite(), "{name} {w}x{h}: {v}");
                }
                // a preset stays close to its box (guides may poke out a little, never far)
                assert!(
                    lo.x > -2.0 * w && lo.y > -2.0 * h && hi.x < 3.0 * w && hi.y < 3.0 * h,
                    "{name} {w}x{h}: {lo:?}..{hi:?}"
                );
                for sp in &g.paths {
                    for seg in &sp.path.segs {
                        let pts: Vec<Pt> = match *seg {
                            super::super::Seg::Move(p) | super::super::Seg::Line(p) => vec![p],
                            super::super::Seg::Curve(a, b, p) => vec![a, b, p],
                            super::super::Seg::Close => vec![],
                        };
                        for p in pts {
                            assert!(p.x.is_finite() && p.y.is_finite(), "{name}: {p:?}");
                        }
                    }
                }
                if name == "moon" {
                    // the ECMA guide typo is corrected by gen/moon.xml: the crescent fills the left half of the box.
                    // bounds are the control-point hull, and the outer arc's handles reach past `r` although the curve does not
                    assert!(
                        lo.x >= -0.01 && lo.y >= -0.01 && hi.x <= 1.6 * w && hi.y <= h + 0.01,
                        "{name} {w}x{h}: {lo:?}..{hi:?}"
                    );
                }
                if w == 1000.0 {
                    total += g.paths.len();
                }
            }
        }
        assert_eq!(table::PRESET_COUNT, 187);
        assert!(total > 300, "{total}");
    }

    #[test]
    fn known_values() {
        // 100×50 box, no adjusts: roundRect corners at 8.333 (= min(100,50)·16667/100000)
        let g = preset("roundRect", 100.0, 50.0, &[]).unwrap();
        let (lo, hi) = g.bounds().unwrap();
        for (got, want) in [(lo.x, 0.0), (lo.y, 0.0), (hi.x, 100.0), (hi.y, 50.0)] {
            assert!((got - want).abs() < 1e-4, "{lo:?} {hi:?}");
        }
        // text rectangle is inset by the corner radius (adj 16667 of the short side)
        let (rl, rt, rr, rb) = g.rect.unwrap();
        assert!(
            (rl - 2.44).abs() < 0.01 && (rt - 2.44).abs() < 0.01,
            "{rl} {rt}"
        );
        assert!(
            (rr - 97.56).abs() < 0.01 && (rb - 47.56).abs() < 0.01,
            "{rr} {rb}"
        );
        let first = g.paths[0].path.segs.clone();
        let top = first
            .iter()
            .find(|s| matches!(s, super::super::Seg::Line(_)))
            .expect("straight top edge");
        assert!(
            matches!(top, super::super::Seg::Line(p) if (p.x - 91.667).abs() < 0.01 && p.y.abs() < 1e-3),
            "{first:?}"
        );
        // adj 0 makes it a plain rectangle
        let g = preset("roundRect", 100.0, 50.0, &[("adj".into(), 0)]).unwrap();
        // (move, two lines, close: the last line lands on the start point and `close` drops it)
        assert_eq!(g.paths[0].path.segs.len(), 5);
        // connection sites of the box in ECMA order (angle, point): top, left, bottom, right midpoints
        let g = preset("rect", 100.0, 50.0, &[]).unwrap();
        assert_eq!(g.sites.len(), 4);
        assert_eq!(g.sites[1], (10800000, Pt { x: 0.0, y: 25.0 }));
        assert_eq!(g.sites[3], (0, Pt { x: 100.0, y: 25.0 }));
        // ellipse: 4 quarter arcs from the left point; the first control point leaves it upward at k = 0.5523·r
        let g = preset("ellipse", 200.0, 200.0, &[]).unwrap();
        assert_eq!(
            g.paths[0]
                .path
                .segs
                .iter()
                .filter(|s| matches!(s, super::super::Seg::Curve(..)))
                .count(),
            4
        );
        let super::super::Seg::Curve(a, _, _) = g.paths[0].path.segs[1] else {
            panic!()
        };
        assert!(a.x.abs() < 0.01 && (a.y - 44.77).abs() < 0.05, "{a:?}");
        // star5: adj 19098 → the inner radius; a ten-point outline
        let g = preset("star5", 100.0, 100.0, &[]).unwrap();
        assert!(g.paths[0].path.segs.len() >= 11);
        // upArrow (supplement, 50×100): shaft on the left edge, tip at the top-centre
        let g = preset("upArrow", 50.0, 100.0, &[]).unwrap();
        let pts: Vec<Pt> = g.paths[0]
            .path
            .segs
            .iter()
            .filter_map(|s| match s {
                super::super::Seg::Move(p) | super::super::Seg::Line(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert_eq!(pts[0], Pt { x: 0.0, y: 25.0 });
        assert_eq!(pts[6], Pt { x: 25.0, y: 0.0 });
        assert!(lookup("nope").is_none());
    }
}
