//! Radar charts: spokes per category, rings per value tick.
use super::fmt::{auto_scale, format_number};
use super::layout::{series_name, L};
use super::model::*;
use super::out::*;
use crate::color::Rgba;

impl L<'_> {
    pub(super) fn radar(&mut self, avail: Rect) {
        let Some(g) = self.cs.groups.iter().find(|g| g.kind == Kind::Radar) else {
            return;
        };
        let n = g
            .series
            .iter()
            .map(|s| s.vals.len().max(s.cats.len()))
            .max()
            .unwrap_or(0);
        if n < 3 {
            return;
        }
        let cats: Vec<String> = g
            .series
            .iter()
            .map(|s| &s.cats)
            .find(|c| !c.is_empty())
            .cloned()
            .unwrap_or_default();
        let labels: Vec<String> = (0..n)
            .map(|i| {
                cats.get(i)
                    .filter(|c| !c.is_empty())
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string())
            })
            .collect();
        let val_ax = g
            .ax_ids
            .iter()
            .filter_map(|i| self.axis_by_id(*i))
            .find(|a| a.kind == AxisKind::Val);
        let cat_ax = g
            .ax_ids
            .iter()
            .filter_map(|i| self.axis_by_id(*i))
            .find(|a| a.kind != AxisKind::Val);
        let (mut lo, mut hi) = (0.0f64, f64::NEG_INFINITY);
        for s in &g.series {
            for v in s.vals.iter().flatten() {
                lo = lo.min(*v);
                hi = hi.max(*v);
            }
        }
        if !hi.is_finite() {
            hi = 1.0;
        }
        let sc = auto_scale(
            lo,
            hi,
            val_ax.and_then(|a| a.min),
            val_ax.and_then(|a| a.max),
            val_ax.and_then(|a| a.major_unit),
            false,
        );
        let none = TextFmt::default();
        let cat_tx = self.env.tx(
            &[cat_ax.map(|a| &a.fmt).unwrap_or(&none), &self.cs.fmt],
            self.base_pt,
            false,
            self.text_color,
        );
        let val_tx = self.env.tx(
            &[val_ax.map(|a| &a.fmt).unwrap_or(&none), &self.cs.fmt],
            self.base_pt,
            false,
            self.text_color,
        );
        let lh = self.env.lh(&cat_tx);
        let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let widths = self.env.widths(&cat_tx, &refs);
        let maxw = widths.iter().cloned().fold(0.0, f64::max);
        let r = ((avail.w / 2.0 - maxw - 10.0).min(avail.h / 2.0 - lh - 10.0)).max(10.0);
        let (cx, cy) = (avail.x + avail.w / 2.0, avail.y + avail.h / 2.0);
        self.plot = Some(Rect {
            x: cx - r,
            y: cy - r,
            w: 2.0 * r,
            h: 2.0 * r,
        });
        let ang = |i: usize| (i as f64 * 360.0 / n as f64).to_radians();
        let pt = |i: usize, rr: f64| (cx + rr * ang(i).sin(), cy - rr * ang(i).cos());
        let grid = self.env.stroke_of(
            &val_ax
                .and_then(|a| a.major_grid.clone())
                .unwrap_or_default(),
            Some(Stroke {
                color: Rgba::rgb(0xD9, 0xD9, 0xD9),
                width: 1.0,
                dash: vec![],
                round: false,
            }),
        );
        let ticks = sc.ticks();
        if let Some(st) = &grid {
            for t in ticks.iter().skip(1) {
                let rr = (t - sc.min) / (sc.max - sc.min) * r;
                let mut p = P::default();
                for i in 0..n {
                    let q = pt(i, rr);
                    if i == 0 {
                        p.m(q.0, q.1);
                    } else {
                        p.l(q.0, q.1);
                    }
                }
                p.z();
                self.body.push(Item::Path {
                    d: p.0,
                    fill: None,
                    stroke: Some(st.clone()),
                });
            }
            let mut p = P::default();
            for i in 0..n {
                let q = pt(i, r);
                p.m(cx, cy).l(q.0, q.1);
            }
            self.body.push(Item::Path {
                d: p.0,
                fill: None,
                stroke: Some(st.clone()),
            });
        }
        // series
        for (j, s) in g.series.iter().enumerate() {
            let pts: Vec<(f64, f64)> = (0..n)
                .map(|i| {
                    let v = s.vals.get(i).copied().flatten().unwrap_or(sc.min);
                    pt(i, ((v - sc.min) / (sc.max - sc.min)).clamp(0.0, 1.0) * r)
                })
                .collect();
            let mut p = P::default();
            for (i, q) in pts.iter().enumerate() {
                if i == 0 {
                    p.m(q.0, q.1);
                } else {
                    p.l(q.0, q.1);
                }
            }
            p.z();
            let color = self.env.auto_color(s.idx);
            if g.filled {
                let mut fill = self.env.fill_of(&s.sp, Some(color));
                if s.sp.fill.is_none() {
                    fill = fill.map(|c| Rgba { a: 160, ..c });
                }
                let stroke = self.env.stroke_of(&s.sp, None);
                self.body.push(Item::Path {
                    d: p.0,
                    fill,
                    stroke,
                });
            } else if self.has_line(g, s) {
                if let Some(st) = self.series_stroke(g, s) {
                    self.body.push(Item::Path {
                        d: p.0,
                        fill: None,
                        stroke: Some(st),
                    });
                }
            }
            if let Some(sym) = self.marker_symbol(g, s) {
                let size = s.marker.as_ref().and_then(|m| m.size).unwrap_or(5.0) * 96.0 / 72.0;
                let mk = s.marker.as_ref();
                let fill = mk
                    .and_then(|m| self.env.fill_of(&m.sp, None))
                    .or(Some(color));
                for q in &pts {
                    self.marker_item(&sym, q.0, q.1, size, fill, None, false);
                }
            }
            if let Some(d) = self.dlbls_for(g, s).cloned() {
                let tx = self.label_tx(&d);
                let sname = series_name(s, j);
                for (i, q) in pts.iter().enumerate() {
                    let Some(Some(v)) = s.vals.get(i).copied() else {
                        continue;
                    };
                    if let Some(text) = self.label_text(&d, s, &sname, i, v, None) {
                        self.front
                            .push(self.text(&tx, &text, q.0, q.1 - 8.0, Align::Center, 0.0));
                    }
                }
            }
        }
        // category labels
        if cat_ax
            .map(|a| !a.delete && a.tick_lbl_pos != "none")
            .unwrap_or(true)
        {
            for (i, s) in labels.iter().enumerate() {
                let (x, y) = pt(i, r + 8.0);
                let sn = ang(i).sin();
                let cs = -ang(i).cos();
                let al = if sn > 0.3 {
                    Align::Left
                } else if sn < -0.3 {
                    Align::Right
                } else {
                    Align::Center
                };
                self.front
                    .push(self.text(&cat_tx, s, x, y + cs * lh / 2.0, al, 0.0));
            }
        }
        // value labels along the first spoke
        if val_ax
            .map(|a| !a.delete && a.tick_lbl_pos != "none")
            .unwrap_or(true)
        {
            let code = val_ax
                .and_then(|a| a.num_fmt.clone())
                .or_else(|| {
                    g.series
                        .iter()
                        .map(|s| s.fmt_code.clone())
                        .find(|c| !c.is_empty())
                })
                .unwrap_or_default();
            for t in &ticks {
                let rr = (t - sc.min) / (sc.max - sc.min) * r;
                self.front.push(self.text(
                    &val_tx,
                    &format_number(*t, &code),
                    cx - 4.0,
                    cy - rr,
                    Align::Right,
                    0.0,
                ));
            }
        }
    }
}
