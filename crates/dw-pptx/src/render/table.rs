//! A laid-out table → drawing commands: the style's background, cell fills, cell text, then the
//! cell borders on top. Everything sits inside the frame's transform (rotation, flips).
use super::json::num;
use super::{text, Cmd, Paint, Rect, Stroke};
use crate::color::Rgba;
use crate::geom::{Mat, Xfrm as Box};
use crate::table::{Edge, TableBox, HAIRLINE};
use crate::text::slide::BoxPx;

const EMU_PX: f64 = 9525.0;

fn solid(c: Rgba) -> Paint {
    Paint::Solid(c)
}

fn line(a: (f64, f64), b: (f64, f64)) -> String {
    let mut d = String::from("M");
    for (k, v) in [a.0, a.1, b.0, b.1].iter().enumerate() {
        if k == 2 {
            d.push('L');
        } else if k == 1 || k == 3 {
            d.push(' ');
        }
        num(&mut d, *v as f32, 3);
    }
    d
}

fn edge(
    cmds: &mut Vec<Cmd>,
    seen: &mut Vec<(i32, i32, i32, i32)>,
    e: &Edge,
    a: (f64, f64),
    b: (f64, f64),
) {
    if e.color.a == 0 {
        return;
    }
    let key = |v: f64| (v * 100.0).round() as i32;
    let k = (key(a.0), key(a.1), key(b.0), key(b.1));
    if seen.contains(&k) {
        return;
    }
    seen.push(k);
    cmds.push(Cmd::Stroke {
        path: line(a, b),
        stroke: Stroke {
            width: (e.width.max(HAIRLINE as f64 / EMU_PX)) as f32,
            paint: solid(e.color),
            dash: None,
            cap: "square".into(),
            join: None,
            head: None,
            tail: None,
        },
    });
}

pub(crate) fn emit(cmds: &mut Vec<Cmd>, t: &TableBox) {
    let l = &t.layout;
    let frame = match &t.xfrm {
        Some(x) => {
            let (ox, oy) = (x.off_x as f64 / EMU_PX, x.off_y as f64 / EMU_PX);
            let bx = Box {
                off_x: ox as f32,
                off_y: oy as f32,
                ext_cx: (x.ext_cx as f64 / EMU_PX) as f32,
                ext_cy: (x.ext_cy as f64 / EMU_PX) as f32,
                rot: x.rot as f32,
                flip_h: x.flip_h,
                flip_v: x.flip_v,
                ..Box::default()
            };
            // cell rectangles are in slide px with the frame's offset already in them
            Mat::translate(-(ox as f32), -(oy as f32)).then(&Mat::shape(&bx))
        }
        None => Mat::IDENTITY,
    };
    cmds.push(Cmd::Transform(frame));
    let (x0, y0) = (
        l.col_x.first().copied().unwrap_or(0.0),
        l.row_y.first().copied().unwrap_or(0.0),
    );
    if let Some(bg) = l.bg {
        cmds.push(Cmd::Rect {
            rect: Rect {
                x: x0 as f32,
                y: y0 as f32,
                w: l.width() as f32,
                h: l.height() as f32,
            },
            paint: Some(solid(bg)),
            stroke: None,
        });
    }
    for c in &l.cells {
        if let Some(f) = c.fill.filter(|f| f.a > 0) {
            cmds.push(Cmd::Rect {
                rect: Rect {
                    x: c.rect.x as f32,
                    y: c.rect.y as f32,
                    w: c.rect.w as f32,
                    h: c.rect.h as f32,
                },
                paint: Some(solid(f)),
                stroke: None,
            });
        }
    }
    for c in &l.cells {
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
            text::body(cmds, b, &r, &frame);
        }
    }
    cmds.push(Cmd::Transform(frame));
    let mut seen = Vec::new();
    for c in &l.cells {
        let r = c.rect;
        let (x1, y1) = (r.x + r.w, r.y + r.h);
        edge(cmds, &mut seen, &c.top, (r.x, r.y), (x1, r.y));
        edge(cmds, &mut seen, &c.bottom, (r.x, y1), (x1, y1));
        edge(cmds, &mut seen, &c.left, (r.x, r.y), (r.x, y1));
        edge(cmds, &mut seen, &c.right, (x1, r.y), (x1, y1));
    }
}
