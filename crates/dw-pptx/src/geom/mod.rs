//! Geometry: preset shapes (generated table), custom geometry, transforms, connectors, crop.
//!
//! Coordinates are "shape units": the unit the caller chose for the shape's `w`/`h` (EMU or px).
//! A shape geometry is a list of subpaths, each with the fill mode and stroke flag of its path.
//! Angles are 60000ths of a degree, clockwise on screen (y down).
mod cust;
mod preset;
mod xfrm;

pub use cust::custom;
pub use preset::{preset, preset_names, PRESET_COUNT};
pub use xfrm::{Mat, Xfrm};

/// One path command. `Curve` holds two control points then the end point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(Pt),
    Line(Pt),
    Curve(Pt, Pt, Pt),
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

/// `a:path/@fill`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillMode {
    #[default]
    Norm,
    None,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

impl FillMode {
    pub fn parse(s: &str) -> FillMode {
        match s {
            "none" => FillMode::None,
            "lighten" => FillMode::Lighten,
            "lightenLess" => FillMode::LightenLess,
            "darken" => FillMode::Darken,
            "darkenLess" => FillMode::DarkenLess,
            _ => FillMode::Norm,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub segs: Vec<Seg>,
}

impl Path {
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }
    pub fn move_to(&mut self, p: Pt) {
        self.segs.push(Seg::Move(p));
    }
    pub fn line_to(&mut self, p: Pt) {
        self.segs.push(Seg::Line(p));
    }
    pub fn curve_to(&mut self, c1: Pt, c2: Pt, p: Pt) {
        self.segs.push(Seg::Curve(c1, c2, p));
    }
    pub fn close(&mut self) {
        self.segs.push(Seg::Close);
    }
    /// Current pen position; after `Close` it is the start of the closed subpath.
    pub fn pos(&self) -> Option<Pt> {
        let mut start = None;
        let mut cur = None;
        for s in &self.segs {
            match *s {
                Seg::Move(p) => {
                    start = Some(p);
                    cur = Some(p);
                }
                Seg::Line(p) => cur = Some(p),
                Seg::Curve(_, _, p) => cur = Some(p),
                Seg::Close => cur = start,
            }
        }
        cur
    }
    pub fn transformed(&self, m: Mat) -> Path {
        let f = |p: &Pt| m.apply(p);
        Path {
            segs: self
                .segs
                .iter()
                .map(|s| match *s {
                    Seg::Move(p) => Seg::Move(f(&p)),
                    Seg::Line(p) => Seg::Line(f(&p)),
                    Seg::Curve(a, b, p) => Seg::Curve(f(&a), f(&b), f(&p)),
                    Seg::Close => Seg::Close,
                })
                .collect(),
        }
    }
    /// Axis-aligned bounds of the path, curve control points included.
    pub fn bounds(&self) -> Option<(Pt, Pt)> {
        let mut lo = Pt {
            x: f32::INFINITY,
            y: f32::INFINITY,
        };
        let mut hi = Pt {
            x: f32::NEG_INFINITY,
            y: f32::NEG_INFINITY,
        };
        let mut any = false;
        let mut take = |p: &Pt| {
            any = true;
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        };
        for s in &self.segs {
            match *s {
                Seg::Move(p) | Seg::Line(p) => take(&p),
                Seg::Curve(a, b, p) => {
                    take(&a);
                    take(&b);
                    take(&p);
                }
                Seg::Close => {}
            }
        }
        any.then_some((lo, hi))
    }
    /// Corner points after `m`: (left, top), (right, top), (right, bottom), (left, bottom) of
    /// the bounds. For tests (rotated group boxes).
    pub fn corners(&self, m: Mat) -> Option<[Pt; 4]> {
        let (lo, hi) = self.bounds()?;
        Some([
            m.apply(&lo),
            m.apply(&Pt { x: hi.x, y: lo.y }),
            m.apply(&hi),
            m.apply(&Pt { x: lo.x, y: hi.y }),
        ])
    }
    /// SVG path data, 2 decimals. The drawing side feeds it to `Path2D` as is.
    pub fn to_svg(&self) -> String {
        fn pt(out: &mut String, p: &Pt) {
            for v in [p.x, p.y] {
                let n = (v * 100.0).round() as i64;
                let (int, frac) = (n.abs() / 100, n.abs() % 100);
                if n < 0 && (int != 0 || frac != 0) {
                    out.push('-');
                }
                if frac == 0 {
                    out.push_str(&int.to_string());
                } else if frac % 10 == 0 {
                    out.push_str(&format!("{}.{}", int, frac / 10));
                } else {
                    out.push_str(&format!("{}.{:02}", int, frac));
                }
                out.push(' ');
            }
        }
        let mut out = String::with_capacity(self.segs.len() * 16);
        for s in &self.segs {
            match *s {
                Seg::Move(p) => {
                    out.push('M');
                    pt(&mut out, &p);
                }
                Seg::Line(p) => {
                    out.push('L');
                    pt(&mut out, &p);
                }
                Seg::Curve(a, b, p) => {
                    out.push('C');
                    pt(&mut out, &a);
                    pt(&mut out, &b);
                    pt(&mut out, &p);
                }
                Seg::Close => out.push('Z'),
            }
        }
        out
    }
}

/// One subpath with the fill mode and stroke flag of its `a:path`.
#[derive(Clone, Debug, PartialEq)]
pub struct SubPath {
    pub path: Path,
    pub fill: FillMode,
    pub stroke: bool,
}

/// An evaluated geometry in shape units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeGeom {
    pub paths: Vec<SubPath>,
    /// Text rectangle (l, t, r, b) in shape units.
    pub rect: Option<(f32, f32, f32, f32)>,
    /// Connection sites: (angle 60000ths, position).
    pub sites: Vec<(i64, Pt)>,
}

impl ShapeGeom {
    /// SVG path data of the subpaths `keep` selects, joined for one `Path2D`.
    pub fn svg_where(&self, keep: impl Fn(&SubPath) -> bool) -> String {
        let mut out = String::new();
        for sp in self.paths.iter().filter(|sp| keep(sp)) {
            out.push_str(&sp.path.to_svg());
        }
        out
    }

    /// SVG path data of everything that can be filled or clipped to (`fill` ≠ `none`).
    pub fn to_svg(&self) -> String {
        self.svg_where(|sp| sp.fill != FillMode::None)
    }

    /// SVG path data of the subpaths that carry a stroke.
    pub fn stroke_svg(&self) -> String {
        self.svg_where(|sp| sp.stroke)
    }

    pub fn bounds(&self) -> Option<(Pt, Pt)> {
        let mut all = Path::default();
        for p in &self.paths {
            all.segs.extend_from_slice(&p.path.segs);
        }
        all.bounds()
    }
}

/// Rectangle (also the shape of a missing geometry).
pub fn rect() -> ShapeGeom {
    let mut path = Path::default();
    path.move_to(Pt::default());
    path.line_to(Pt { x: 1.0, y: 0.0 });
    path.line_to(Pt { x: 1.0, y: 1.0 });
    path.line_to(Pt { x: 0.0, y: 1.0 });
    path.close();
    ShapeGeom {
        rect: Some((0.0, 0.0, 1.0, 1.0)),
        sites: vec![
            (0, Pt { x: 1.0, y: 0.5 }),
            (5400000, Pt { x: 0.5, y: 1.0 }),
            (10800000, Pt { x: 0.0, y: 0.5 }),
            (16200000, Pt { x: 0.5, y: 0.0 }),
        ],
        paths: vec![SubPath {
            path,
            fill: FillMode::Norm,
            stroke: true,
        }],
    }
}

// ── formula math (shared by the preset interpreter and custom geometry) ────────

const TAU: f32 = std::f32::consts::TAU;
const ANG: f32 = 21600000.0; // full turn in 60000ths of a degree

/// `60000ths` → radians.
pub(crate) fn rad(ang: f32) -> f32 {
    ang * (TAU / ANG)
}

/// Division that keeps a bad guide from poisoning a whole shape: `n / 0` is `0`.
pub(crate) fn div(n: f32, d: f32) -> f32 {
    if d == 0.0 {
        0.0
    } else {
        n / d
    }
}

/// `at2 x y`: atan2(y, x) in 60000ths of a degree, in `[0, 21600000)`.
pub(crate) fn at2(x: f32, y: f32) -> f32 {
    // In whole 60000ths, like the literals a file carries.
    ((y.atan2(x).to_degrees() * 60000.0) as i64).rem_euclid(ANG as i64) as f32
}

/// Appends an elliptical arc to `path` (`a:arcTo`): the ellipse radii `wr`/`hr`, from the angle
/// `st` sweeping `sw` (clockwise, 60000ths). The ellipse centre is implied by the pen position
/// `from`: it lies on the ellipse in the direction `st` seen from the centre (a polar angle,
/// not the ellipse's own parameter — on a stretched ellipse the two differ).
pub(crate) fn arc_to(path: &mut Path, from: Pt, wr: f32, hr: f32, st: f32, sw: f32) {
    if wr <= 0.0 || hr <= 0.0 || sw == 0.0 {
        return;
    }
    // Ellipse parameter (eccentric anomaly) of the point in direction `t`.
    let anomaly = |t: f32| (wr * t.sin()).atan2(hr * t.cos());
    let e0 = anomaly(rad(st));
    let e1 = anomaly(rad(st + sw));
    // Same turn as the sweep: the two anomalies differ by less than half a turn.
    let want = e0 + rad(sw);
    let e1 = e1 + TAU * ((want - e1) / TAU).round();
    // Quarter-arcs at most per cubic; each uses the bezier approximation constant.
    let quarters = (e1 - e0).abs() / std::f32::consts::FRAC_PI_2;
    // an exact quarter that rounding pushed a hair past stays one piece
    let n = (if quarters.fract() < 1e-4 {
        quarters.floor()
    } else {
        quarters.ceil()
    })
    .clamp(1.0, 16.0);
    let step = (e1 - e0) / n;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    // Direction `st` seen from the centre: how far the ellipse is from the pen position.
    let (cs, sn) = (rad(st).cos(), rad(st).sin());
    let rho = 1.0 / ((cs / wr).powi(2) + (sn / hr).powi(2)).sqrt();
    let c = Pt {
        x: from.x - rho * cs,
        y: from.y - rho * sn,
    };
    let p = |e: f32| Pt {
        x: c.x + wr * e.cos(),
        y: c.y + hr * e.sin(),
    };
    let mut a0 = e0;
    for _ in 0..n as usize {
        let a1 = a0 + step;
        let (p0, p1) = (p(a0), p(a1));
        let (s0, c0) = (a0.sin(), a0.cos());
        let (s1, c1) = (a1.sin(), a1.cos());
        path.curve_to(
            // tangent at `a` is (−sin a, cos a): out along it at the start, back at the end
            Pt {
                x: p0.x - k * wr * s0,
                y: p0.y + k * hr * c0,
            },
            Pt {
                x: p1.x + k * wr * s1,
                y: p1.y - k * hr * c1,
            },
            p1,
        );
        a0 = a1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32) -> Pt {
        Pt { x, y }
    }

    #[test]
    fn svg_path_rounds_to_two_decimals() {
        let mut p = Path::default();
        p.move_to(pt(0.0, 1.005));
        p.line_to(pt(-12.3456, 100.0));
        p.curve_to(pt(1.0, 2.0), pt(3.0, 4.0), pt(5.5, 6.0));
        p.close();
        assert_eq!(p.to_svg(), "M0 1.01 L-12.35 100 C1 2 3 4 5.5 6 Z");
    }

    #[test]
    fn arc_is_a_quarter_circle_from_the_pen() {
        let mut p = Path::default();
        p.move_to(pt(0.0, 0.0));
        // centre (0, 100): start angle -90° is the top of the circle; 90° clockwise ends at its right
        arc_to(&mut p, pt(0.0, 0.0), 100.0, 100.0, 16200000.0, 5400000.0);
        let end = p.pos().unwrap();
        assert!(
            (end.x - 100.0).abs() < 1e-3 && (end.y - 100.0).abs() < 1e-3,
            "{end:?}"
        );
        // midpoint of the only curve is close to the circle at 45°
        let Seg::Curve(a, b, _) = p.segs[1] else {
            panic!()
        };
        let m = Pt {
            x: 0.375 * a.x + 0.375 * b.x + 0.125 * end.x,
            y: 0.375 * a.y + 0.375 * b.y + 0.125 * end.y,
        };
        let r = ((m.x).powi(2) + (m.y - 100.0).powi(2)).sqrt();
        assert!((r - 100.0).abs() < 0.1, "{r}");
    }

    #[test]
    fn arc_angles_are_directions_from_the_centre() {
        // Ellipse of radii 100 × 20 about the origin: the pen is on it in the direction 30°,
        // 60° clockwise on it is the direction 90°, which is the top of the ellipse.
        let (c30, s30) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
        let rho = 1.0 / ((c30 / 100.0).powi(2) + (s30 / 20.0).powi(2)).sqrt();
        let from = pt(rho * c30, rho * s30);
        let mut p = Path::default();
        p.move_to(from);
        arc_to(&mut p, from, 100.0, 20.0, 1_800_000.0, 3_600_000.0);
        let end = p.pos().unwrap();
        assert!(end.x.abs() < 1e-3 && (end.y - 20.0).abs() < 1e-3, "{end:?}");
        let Seg::Curve(a, b, _) = p.segs[1] else {
            panic!()
        };
        let m = Pt {
            x: 0.125 * from.x + 0.375 * a.x + 0.375 * b.x + 0.125 * end.x,
            y: 0.125 * from.y + 0.375 * a.y + 0.375 * b.y + 0.125 * end.y,
        };
        let on = ((m.x / 100.0).powi(2) + (m.y / 20.0).powi(2) - 1.0).abs();
        assert!(on < 1e-3, "{m:?}");
    }

    #[test]
    fn bounds_and_corners_follow_the_matrix() {
        let mut p = Path::default();
        p.move_to(pt(0.0, 0.0));
        p.line_to(pt(10.0, 0.0));
        p.line_to(pt(10.0, 4.0));
        p.close();
        let (lo, hi) = p.bounds().unwrap();
        assert_eq!((lo, hi), (pt(0.0, 0.0), pt(10.0, 4.0)));
        // move by (1, 2)
        let m = Mat {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 1.0,
            f: 2.0,
        };
        let c = p.corners(m).unwrap();
        assert_eq!(c[2], pt(11.0, 6.0));
    }

    #[test]
    fn at2_normalizes_to_one_turn() {
        assert!((at2(1.0, 1.0) - 2700000.0).abs() < 1.0);
        assert!((at2(-1.0, 0.0) - 10800000.0).abs() < 1.0);
        assert!((at2(-1.0, -1.0) - 13500000.0).abs() < 1.0);
    }
}
