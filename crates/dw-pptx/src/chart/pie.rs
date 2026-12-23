//! Pie and doughnut charts.
use super::layout::{series_name, L};
use super::model::*;
use super::out::*;

fn at(cx: f64, cy: f64, r: f64, deg: f64) -> (f64, f64) {
    let a = deg.to_radians();
    (cx + r * a.sin(), cy - r * a.cos())
}

impl L<'_> {
    pub(super) fn pie(&mut self, avail: Rect) {
        let Some(g) = self
            .cs
            .groups
            .iter()
            .find(|g| matches!(g.kind, Kind::Pie | Kind::Doughnut))
        else {
            return;
        };
        let doughnut = g.kind == Kind::Doughnut;
        let series: Vec<&Series> = if doughnut {
            g.series.iter().collect()
        } else {
            g.series.iter().take(1).collect()
        };
        if series.is_empty() {
            return;
        }
        let max_expl = series
            .iter()
            .flat_map(|s| s.dpts.iter().filter_map(|d| d.explosion).chain(s.explosion))
            .fold(0.0, f64::max);
        let mut rect = avail;
        if let Some(m) = self.cs.plot_layout.as_ref().filter(|m| m.inner) {
            if let Some(r) = self.manual_rect(m) {
                rect = r;
            }
        }
        let side = rect.w.min(rect.h);
        let labelled = series.iter().any(|s| self.dlbls_for(g, s).is_some());
        let r_out = side * if labelled { 0.42 } else { 0.49 } / (1.0 + max_expl / 100.0);
        let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        self.plot = Some(Rect {
            x: cx - r_out,
            y: cy - r_out,
            w: 2.0 * r_out,
            h: 2.0 * r_out,
        });
        let hole = if doughnut {
            (g.hole_size / 100.0).clamp(0.1, 0.9)
        } else {
            0.0
        };
        let r_in0 = r_out * hole;
        let ring = (r_out - r_in0) / series.len() as f64;
        let mut labels: Vec<Item> = vec![];
        for (ri, s) in series.iter().enumerate() {
            let vals: Vec<f64> = s.vals.iter().map(|v| v.unwrap_or(0.0).max(0.0)).collect();
            let total: f64 = vals.iter().sum();
            if total <= 0.0 {
                continue;
            }
            let (ro, rn) = (r_in0 + ring * (ri as f64 + 1.0), r_in0 + ring * ri as f64);
            let (ro, rn) = if doughnut { (ro, rn) } else { (r_out, 0.0) };
            let d = self.dlbls_for(g, s).cloned();
            let tx = d.as_ref().map(|d| self.label_tx(d));
            let sname = series_name(s, ri);
            let mut a0 = g.first_slice_ang;
            for (i, v) in vals.iter().enumerate() {
                if *v <= 0.0 {
                    continue;
                }
                let sweep = v / total * 360.0;
                let a1 = a0 + sweep;
                let mid = (a0 + a1) / 2.0;
                let expl = s
                    .dpts
                    .iter()
                    .find(|p| p.idx == i)
                    .and_then(|p| p.explosion)
                    .or(s.explosion)
                    .unwrap_or(0.0);
                let (ox, oy) = if expl > 0.0 {
                    let o = at(0.0, 0.0, r_out * expl / 100.0, mid);
                    (o.0, o.1)
                } else {
                    (0.0, 0.0)
                };
                let (ccx, ccy) = (cx + ox, cy + oy);
                let mut p = P::default();
                let large = sweep > 180.0;
                if sweep >= 359.99 {
                    if rn > 0.0 {
                        p.circle(ccx, ccy, ro);
                        p.circle(ccx, ccy, rn);
                    } else {
                        p.circle(ccx, ccy, ro);
                    }
                } else if rn > 0.0 {
                    let s0 = at(ccx, ccy, ro, a0);
                    let s1 = at(ccx, ccy, ro, a1);
                    let e1 = at(ccx, ccy, rn, a1);
                    let e0 = at(ccx, ccy, rn, a0);
                    p.m(s0.0, s0.1)
                        .a(ro, ro, large, true, s1.0, s1.1)
                        .l(e1.0, e1.1)
                        .a(rn, rn, large, false, e0.0, e0.1)
                        .z();
                } else {
                    let s0 = at(ccx, ccy, ro, a0);
                    let s1 = at(ccx, ccy, ro, a1);
                    p.m(ccx, ccy)
                        .l(s0.0, s0.1)
                        .a(ro, ro, large, true, s1.0, s1.1)
                        .z();
                }
                let dpt = s.dpts.iter().find(|q| q.idx == i);
                let fill = Some(self.point_color(g, s, i));
                let stroke = match dpt {
                    Some(q) if q.sp.line.is_some() => self.env.stroke_of(&q.sp, None),
                    _ => self.env.stroke_of(&s.sp, None),
                };
                self.body.push(Item::Path {
                    d: p.0,
                    fill,
                    stroke,
                });
                if let (Some(d), Some(tx)) = (&d, &tx) {
                    if let Some(text) = self.label_text(d, s, &sname, i, *v, Some(v / total)) {
                        let tw = self.env.width(tx, &text);
                        let lh = self.env.lh(tx);
                        let half = (tw * tw + lh * lh).sqrt() / 2.0;
                        let pos = d.pos.as_deref().unwrap_or("bestFit");
                        let (lx, ly, al) = match pos {
                            "outEnd" => {
                                let q = at(ccx, ccy, ro + 6.0, mid);
                                let al = if mid.to_radians().sin() > 0.3 {
                                    Align::Left
                                } else if mid.to_radians().sin() < -0.3 {
                                    Align::Right
                                } else {
                                    Align::Center
                                };
                                (q.0, q.1, al)
                            }
                            "ctr" => {
                                let q = at(ccx, ccy, (ro + rn) / 2.0, mid);
                                (q.0, q.1, Align::Center)
                            }
                            _ => {
                                let r = if doughnut {
                                    (ro + rn) / 2.0
                                } else {
                                    (ro - half - 2.0).max(ro * 0.5)
                                };
                                let q = at(ccx, ccy, r, mid);
                                (q.0, q.1, Align::Center)
                            }
                        };
                        labels.push(self.text(tx, &text, lx, ly, al, 0.0));
                    }
                }
                a0 = a1;
            }
        }
        self.front.extend(labels);
    }
}
