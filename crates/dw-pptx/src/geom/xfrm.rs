//! Affine matrix and `a:xfrm` mapping (flip, rotation, group child coordinates).

/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

/// `a:xfrm`. `child_*` matter for groups only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xfrm {
    pub off_x: f32,
    pub off_y: f32,
    pub ext_cx: f32,
    pub ext_cy: f32,
    /// 60000ths of a degree, clockwise
    pub rot: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub child_off_x: f32,
    pub child_off_y: f32,
    pub child_cx: f32,
    pub child_cy: f32,
}

impl Default for Mat {
    fn default() -> Self {
        Mat {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }
}

impl Mat {
    pub const IDENTITY: Mat = Mat {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn translate(e: f32, f: f32) -> Mat {
        Mat {
            e,
            f,
            ..Mat::IDENTITY
        }
    }

    pub fn scale(a: f32, d: f32) -> Mat {
        Mat {
            a,
            d,
            ..Mat::IDENTITY
        }
    }

    /// `self` then `next`: `(self · next)(p) = next(self(p))`.
    pub fn then(&self, n: &Mat) -> Mat {
        Mat {
            a: self.a * n.a + self.b * n.c,
            b: self.a * n.b + self.b * n.d,
            c: self.c * n.a + self.d * n.c,
            d: self.c * n.b + self.d * n.d,
            e: self.e * n.a + self.f * n.c + n.e,
            f: self.e * n.b + self.f * n.d + n.f,
        }
    }

    pub fn apply(&self, p: &super::Pt) -> super::Pt {
        super::Pt {
            x: self.a * p.x + self.c * p.y + self.e,
            y: self.b * p.x + self.d * p.y + self.f,
        }
    }

    pub fn det(&self) -> f32 {
        self.a * self.d - self.b * self.c
    }

    /// Inverse matrix, `None` when the map is degenerate (zero size).
    pub fn inverse(&self) -> Option<Mat> {
        let det = self.det();
        if det.abs() < 1e-12 {
            return None;
        }
        Some(Mat {
            a: self.d / det,
            b: -self.b / det,
            c: -self.c / det,
            d: self.a / det,
            e: (self.c * self.f - self.d * self.e) / det,
            f: (self.b * self.e - self.a * self.f) / det,
        })
    }

    /// No rotation or shear: only scale (possibly negative) and translation.
    pub fn is_axis_aligned(&self) -> bool {
        self.b.abs() < 1e-6 && self.c.abs() < 1e-6
    }

    /// Maps local coordinates of a box `w × h` carrying `xfrm` to the parent's coordinates:
    /// flip about the box centre, then clockwise rotation about the centre, then offset.
    pub fn shape(x: &Xfrm) -> Mat {
        let (w, h) = (x.ext_cx, x.ext_cy);
        let (cos, sin) = (super::rad(x.rot).cos(), super::rad(x.rot).sin());
        let (fx, fy) = (
            if x.flip_h { -1.0 } else { 1.0 },
            if x.flip_v { -1.0 } else { 1.0 },
        );
        // flip about the centre, then rotate about the centre: p' = c + R·F·(p − c)
        let a = cos * fx;
        let b = sin * fx;
        let c = -sin * fy;
        let d = cos * fy;
        Mat {
            a,
            b,
            c,
            d,
            e: x.off_x + w / 2.0 - (a * w / 2.0 + c * h / 2.0),
            f: x.off_y + h / 2.0 - (b * w / 2.0 + d * h / 2.0),
        }
    }

    /// Group child coordinates: `p = off + (q − chOff) · ext/chExt`, then the group's own
    /// flip and rotation. A zero child extent falls back to 1:1 so the matrix stays finite.
    pub fn group(x: &Xfrm) -> Mat {
        let sx = if x.child_cx.abs() < 1e-9 {
            1.0
        } else {
            x.ext_cx / x.child_cx
        };
        let sy = if x.child_cy.abs() < 1e-9 {
            1.0
        } else {
            x.ext_cy / x.child_cy
        };
        let to_box = Mat {
            a: sx,
            d: sy,
            e: -x.child_off_x * sx,
            f: -x.child_off_y * sy,
            ..Mat::IDENTITY
        };
        to_box.then(&Mat::shape(x))
    }

    /// Rotated/flipped box corners of `xfrm`: (left, top), (right, top), (right, bottom),
    /// (left, bottom) of the unrotated box, mapped to parent coordinates.
    pub fn box_corners(x: &Xfrm) -> [super::Pt; 4] {
        let p = |px: f32, py: f32| super::Pt { x: px, y: py };
        let (w, h) = (x.ext_cx, x.ext_cy);
        let m = Mat::shape(x);
        [
            m.apply(&p(0.0, 0.0)),
            m.apply(&p(w, 0.0)),
            m.apply(&p(w, h)),
            m.apply(&p(0.0, h)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3 * a.abs().max(1.0)
    }

    fn xf(off_x: f32, off_y: f32, cx: f32, cy: f32, rot: f32, fh: bool, fv: bool) -> Xfrm {
        Xfrm {
            off_x,
            off_y,
            ext_cx: cx,
            ext_cy: cy,
            rot,
            flip_h: fh,
            flip_v: fv,
            ..Default::default()
        }
    }

    #[test]
    fn plain_box_maps_to_its_offset() {
        let m = Mat::shape(&xf(10.0, 20.0, 100.0, 50.0, 0.0, false, false));
        let p = m.apply(&super::super::Pt { x: 100.0, y: 50.0 });
        assert!(close(p.x, 110.0) && close(p.y, 70.0));
    }

    #[test]
    fn flip_h_mirrors_x_only() {
        let m = Mat::shape(&xf(10.0, 20.0, 100.0, 50.0, 0.0, true, false));
        let p = m.apply(&super::super::Pt { x: 10.0, y: 5.0 });
        assert!(close(p.x, 100.0) && close(p.y, 25.0), "{p:?}");
    }

    /// 30° clockwise about the centre of a 300×180 box at (0, 0): the top-left corner moves to
    /// c + R·(−c), R = [[cos, −sin], [sin, cos]] (y down) = (150 − 150·cos + 90·sin, 90 − 150·sin − 90·cos).
    #[test]
    fn rotation_is_clockwise_on_screen() {
        let m = Mat::shape(&xf(0.0, 0.0, 300.0, 180.0, 1800000.0, false, false));
        let (cos, sin) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
        let p = m.apply(&super::super::Pt { x: 0.0, y: 0.0 });
        assert!(close(p.x, 150.0 - 150.0 * cos + 90.0 * sin), "{p:?}");
        assert!(close(p.y, 90.0 - 150.0 * sin - 90.0 * cos), "{p:?}");
    }

    #[test]
    fn group_maps_child_space_then_rotates() {
        // outer: off (10, 10), ext 200×120, child 2000×1200 → scale 0.1; rotation 90°
        let g = Xfrm {
            off_x: 10.0,
            off_y: 10.0,
            ext_cx: 200.0,
            ext_cy: 120.0,
            rot: 5400000.0,
            child_off_x: 0.0,
            child_off_y: 0.0,
            child_cx: 2000.0,
            child_cy: 1200.0,
            ..Default::default()
        };
        // child point (500, 300) → box point (50, 30) → relative to centre (−50, −30) →
        // rotated 90° clockwise (y down): (x, y) → (−y, x) = (30, −50) → + centre (100, 60) + off
        let p = Mat::group(&g).apply(&super::super::Pt { x: 500.0, y: 300.0 });
        assert!(close(p.x, 140.0) && close(p.y, 20.0), "{p:?}");
    }
}
