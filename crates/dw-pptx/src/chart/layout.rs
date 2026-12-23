//! Chart layout: title, legend, plot area, axes, series. Everything is computed in the frame's
//! pixel space; text is measured through the same `Measurer` the draw side paints with.
use super::fmt::{auto_scale, format_number, Scale};
use super::model::*;
use super::out::*;
use super::style::{Env, Tx};
use crate::color::{Rgba, SchemeColor};

pub(super) struct L<'a> {
    pub cs: &'a ChartSpace,
    pub env: &'a Env<'a>,
    pub w: f64,
    pub h: f64,
    pub base: Tx,
    pub text_color: Rgba,
    pub base_pt: f64,
    pub plot: Option<Rect>,
    pub bg: Vec<Item>,
    pub body: Vec<Item>,
    pub front: Vec<Item>,
    pub notes: Vec<String>,
}

/// One legend entry.
struct Entry {
    label: String,
    color: Rgba,
    line: Option<Stroke>,
    marker: Option<String>,
    key_w: f64,
    text_w: f64,
}

pub fn layout(cs: &ChartSpace, w: f64, h: f64, env: &Env) -> ChartLayout {
    let text_color = env.scheme(SchemeColor::Tx1);
    let base_pt = cs.fmt.sz.map(|v| v as f64 / 100.0).unwrap_or(10.0);
    let mut l = L {
        cs,
        env,
        w,
        h,
        base: env.tx(&[&cs.fmt], base_pt, false, text_color),
        text_color,
        base_pt,
        plot: None,
        bg: vec![],
        body: vec![],
        front: vec![],
        notes: vec![],
    };
    l.run();
    let mut items = std::mem::take(&mut l.bg);
    items.append(&mut l.body);
    items.append(&mut l.front);
    let mut seen: Vec<String> = Vec::new();
    for n in l.notes.iter().chain(cs.skipped.iter()) {
        if !seen.contains(n) {
            seen.push(n.clone());
            items.push(Item::Skip(n.clone()));
        }
    }
    ChartLayout {
        width: w,
        height: h,
        plot: l.plot,
        items,
    }
}

pub(super) fn series_name(s: &Series, n: usize) -> String {
    if s.name.is_empty() {
        format!("Series {}", n + 1)
    } else {
        s.name.clone()
    }
}

impl<'a> L<'a> {
    fn run(&mut self) {
        let cs = self.cs;
        if cs.space_sp.fill.is_some() || cs.space_sp.line.is_some() {
            let fill = self.env.fill_of(&cs.space_sp, None);
            let stroke = self.env.stroke_of(&cs.space_sp, None);
            self.bg.push(Item::Rect {
                x: 0.0,
                y: 0.0,
                w: self.w,
                h: self.h,
                fill,
                stroke,
            });
        }
        let pad_x = (self.w * 0.012).max(6.0);
        let pad_y = (self.h * 0.02).max(6.0);
        let mut avail = Rect {
            x: pad_x,
            y: pad_y,
            w: self.w - 2.0 * pad_x,
            h: self.h - 2.0 * pad_y,
        };
        self.title(&mut avail);
        self.legend(&mut avail);
        if let Some(m) = &cs.plot_layout {
            if !m.inner {
                if let Some(r) = self.manual_rect(m) {
                    avail = r;
                }
            }
        }
        let primary = cs
            .groups
            .iter()
            .find(|g| g.kind != Kind::Unsupported)
            .map(|g| g.kind);
        match primary {
            Some(Kind::Bar) | Some(Kind::Line) | Some(Kind::Area) | Some(Kind::Scatter) => {
                self.cartesian(avail)
            }
            Some(Kind::Pie) | Some(Kind::Doughnut) => self.pie(avail),
            Some(Kind::Radar) => self.radar(avail),
            _ => {}
        }
    }

    pub(super) fn manual_rect(&self, m: &ManualLayout) -> Option<Rect> {
        let (x, y, w, h) = (m.x?, m.y?, m.w?, m.h?);
        if !m.x_edge || !m.y_edge {
            return None;
        }
        Some(Rect {
            x: x * self.w,
            y: y * self.h,
            w: w * self.w,
            h: h * self.h,
        })
    }

    /// Baseline for text whose vertical middle is `cy`.
    pub(super) fn baseline(&self, t: &Tx, cy: f64) -> f64 {
        let m = self.env.metrics(t);
        cy + (m.ascent - m.descent) / 2.0
    }

    pub(super) fn text(&self, t: &Tx, s: &str, x: f64, cy: f64, align: Align, rot: f64) -> Item {
        Item::Text(Text {
            x,
            y: self.baseline(t, cy),
            text: s.to_string(),
            font: self.env.font(t),
            size_px: t.size_px,
            color: t.color,
            align,
            rot_deg: rot,
            width: self.env.width(t, s),
        })
    }

    // ── title ────────────────────────────────────────────────────────────

    fn series_count(&self) -> usize {
        self.cs.groups.iter().map(|g| g.series.len()).sum()
    }

    fn title(&mut self, avail: &mut Rect) {
        let cs = self.cs;
        let mut lines: Vec<String> = vec![];
        let mut fmt = TextFmt::default();
        let mut overlay = false;
        let mut layout = None;
        let mut sp = Fmt::default();
        match &cs.title {
            Some(t) => {
                lines = t.lines.clone();
                fmt = t.fmt.clone();
                overlay = t.overlay;
                layout = t.layout.clone();
                sp = t.sp.clone();
                if lines.iter().all(|l| l.is_empty()) && self.series_count() == 1 {
                    lines = vec![self.first_series_name()];
                }
            }
            None if !cs.auto_title_deleted && self.series_count() == 1 => {
                lines = vec![self.first_series_name()];
            }
            None => {}
        }
        if lines.iter().all(|l| l.is_empty()) {
            return;
        }
        let tx = self
            .env
            .tx(&[&fmt, &cs.fmt], self.base_pt * 1.4, false, self.text_color);
        let lh = self.env.lh(&tx);
        let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
        let widths = self.env.widths(&tx, &refs);
        let tw = widths.iter().cloned().fold(0.0, f64::max);
        let th = lh * lines.len() as f64;
        let (x0, y0) = match layout
            .as_ref()
            .and_then(|m| Some((m.x?, m.y?, m.x_edge, m.y_edge)))
        {
            Some((x, y, true, true)) => (x * self.w, y * self.h),
            _ => (avail.x + (avail.w - tw) / 2.0, avail.y),
        };
        if sp.fill.is_some() || sp.line.is_some() {
            let fill = self.env.fill_of(&sp, None);
            let stroke = self.env.stroke_of(&sp, None);
            self.front.push(Item::Rect {
                x: x0 - 4.0,
                y: y0 - 2.0,
                w: tw + 8.0,
                h: th + 4.0,
                fill,
                stroke,
            });
        }
        for (i, line) in lines.iter().enumerate() {
            let cx = x0 + tw / 2.0;
            let cy = y0 + lh * (i as f64 + 0.5);
            self.front
                .push(self.text(&tx, line, cx, cy, Align::Center, 0.0));
        }
        if !overlay && layout.is_none() {
            let gap = (self.h * 0.027).max(8.0);
            avail.y += th + gap;
            avail.h -= th + gap;
        }
    }

    fn first_series_name(&self) -> String {
        self.cs
            .groups
            .iter()
            .flat_map(|g| g.series.iter())
            .next()
            .map(|s| series_name(s, 0))
            .unwrap_or_default()
    }

    // ── legend ───────────────────────────────────────────────────────────

    fn legend_entries(&self, tx: &Tx, del: &[usize]) -> Vec<Entry> {
        let cs = self.cs;
        let env = self.env;
        let mut e: Vec<Entry> = vec![];
        let first = cs.groups.iter().find(|g| g.kind != Kind::Unsupported);
        let by_point = first
            .map(|g| {
                matches!(g.kind, Kind::Pie | Kind::Doughnut)
                    || (g.vary_colors && g.series.len() == 1 && g.kind == Kind::Bar)
            })
            .unwrap_or(false);
        if by_point {
            let g = first.unwrap();
            if let Some(s) = g.series.first() {
                for (i, c) in self.point_labels(s).iter().enumerate() {
                    e.push(Entry {
                        label: c.clone(),
                        color: self.point_color(g, s, i),
                        line: None,
                        marker: None,
                        key_w: 7.0,
                        text_w: 0.0,
                    });
                }
            }
        } else {
            let mut n = 0;
            for g in cs.groups.iter().filter(|g| g.kind != Kind::Unsupported) {
                let mut es: Vec<Entry> = vec![];
                for s in &g.series {
                    let color = env.fill_of(&s.sp, Some(env.auto_color(s.idx)));
                    let is_line = matches!(g.kind, Kind::Line | Kind::Scatter)
                        || (g.kind == Kind::Radar && !g.filled);
                    let line = if is_line {
                        let st = self.series_stroke(g, s);
                        st.or(Some(Stroke {
                            color: color.unwrap_or(env.auto_color(s.idx)),
                            width: 3.0,
                            dash: vec![],
                            round: true,
                        }))
                        .filter(|_| self.has_line(g, s))
                    } else {
                        None
                    };
                    let line_color = line.as_ref().map(|l| l.color);
                    let marker = self.marker_symbol(g, s);
                    es.push(Entry {
                        label: series_name(s, n),
                        color: line_color
                            .or(env.fill_of(&s.sp, None))
                            .unwrap_or(env.auto_color(s.idx)),
                        key_w: if line.is_some() { 24.0 } else { 7.0 },
                        line,
                        marker,
                        text_w: 0.0,
                    });
                    n += 1;
                }
                if g.kind == Kind::Bar && g.horizontal && g.grouping == Grouping::Clustered {
                    es.reverse();
                }
                e.extend(es);
            }
        }
        let mut idx = 0;
        e.retain(|_| {
            idx += 1;
            !del.contains(&(idx - 1))
        });
        let labels: Vec<&str> = e.iter().map(|x| x.label.as_str()).collect();
        let w = env.widths(tx, &labels);
        for (x, w) in e.iter_mut().zip(w) {
            x.text_w = w;
        }
        e
    }

    fn legend(&mut self, avail: &mut Rect) {
        let Some(lg) = self.cs.legend.clone() else {
            return;
        };
        if self.cs.groups.iter().all(|g| g.kind == Kind::Unsupported) {
            return;
        }
        let tx = self.env.tx(
            &[&lg.fmt, &self.cs.fmt],
            self.base_pt,
            false,
            self.text_color,
        );
        let entries = self.legend_entries(&tx, &lg.deleted_entries);
        if entries.is_empty() {
            return;
        }
        let lh = self.env.lh(&tx);
        let gap_in = 4.0;
        let entry_w: Vec<f64> = entries
            .iter()
            .map(|e| e.key_w + gap_in + e.text_w)
            .collect();
        let manual = lg.layout.as_ref().and_then(|m| self.manual_rect(m));
        let vertical = matches!(lg.pos.as_str(), "r" | "l" | "tr");
        // (rect, positions of entries)
        let sep = 14.0;
        let mut rect;
        let mut slots: Vec<(f64, f64)> = vec![];
        if vertical {
            let rows_h = lh + 4.0;
            let width = entry_w.iter().cloned().fold(0.0, f64::max) + 10.0;
            let height = rows_h * entries.len() as f64 + 4.0;
            rect = Rect {
                x: if lg.pos == "l" {
                    avail.x
                } else {
                    avail.right() - width
                },
                y: if lg.pos == "tr" {
                    avail.y
                } else {
                    avail.y + (avail.h - height) / 2.0
                },
                w: width,
                h: height,
            };
            for i in 0..entries.len() {
                slots.push((rect.x + 5.0, rect.y + 2.0 + rows_h * (i as f64 + 0.5)));
            }
        } else {
            // flow into rows
            let max_w = avail.w;
            let mut rows: Vec<Vec<usize>> = vec![vec![]];
            let mut cur = 0.0;
            for (i, w) in entry_w.iter().enumerate() {
                if cur > 0.0 && cur + sep + w > max_w {
                    rows.push(vec![]);
                    cur = 0.0;
                }
                if cur > 0.0 {
                    cur += sep;
                }
                cur += w;
                rows.last_mut().unwrap().push(i);
            }
            let row_h = lh + 4.0;
            let height = row_h * rows.len() as f64 + 2.0;
            let widest = rows
                .iter()
                .map(|r| r.iter().map(|i| entry_w[*i]).sum::<f64>() + sep * (r.len() as f64 - 1.0))
                .fold(0.0, f64::max);
            rect = Rect {
                x: avail.x + (avail.w - widest) / 2.0,
                y: if lg.pos == "t" {
                    avail.y
                } else {
                    avail.bottom() - height
                },
                w: widest,
                h: height,
            };
            slots = vec![(0.0, 0.0); entries.len()];
            for (ri, r) in rows.iter().enumerate() {
                let rw: f64 =
                    r.iter().map(|i| entry_w[*i]).sum::<f64>() + sep * (r.len() as f64 - 1.0);
                let mut x = avail.x + (avail.w - rw) / 2.0;
                for i in r {
                    slots[*i] = (x, rect.y + 1.0 + row_h * (ri as f64 + 0.5));
                    x += entry_w[*i] + sep;
                }
            }
        }
        if let Some(m) = manual {
            // a manual legend keeps its own rect; entries are laid out from its top-left
            let dx = m.x - rect.x;
            let dy = m.y - rect.y;
            for s in slots.iter_mut() {
                s.0 += dx;
                s.1 += dy;
            }
            rect = Rect {
                x: m.x,
                y: m.y,
                w: rect.w,
                h: rect.h,
            };
        } else if !lg.overlay {
            match lg.pos.as_str() {
                "r" | "tr" => {
                    let d = rect.w + (self.w * 0.02).max(6.0);
                    avail.w -= d;
                }
                "l" => {
                    let d = rect.w + (self.w * 0.02).max(6.0);
                    avail.x += d;
                    avail.w -= d;
                }
                "t" => {
                    let d = rect.h + (self.h * 0.02).max(6.0);
                    avail.y += d;
                    avail.h -= d;
                }
                _ => {
                    let d = rect.h + (self.h * 0.02).max(6.0);
                    avail.h -= d;
                }
            }
        }
        if lg.sp.fill.is_some() || lg.sp.line.is_some() {
            let fill = self.env.fill_of(&lg.sp, None);
            let stroke = self.env.stroke_of(&lg.sp, None);
            self.front.push(Item::Rect {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                fill,
                stroke,
            });
        }
        for (e, (x, cy)) in entries.iter().zip(slots) {
            match &e.line {
                Some(st) => {
                    let mut p = P::default();
                    p.m(x, cy).l(x + e.key_w, cy);
                    self.front.push(Item::Path {
                        d: p.0,
                        fill: None,
                        stroke: Some(Stroke {
                            width: st.width.min(3.0),
                            ..st.clone()
                        }),
                    });
                    if let Some(sym) = &e.marker {
                        self.marker_item(
                            sym,
                            x + e.key_w / 2.0,
                            cy,
                            7.0,
                            Some(e.color),
                            None,
                            true,
                        );
                    }
                }
                None if e.marker.is_some() => {
                    let sym = e.marker.clone().unwrap_or_default();
                    self.marker_item(&sym, x + e.key_w / 2.0, cy, 7.0, Some(e.color), None, true);
                }
                None => {
                    self.front.push(Item::Rect {
                        x,
                        y: cy - e.key_w / 2.0,
                        w: e.key_w,
                        h: e.key_w,
                        fill: Some(e.color),
                        stroke: None,
                    });
                }
            }
            self.front
                .push(self.text(&tx, &e.label, x + e.key_w + gap_in, cy, Align::Left, 0.0));
        }
    }

    // ── colors and series styling ────────────────────────────────────────

    pub(super) fn point_labels(&self, s: &Series) -> Vec<String> {
        let n = s.vals.len().max(s.cats.len());
        (0..n)
            .map(|i| {
                s.cats
                    .get(i)
                    .filter(|c| !c.is_empty())
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string())
            })
            .collect()
    }

    /// Fill color of point `i` of a series that varies by point (pie slices, varied bars).
    pub(super) fn point_color(&self, g: &Group, s: &Series, i: usize) -> Rgba {
        if let Some(d) = s.dpts.iter().find(|d| d.idx == i) {
            if let Some(c) = self.env.fill_of(&d.sp, None) {
                return c;
            }
        }
        let _ = g;
        self.env.auto_color(i)
    }

    pub(super) fn series_fill(&self, g: &Group, s: &Series) -> Option<Rgba> {
        let _ = g;
        self.env.fill_of(&s.sp, Some(self.env.auto_color(s.idx)))
    }

    /// Series line: explicit `a:ln`, else the automatic color at 2.25 pt.
    pub(super) fn series_stroke(&self, g: &Group, s: &Series) -> Option<Stroke> {
        let _ = g;
        let def = Stroke {
            color: self.env.auto_color(s.idx),
            width: 3.0,
            dash: vec![],
            round: true,
        };
        self.env.stroke_of(&s.sp, Some(def))
    }

    /// Whether a line series draws its line (scatter style and `a:ln` decide).
    pub(super) fn has_line(&self, g: &Group, s: &Series) -> bool {
        if let Some(l) = &s.sp.line {
            if matches!(l.fill, Some(crate::model::fill::Fill::None)) {
                return false;
            }
            return true;
        }
        match g.kind {
            Kind::Scatter => g.style_lines,
            _ => true,
        }
    }

    /// Marker symbol name for a series, `None` = no marker.
    pub(super) fn marker_symbol(&self, g: &Group, s: &Series) -> Option<String> {
        if !matches!(g.kind, Kind::Line | Kind::Scatter | Kind::Radar) {
            return None;
        }
        if let Some(m) = &s.marker {
            if let Some(sym) = &m.symbol {
                return if sym == "none" {
                    None
                } else {
                    Some(sym.clone())
                };
            }
        }
        let auto = [
            "diamond", "square", "triangle", "x", "star", "circle", "plus",
        ];
        let on = match g.kind {
            Kind::Scatter => true,
            Kind::Radar => g.markers && !g.filled && s.marker.is_some(),
            _ => g.markers || s.marker.is_some(),
        };
        if on {
            Some(auto[s.idx % auto.len()].to_string())
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn marker_item(
        &mut self,
        sym: &str,
        cx: f64,
        cy: f64,
        size: f64,
        fill: Option<Rgba>,
        stroke: Option<Stroke>,
        front: bool,
    ) {
        let r = size / 2.0;
        let mut p = P::default();
        let mut filled = true;
        let mut sk = stroke;
        match sym {
            "circle" => {
                p.circle(cx, cy, r);
            }
            "square" => {
                p.m(cx - r, cy - r)
                    .l(cx + r, cy - r)
                    .l(cx + r, cy + r)
                    .l(cx - r, cy + r)
                    .z();
            }
            "diamond" => {
                p.m(cx, cy - r)
                    .l(cx + r, cy)
                    .l(cx, cy + r)
                    .l(cx - r, cy)
                    .z();
            }
            "triangle" => {
                p.m(cx, cy - r).l(cx + r, cy + r).l(cx - r, cy + r).z();
            }
            "dot" => {
                p.circle(cx, cy, r * 0.5);
            }
            "dash" => {
                p.m(cx - r, cy - r * 0.25)
                    .l(cx + r, cy - r * 0.25)
                    .l(cx + r, cy + r * 0.25)
                    .l(cx - r, cy + r * 0.25)
                    .z();
            }
            "x" | "plus" | "star" => {
                filled = false;
                if sym == "x" || sym == "star" {
                    p.m(cx - r, cy - r).l(cx + r, cy + r);
                    p.m(cx + r, cy - r).l(cx - r, cy + r);
                }
                if sym == "plus" || sym == "star" {
                    p.m(cx - r, cy).l(cx + r, cy);
                    p.m(cx, cy - r).l(cx, cy + r);
                }
                if sk.is_none() {
                    sk = fill.map(|c| Stroke {
                        color: c,
                        width: 1.5,
                        dash: vec![],
                        round: false,
                    });
                }
            }
            _ => {
                p.circle(cx, cy, r);
            }
        }
        let it = Item::Path {
            d: p.0,
            fill: if filled { fill } else { None },
            stroke: sk,
        };
        if front {
            self.front.push(it)
        } else {
            self.body.push(it)
        }
    }

    // ── data labels ──────────────────────────────────────────────────────

    pub(super) fn dlbls_for<'b>(&self, g: &'b Group, s: &'b Series) -> Option<&'b DLbls> {
        let d = s.dlbls.as_ref().or(g.dlbls.as_ref())?;
        if d.delete || !(d.show_val || d.show_cat || d.show_ser || d.show_pct) {
            return None;
        }
        Some(d)
    }

    /// Label text for point `i`.
    pub(super) fn label_text(
        &self,
        d: &DLbls,
        s: &Series,
        sname: &str,
        i: usize,
        v: f64,
        pct: Option<f64>,
    ) -> Option<String> {
        if d.deleted_pts.contains(&i) {
            return None;
        }
        let mut parts: Vec<String> = vec![];
        if d.show_ser {
            parts.push(sname.to_string());
        }
        if d.show_cat {
            parts.push(
                s.cats
                    .get(i)
                    .cloned()
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| (i + 1).to_string()),
            );
        }
        if d.show_val {
            let code = match (&d.num_fmt, d.source_linked) {
                (Some(c), false) => c.clone(),
                _ => s.fmt_code.clone(),
            };
            parts.push(format_number(v, &code));
        }
        if d.show_pct {
            let p = pct.unwrap_or(0.0);
            let code = match (&d.num_fmt, d.source_linked) {
                (Some(c), false) if c.contains('%') => c.clone(),
                _ => "0%".to_string(),
            };
            parts.push(format_number(p, &code));
        }
        if parts.is_empty() {
            return None;
        }
        let sep = d.separator.clone().unwrap_or_else(|| ", ".into());
        Some(parts.join(&sep))
    }

    pub(super) fn label_tx(&self, d: &DLbls) -> Tx {
        self.env.tx(
            &[&d.fmt, &self.cs.fmt],
            self.base_pt,
            false,
            self.text_color,
        )
    }

    pub(super) fn axis_by_id(&self, id: i64) -> Option<&'a Axis> {
        self.cs.axes.iter().find(|a| a.id == id)
    }
}

// ── cartesian charts ─────────────────────────────────────────────────────

struct Cart {
    inner: Rect,
    hz: bool,
    n: usize,
    between: bool,
    cat_rev: bool,
}

impl Cart {
    fn slot(&self) -> f64 {
        let len = if self.hz { self.inner.h } else { self.inner.w };
        if self.between || self.n < 2 {
            len / self.n.max(1) as f64
        } else {
            len / (self.n - 1) as f64
        }
    }

    /// Coordinate of category `i` along the category direction.
    fn cat(&self, i: f64) -> f64 {
        let off = if self.between { i + 0.5 } else { i };
        let d = off * self.slot();
        if self.hz {
            if self.cat_rev {
                self.inner.y + d
            } else {
                self.inner.bottom() - d
            }
        } else if self.cat_rev {
            self.inner.right() - d
        } else {
            self.inner.x + d
        }
    }

    /// Coordinate of value `v` along the value direction.
    fn val(&self, sc: &Scale, rev: bool, v: f64) -> f64 {
        let t = ((v - sc.min) / (sc.max - sc.min)).clamp(-0.5, 1.5);
        let t = if rev { 1.0 - t } else { t };
        if self.hz {
            self.inner.x + t * self.inner.w
        } else {
            self.inner.bottom() - t * self.inner.h
        }
    }

    fn pt(&self, cat: f64, val: f64) -> (f64, f64) {
        if self.hz {
            (val, cat)
        } else {
            (cat, val)
        }
    }
}

struct ValAx<'a> {
    ax: Option<&'a Axis>,
    scale: Scale,
    fmt_code: String,
}

fn is_cat(a: &Axis) -> bool {
    matches!(a.kind, AxisKind::Cat | AxisKind::Date)
}

impl<'a> L<'a> {
    fn cart_groups(&self) -> Vec<&'a Group> {
        self.cs
            .groups
            .iter()
            .filter(|g| matches!(g.kind, Kind::Bar | Kind::Line | Kind::Area | Kind::Scatter))
            .collect()
    }

    /// (category axis or x axis, value or y axis) of a group.
    fn group_axes(&self, g: &Group) -> (Option<&'a Axis>, Option<&'a Axis>) {
        let axes: Vec<&Axis> = g
            .ax_ids
            .iter()
            .filter_map(|i| self.axis_by_id(*i))
            .collect();
        if g.kind == Kind::Scatter {
            return (axes.first().copied(), axes.get(1).copied());
        }
        let cat = axes.iter().copied().find(|a| is_cat(a));
        let val = axes
            .iter()
            .copied()
            .find(|a| a.kind == AxisKind::Val)
            .or_else(|| axes.iter().copied().find(|a| !is_cat(a)));
        (cat.or(axes.first().copied()), val)
    }

    /// Data extent of the groups sharing one value axis: (min, max, percent-stacked).
    fn extent(&self, groups: &[&Group], x_axis: bool) -> (f64, f64, bool) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut percent = false;
        for g in groups {
            let stacked = matches!(g.grouping, Grouping::Stacked | Grouping::PercentStacked)
                && matches!(g.kind, Kind::Bar | Kind::Line | Kind::Area);
            if g.grouping == Grouping::PercentStacked && stacked {
                percent = true;
            }
            if g.kind == Kind::Scatter && x_axis {
                for s in &g.series {
                    for v in s.xs.iter().flatten() {
                        lo = lo.min(*v);
                        hi = hi.max(*v);
                    }
                }
                continue;
            }
            if stacked {
                let n = g.series.iter().map(|s| s.vals.len()).max().unwrap_or(0);
                for i in 0..n {
                    let (mut p, mut q) = (0.0, 0.0);
                    for s in &g.series {
                        let v = s.vals.get(i).copied().flatten().unwrap_or(0.0);
                        if v >= 0.0 {
                            p += v
                        } else {
                            q += v
                        }
                    }
                    lo = lo.min(q);
                    hi = hi.max(p);
                }
            } else {
                for s in &g.series {
                    for v in s.vals.iter().flatten() {
                        lo = lo.min(*v);
                        hi = hi.max(*v);
                    }
                }
            }
            if matches!(g.kind, Kind::Bar | Kind::Area) && lo.is_finite() {
                lo = lo.min(0.0);
                hi = hi.max(0.0);
            }
        }
        (lo, hi, percent)
    }

    fn val_axis_info(&self, groups: &[&Group], ax: Option<&'a Axis>, x_axis: bool) -> ValAx<'a> {
        let (lo, hi, percent) = self.extent(groups, x_axis);
        let (lo, hi) = if lo.is_finite() { (lo, hi) } else { (0.0, 1.0) };
        let scale = auto_scale(
            lo,
            hi,
            ax.and_then(|a| a.min),
            ax.and_then(|a| a.max),
            ax.and_then(|a| a.major_unit),
            percent,
        );
        let series_code = groups
            .iter()
            .flat_map(|g| g.series.iter())
            .map(|s| s.fmt_code.clone())
            .find(|c| !c.is_empty())
            .unwrap_or_default();
        let fmt_code = match ax {
            Some(a) if a.num_fmt.is_some() && !a.source_linked => a.num_fmt.clone().unwrap(),
            _ if percent => "0%".to_string(),
            Some(a) if a.num_fmt.is_some() && series_code.is_empty() => a.num_fmt.clone().unwrap(),
            _ => series_code,
        };
        ValAx {
            ax,
            scale,
            fmt_code,
        }
    }

    fn val_labels(&self, v: &ValAx) -> Vec<(f64, String)> {
        v.scale
            .ticks()
            .into_iter()
            .map(|t| (t, format_number(t, &v.fmt_code)))
            .collect()
    }

    fn axis_tx(&self, ax: Option<&Axis>) -> Tx {
        let none = TextFmt::default();
        let f = ax.map(|a| &a.fmt).unwrap_or(&none);
        self.env
            .tx(&[f, &self.cs.fmt], self.base_pt, false, self.text_color)
    }

    fn axis_title_size(&self, ax: Option<&Axis>) -> (Vec<String>, Tx, f64) {
        let Some(t) = ax.and_then(|a| a.title.as_ref()) else {
            return (vec![], self.base.clone(), 0.0);
        };
        if t.lines.iter().all(|l| l.is_empty()) {
            return (vec![], self.base.clone(), 0.0);
        }
        let tx = self
            .env
            .tx(&[&t.fmt, &self.cs.fmt], self.base_pt, true, self.text_color);
        let h = self.env.lh(&tx) * t.lines.len() as f64;
        (t.lines.clone(), tx, h)
    }

    fn cartesian(&mut self, avail: Rect) {
        let groups = self.cart_groups();
        let Some(g0) = groups.first().copied() else {
            return;
        };
        let hz = g0.kind == Kind::Bar && g0.horizontal;
        let scatter = g0.kind == Kind::Scatter;
        let (cat_ax, val_ax) = self.group_axes(g0);
        let val_id = val_ax.map(|a| a.id);
        let prim: Vec<&Group> = groups
            .iter()
            .copied()
            .filter(|g| self.group_axes(g).1.map(|a| a.id) == val_id)
            .collect();
        let sec: Vec<&Group> = groups
            .iter()
            .copied()
            .filter(|g| self.group_axes(g).1.map(|a| a.id) != val_id)
            .collect();
        let sec_ax = sec.first().and_then(|g| self.group_axes(g).1);
        let pv = self.val_axis_info(&prim, val_ax, false);
        let sv = if sec.is_empty() {
            None
        } else {
            Some(self.val_axis_info(&sec, sec_ax, false))
        };
        // x scale for scatter
        let xv = if scatter {
            Some(self.val_axis_info(&prim, cat_ax, true))
        } else {
            None
        };
        // categories
        let cats: Vec<String> = prim
            .iter()
            .chain(sec.iter())
            .flat_map(|g| g.series.iter())
            .map(|s| &s.cats)
            .find(|c| !c.is_empty())
            .cloned()
            .unwrap_or_default();
        let n = if scatter {
            1
        } else {
            groups
                .iter()
                .flat_map(|g| g.series.iter())
                .map(|s| s.vals.len().max(s.cats.len()))
                .max()
                .unwrap_or(0)
                .max(1)
        };
        let cat_labels: Vec<String> = (0..n)
            .map(|i| {
                cats.get(i)
                    .filter(|c| !c.is_empty())
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string())
            })
            .collect();
        let between = !(prim
            .first()
            .map(|g| matches!(g.kind, Kind::Area | Kind::Line))
            .unwrap_or(false)
            && pv.ax.map(|a| a.cross_between == "midCat").unwrap_or(false));
        let cat_rev = cat_ax.map(|a| a.reversed).unwrap_or(false);
        let v_rev = val_ax.map(|a| a.reversed).unwrap_or(false);

        // ── space for labels ──
        let cat_tx = self.axis_tx(cat_ax);
        let val_tx = self.axis_tx(val_ax);
        let sec_tx = self.axis_tx(sec_ax);
        let cat_shown = cat_ax
            .map(|a| !a.delete && a.tick_lbl_pos != "none")
            .unwrap_or(false);
        let val_shown = val_ax
            .map(|a| !a.delete && a.tick_lbl_pos != "none")
            .unwrap_or(false);
        let tick = |a: Option<&Axis>| -> f64 {
            match a {
                Some(a) if !a.delete && matches!(a.major_tick.as_str(), "out" | "cross") => 5.0,
                _ => 0.0,
            }
        };
        let lblgap = 5.0;
        let pl = self.val_labels(&pv);
        let pl_w: Vec<f64> = self.env.widths(
            &val_tx,
            &pl.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(),
        );
        let max_vw = pl_w.iter().cloned().fold(0.0, f64::max);
        let val_lh = self.env.lh(&val_tx);
        let x_labels: Vec<(f64, String)> =
            xv.as_ref().map(|x| self.val_labels(x)).unwrap_or_default();
        let x_w: Vec<f64> = self.env.widths(
            &cat_tx,
            &x_labels.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(),
        );
        let cl: Vec<&str> = cat_labels.iter().map(|s| s.as_str()).collect();
        let cat_w = self.env.widths(&cat_tx, &cl);
        let max_cw = cat_w.iter().cloned().fold(0.0, f64::max);
        let cat_lh = self.env.lh(&cat_tx);

        let (vt_lines, vt_tx, vt_h) = self.axis_title_size(val_ax);
        let (ct_lines, ct_tx, ct_h) = self.axis_title_size(cat_ax);
        let (st_lines, st_tx, st_h) = self.axis_title_size(sec_ax);

        // horizontal (hz) charts swap which axis is on which side.
        let val_at_start = val_ax.map(|a| a.crosses != "max").unwrap_or(true);
        let cat_at_start = {
            // does the category axis sit on the minimum side of the value axis?
            let a = cat_ax;
            match a {
                Some(a) if a.crosses == "max" => false,
                Some(a)
                    if a.crosses_at
                        .map(|c| c > pv.scale.min + 1e-9)
                        .unwrap_or(false) =>
                {
                    false
                }
                Some(a) if a.crosses == "autoZero" => {
                    pv.scale.min >= 0.0 || pv.scale.max <= 0.0 && false
                }
                _ => true,
            }
        };
        let cat_lbl_low = cat_ax
            .map(|a| a.tick_lbl_pos == "low" || (a.tick_lbl_pos == "nextTo" && cat_at_start))
            .unwrap_or(false);
        let cat_lbl_high = cat_ax.map(|a| a.tick_lbl_pos == "high").unwrap_or(false);
        // the value axis sits at the first category; a reversed category axis puts that on the far side
        let val_far = val_at_start == cat_rev;
        let val_lbl_low = val_ax
            .map(|a| a.tick_lbl_pos == "low" || (a.tick_lbl_pos == "nextTo" && !val_far))
            .unwrap_or(false);
        let val_lbl_high = val_ax
            .map(|a| a.tick_lbl_pos == "high" || (a.tick_lbl_pos == "nextTo" && val_far))
            .unwrap_or(false);

        // category labels rotation is decided once the plot width is known: reserve with a guess
        // first, then redo (two passes).
        let mut cat_rot = 0.0f64;
        let mut inner = avail;
        for pass in 0..2 {
            let mut mm = [0.0f64; 4];
            let mut put = |side: usize, v: f64| mm[side] = mm[side].max(v);
            if !scatter {
                let cat_extent = if hz {
                    max_cw + lblgap + tick(cat_ax)
                } else if cat_rot != 0.0 {
                    let r = cat_rot.to_radians().abs();
                    max_cw * r.sin() + cat_lh * r.cos() + lblgap + tick(cat_ax)
                } else {
                    cat_lh + lblgap + tick(cat_ax)
                };
                let val_extent = if hz {
                    val_lh + 3.0
                } else {
                    max_vw + lblgap + tick(val_ax)
                };
                if cat_shown {
                    let side = if hz {
                        if cat_lbl_low {
                            0
                        } else if cat_lbl_high {
                            2
                        } else {
                            9
                        }
                    } else if cat_lbl_low {
                        3
                    } else if cat_lbl_high {
                        1
                    } else {
                        9
                    };
                    if side < 4 {
                        put(side, cat_extent);
                    }
                }
                if val_shown {
                    let side = if hz {
                        if val_lbl_low {
                            3
                        } else if val_lbl_high {
                            1
                        } else {
                            9
                        }
                    } else if val_lbl_low {
                        0
                    } else if val_lbl_high {
                        2
                    } else {
                        9
                    };
                    if side < 4 {
                        put(side, val_extent);
                    }
                }
                // half a tick label overhangs the plot at its ends
                if hz {
                    put(2, pl_w.last().copied().unwrap_or(0.0) / 2.0 + 2.0);
                    put(0, pl_w.first().copied().unwrap_or(0.0) / 2.0);
                    put(1, cat_lh / 2.0 + 1.0);
                } else {
                    put(1, val_lh / 2.0 + 1.0);
                    put(3, val_lh / 2.0);
                }
                if let (Some(s), Some(sax)) = (&sv, sec_ax) {
                    if !sax.delete && sax.tick_lbl_pos != "none" {
                        let w = self
                            .val_labels(s)
                            .iter()
                            .map(|x| self.env.width(&sec_tx, &x.1))
                            .fold(0.0, f64::max);
                        if hz {
                            put(1, self.env.lh(&sec_tx) + lblgap + tick(sec_ax));
                        } else {
                            put(2, w + lblgap + tick(sec_ax));
                        }
                    }
                }
            } else {
                // scatter: x labels below, y labels left
                put(3, cat_lh + lblgap + tick(cat_ax));
                put(0, max_vw + lblgap + tick(val_ax));
                put(1, val_lh / 2.0 + 1.0);
                put(2, x_w.last().copied().unwrap_or(0.0) / 2.0 + 2.0);
            }
            // axis titles sit outside the tick labels: their space adds up
            if vt_h > 0.0 {
                mm[if hz { 3 } else { 0 }] += vt_h + 4.0;
            }
            if ct_h > 0.0 {
                mm[if scatter || !hz { 3 } else { 0 }] += ct_h + 4.0;
            }
            if st_h > 0.0 {
                mm[2] += st_h + 4.0;
            }
            inner = Rect {
                x: avail.x + mm[0],
                y: avail.y + mm[1],
                w: (avail.w - mm[0] - mm[2]).max(10.0),
                h: (avail.h - mm[1] - mm[3]).max(10.0),
            };
            if pass == 0 && !scatter && !hz && cat_shown {
                let slot = inner.w / n as f64;
                if max_cw > slot * 0.92 && n > 1 {
                    cat_rot = -45.0;
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        if let Some(mrect) = self.cs.plot_layout.as_ref().filter(|m| m.inner) {
            if let Some(r) = self.manual_rect(mrect) {
                inner = r;
            }
        }
        self.plot = Some(inner);
        let cart = Cart {
            inner,
            hz,
            n,
            between,
            cat_rev,
        };

        // plot area fill
        if self.cs.plot_sp.fill.is_some() || self.cs.plot_sp.line.is_some() {
            let fill = self.env.fill_of(&self.cs.plot_sp, None);
            let stroke = self.env.stroke_of(&self.cs.plot_sp, None);
            self.bg.push(Item::Rect {
                x: inner.x,
                y: inner.y,
                w: inner.w,
                h: inner.h,
                fill,
                stroke,
            });
        }

        // ── gridlines ──
        let grid_default = Stroke {
            color: Rgba::rgb(0xD9, 0xD9, 0xD9),
            width: 1.0,
            dash: vec![],
            round: false,
        };
        if let Some(a) = val_ax {
            if let Some(gf) = &a.major_grid {
                let st = self.env.stroke_of(gf, Some(grid_default.clone()));
                if let Some(st) = st {
                    let ticks = if scatter && !hz {
                        pl.iter().map(|x| x.0).collect::<Vec<_>>()
                    } else {
                        pl.iter().map(|x| x.0).collect()
                    };
                    for t in ticks {
                        let c = cart.val(&pv.scale, v_rev, t);
                        let mut p = P::default();
                        if hz {
                            p.m(c, inner.y).l(c, inner.bottom());
                        } else {
                            p.m(inner.x, c).l(inner.right(), c);
                        }
                        self.body.push(Item::Path {
                            d: p.0,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
            }
        }
        if scatter {
            if let (Some(a), Some(x)) = (cat_ax, &xv) {
                if let Some(gf) = &a.major_grid {
                    if let Some(st) = self.env.stroke_of(gf, Some(grid_default.clone())) {
                        for (t, _) in &x_labels {
                            let cx =
                                inner.x + (t - x.scale.min) / (x.scale.max - x.scale.min) * inner.w;
                            let mut p = P::default();
                            p.m(cx, inner.y).l(cx, inner.bottom());
                            self.body.push(Item::Path {
                                d: p.0,
                                fill: None,
                                stroke: Some(st.clone()),
                            });
                        }
                    }
                }
            }
        }
        if !scatter {
            if let Some(a) = cat_ax {
                if let Some(gf) = &a.major_grid {
                    if let Some(st) = self.env.stroke_of(gf, Some(grid_default.clone())) {
                        for i in 0..=n {
                            let c = if between {
                                cart.cat(i as f64 - 0.5)
                            } else {
                                cart.cat(i as f64)
                            };
                            let mut p = P::default();
                            if hz {
                                p.m(inner.x, c).l(inner.right(), c);
                            } else {
                                p.m(c, inner.y).l(c, inner.bottom());
                            }
                            self.body.push(Item::Path {
                                d: p.0,
                                fill: None,
                                stroke: Some(st.clone()),
                            });
                        }
                    }
                }
            }
        }

        // ── series ──
        let cross_val = |a: Option<&Axis>, sc: &Scale| -> f64 {
            match a {
                Some(a) => match (a.crosses.as_str(), a.crosses_at) {
                    (_, Some(v)) => v.clamp(sc.min, sc.max),
                    ("max", _) => sc.max,
                    ("min", _) => sc.min,
                    _ => 0f64.clamp(sc.min, sc.max),
                },
                None => 0f64.clamp(sc.min, sc.max),
            }
        };
        let base_prim = cross_val(cat_ax, &pv.scale);
        let mut stack_state: Vec<Vec<(f64, f64)>> = vec![];
        let _ = &mut stack_state;
        for g in &groups {
            let (is_sec, sc, rev, base) = if sec.iter().any(|x| std::ptr::eq(*x, *g)) {
                let s = sv.as_ref().unwrap();
                let a = sec_ax;
                (
                    true,
                    s.scale,
                    a.map(|a| a.reversed).unwrap_or(false),
                    cross_val(self.group_axes(g).0, &s.scale),
                )
            } else {
                (false, pv.scale, v_rev, base_prim)
            };
            let _ = is_sec;
            match g.kind {
                Kind::Bar => self.bars(g, &cart, &sc, rev, base),
                Kind::Line | Kind::Area => self.lines(g, &cart, &sc, rev, base),
                Kind::Scatter => {
                    if let Some(x) = &xv {
                        self.scatter(g, &cart, &x.scale, &sc, rev)
                    }
                }
                _ => {}
            }
        }

        // ── axes ──
        let axis_stroke = |a: Option<&Axis>, l: &L| -> Option<Stroke> {
            let def = Stroke {
                color: Rgba::rgb(0x40, 0x40, 0x40),
                width: 1.0,
                dash: vec![],
                round: false,
            };
            match a {
                Some(a) if !a.delete => l.env.stroke_of(&a.sp, Some(def)),
                _ => None,
            }
        };
        let tick_out =
            |a: Option<&'a Axis>| -> &'a str { a.map(|a| a.major_tick.as_str()).unwrap_or("none") };
        let mut front: Vec<Item> = vec![];
        let ts = |t: &str| -> (f64, f64) {
            // (outward, inward) tick length
            match t {
                "out" => (5.0, 0.0),
                "in" => (0.0, 5.0),
                "cross" => (5.0, 5.0),
                _ => (0.0, 0.0),
            }
        };
        if scatter {
            // X axis at the bottom (at y = crossing of the y axis), Y axis at the left.
            let x = xv.as_ref().unwrap();
            let y_at = cart.val(&pv.scale, v_rev, cross_val(cat_ax, &pv.scale));
            let x_at = inner.x
                + ((cross_val(val_ax, &x.scale) - x.scale.min) / (x.scale.max - x.scale.min))
                    * inner.w;
            if let Some(st) = axis_stroke(cat_ax, self) {
                let mut p = P::default();
                p.m(inner.x, y_at).l(inner.right(), y_at);
                front.push(Item::Path {
                    d: p.0,
                    fill: None,
                    stroke: Some(st),
                });
            }
            if let Some(st) = axis_stroke(val_ax, self) {
                let mut p = P::default();
                p.m(x_at, inner.y).l(x_at, inner.bottom());
                front.push(Item::Path {
                    d: p.0,
                    fill: None,
                    stroke: Some(st),
                });
            }
            let st_x = axis_stroke(cat_ax, self);
            let (o, i) = ts(tick_out(cat_ax));
            for (t, s) in &x_labels {
                let cx = inner.x + (t - x.scale.min) / (x.scale.max - x.scale.min) * inner.w;
                if let Some(st) = &st_x {
                    if o + i > 0.0 {
                        let mut p = P::default();
                        p.m(cx, y_at - i).l(cx, y_at + o);
                        front.push(Item::Path {
                            d: p.0,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
                if cat_shown {
                    front.push(self.text(
                        &cat_tx,
                        s,
                        cx,
                        inner.bottom() + lblgap + tick(cat_ax) + cat_lh / 2.0,
                        Align::Center,
                        0.0,
                    ));
                }
            }
            let st_y = axis_stroke(val_ax, self);
            let (o, i) = ts(tick_out(val_ax));
            for (t, s) in &pl {
                let cy = cart.val(&pv.scale, v_rev, *t);
                if let Some(st) = &st_y {
                    if o + i > 0.0 {
                        let mut p = P::default();
                        p.m(x_at - o, cy).l(x_at + i, cy);
                        front.push(Item::Path {
                            d: p.0,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
                if val_shown {
                    front.push(self.text(
                        &val_tx,
                        s,
                        inner.x - lblgap - tick(val_ax),
                        cy,
                        Align::Right,
                        0.0,
                    ));
                }
            }
        } else {
            // category axis line, ticks, labels
            let cross = cart.val(&pv.scale, v_rev, base_prim);
            if let Some(st) = axis_stroke(cat_ax, self) {
                let mut p = P::default();
                if hz {
                    p.m(cross, inner.y).l(cross, inner.bottom());
                } else {
                    p.m(inner.x, cross).l(inner.right(), cross);
                }
                front.push(Item::Path {
                    d: p.0,
                    fill: None,
                    stroke: Some(st.clone()),
                });
                let (o, i) = ts(tick_out(cat_ax));
                if o + i > 0.0 {
                    let mut p = P::default();
                    let cnt = if between { n + 1 } else { n };
                    for k in 0..cnt {
                        let c = if between {
                            cart.cat(k as f64 - 0.5)
                        } else {
                            cart.cat(k as f64)
                        };
                        if hz {
                            p.m(cross - o, c).l(cross + i, c);
                        } else {
                            p.m(c, cross - i).l(c, cross + o);
                        }
                    }
                    front.push(Item::Path {
                        d: p.0,
                        fill: None,
                        stroke: Some(st),
                    });
                }
            }
            if cat_shown {
                let skip = cat_ax
                    .and_then(|a| a.tick_lbl_skip)
                    .unwrap_or_else(|| {
                        let slot = cart.slot();
                        if hz {
                            ((cat_lh * 1.1) / slot).ceil().max(1.0) as usize
                        } else if cat_rot != 0.0 {
                            ((cat_lh * 1.2) / slot).ceil().max(1.0) as usize
                        } else {
                            ((max_cw * 1.05) / slot).ceil().max(1.0) as usize
                        }
                    })
                    .max(1);
                let lbl_pos = cat_ax.map(|a| a.tick_lbl_pos.as_str()).unwrap_or("nextTo");
                for (i, s) in cat_labels.iter().enumerate() {
                    if i % skip != 0 {
                        continue;
                    }
                    let c = cart.cat(i as f64);
                    if hz {
                        let right = lbl_pos == "high";
                        let x = if lbl_pos == "nextTo" && !cat_at_start {
                            cross - lblgap - tick(cat_ax)
                        } else if right {
                            inner.right() + lblgap + tick(cat_ax)
                        } else {
                            inner.x - lblgap - tick(cat_ax)
                        };
                        front.push(self.text(
                            &cat_tx,
                            s,
                            x,
                            c,
                            if right { Align::Left } else { Align::Right },
                            0.0,
                        ));
                    } else {
                        let top = lbl_pos == "high";
                        let y0 = if lbl_pos == "nextTo" && !cat_at_start {
                            cross + lblgap + tick(cat_ax)
                        } else if top {
                            inner.y - lblgap - tick(cat_ax)
                        } else {
                            inner.bottom() + lblgap + tick(cat_ax)
                        };
                        if cat_rot != 0.0 {
                            let r = cat_rot.to_radians().abs();
                            let w = cat_w.get(i).copied().unwrap_or(0.0);
                            // right end of the text sits under the tick
                            let cy = y0 + (w * r.sin() + cat_lh * r.cos()) * 0.0 + cat_lh / 2.0;
                            front.push(self.text(
                                &cat_tx,
                                s,
                                c,
                                cy + w * r.sin() / 2.0,
                                Align::Right,
                                cat_rot,
                            ));
                        } else if top {
                            front.push(self.text(
                                &cat_tx,
                                s,
                                c,
                                y0 - cat_lh / 2.0,
                                Align::Center,
                                0.0,
                            ));
                        } else {
                            front.push(self.text(
                                &cat_tx,
                                s,
                                c,
                                y0 + cat_lh / 2.0,
                                Align::Center,
                                0.0,
                            ));
                        }
                    }
                }
            }
            // value axis line, ticks, labels
            let axis_cat = if val_at_start {
                cart.cat(if between { -0.5 } else { 0.0 })
            } else {
                cart.cat(if between {
                    n as f64 - 0.5
                } else {
                    (n - 1) as f64
                })
            };
            if let Some(st) = axis_stroke(val_ax, self) {
                let mut p = P::default();
                if hz {
                    p.m(inner.x, axis_cat).l(inner.right(), axis_cat);
                } else {
                    p.m(axis_cat, inner.y).l(axis_cat, inner.bottom());
                }
                front.push(Item::Path {
                    d: p.0,
                    fill: None,
                    stroke: Some(st),
                });
            }
            let st_v = axis_stroke(val_ax, self);
            let (o, i) = ts(tick_out(val_ax));
            for (t, s) in &pl {
                let c = cart.val(&pv.scale, v_rev, *t);
                if let Some(st) = &st_v {
                    if o + i > 0.0 {
                        let mut p = P::default();
                        if hz {
                            p.m(c, axis_cat - i).l(c, axis_cat + o);
                        } else {
                            p.m(axis_cat - o, c).l(axis_cat + i, c);
                        }
                        front.push(Item::Path {
                            d: p.0,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
                if val_shown {
                    if hz {
                        let y = if val_lbl_high {
                            inner.y - 3.0 - val_lh / 2.0
                        } else {
                            inner.bottom() + 3.0 + val_lh / 2.0
                        };
                        front.push(self.text(&val_tx, s, c, y, Align::Center, 0.0));
                    } else if val_lbl_high {
                        front.push(self.text(
                            &val_tx,
                            s,
                            inner.right() + lblgap + tick(val_ax),
                            c,
                            Align::Left,
                            0.0,
                        ));
                    } else {
                        front.push(self.text(
                            &val_tx,
                            s,
                            inner.x - lblgap - tick(val_ax),
                            c,
                            Align::Right,
                            0.0,
                        ));
                    }
                }
            }
            // secondary value axis on the far side
            if let (Some(s), Some(sax)) = (&sv, sec_ax) {
                if !sax.delete {
                    let st = axis_stroke(sec_ax, self);
                    if let Some(st) = st {
                        let mut p = P::default();
                        if hz {
                            p.m(inner.x, inner.y).l(inner.right(), inner.y);
                        } else {
                            p.m(inner.right(), inner.y).l(inner.right(), inner.bottom());
                        }
                        front.push(Item::Path {
                            d: p.0,
                            fill: None,
                            stroke: Some(st),
                        });
                    }
                    if sax.tick_lbl_pos != "none" {
                        let rev = sax.reversed;
                        for (t, lab) in self.val_labels(s) {
                            let c = cart.val(&s.scale, rev, t);
                            if hz {
                                front.push(self.text(
                                    &sec_tx,
                                    &lab,
                                    c,
                                    inner.y - lblgap - self.env.lh(&sec_tx) / 2.0,
                                    Align::Center,
                                    0.0,
                                ));
                            } else {
                                front.push(self.text(
                                    &sec_tx,
                                    &lab,
                                    inner.right() + lblgap + tick(sec_ax),
                                    c,
                                    Align::Left,
                                    0.0,
                                ));
                            }
                        }
                    }
                }
            }
        }
        // axis titles
        if vt_h > 0.0 {
            for (k, line) in vt_lines.iter().enumerate() {
                let off = self.env.lh(&vt_tx) * (k as f64 + 0.5);
                if hz {
                    front.push(self.text(
                        &vt_tx,
                        line,
                        inner.x + inner.w / 2.0,
                        avail.bottom() - vt_h + off,
                        Align::Center,
                        0.0,
                    ));
                } else {
                    front.push(self.text(
                        &vt_tx,
                        line,
                        avail.x + off,
                        inner.y + inner.h / 2.0,
                        Align::Center,
                        -90.0,
                    ));
                }
            }
        }
        if ct_h > 0.0 {
            for (k, line) in ct_lines.iter().enumerate() {
                let off = self.env.lh(&ct_tx) * (k as f64 + 0.5);
                if hz {
                    front.push(self.text(
                        &ct_tx,
                        line,
                        avail.x + off,
                        inner.y + inner.h / 2.0,
                        Align::Center,
                        -90.0,
                    ));
                } else {
                    front.push(self.text(
                        &ct_tx,
                        line,
                        inner.x + inner.w / 2.0,
                        avail.bottom() - ct_h + off,
                        Align::Center,
                        0.0,
                    ));
                }
            }
        }
        if st_h > 0.0 {
            for (k, line) in st_lines.iter().enumerate() {
                let off = self.env.lh(&st_tx) * (k as f64 + 0.5);
                front.push(self.text(
                    &st_tx,
                    line,
                    avail.right() - st_h + off,
                    inner.y + inner.h / 2.0,
                    Align::Center,
                    90.0,
                ));
            }
        }
        // data labels were pushed to `front` by the series; axes go first so labels stay on top
        let mut labels = std::mem::take(&mut self.front);
        let mut out = std::mem::take(&mut self.body);
        out.append(&mut front);
        self.body = out;
        // keep title/legend (pushed before) ahead of data labels
        let mut early: Vec<Item> = vec![];
        let mut late: Vec<Item> = vec![];
        for it in labels.drain(..) {
            match &it {
                Item::Text(_) | Item::Rect { .. } | Item::Path { .. } => early.push(it),
                _ => late.push(it),
            }
        }
        self.front = early;
        self.front.extend(late);
    }

    // ── bars ─────────────────────────────────────────────────────────────

    fn bars(&mut self, g: &Group, c: &Cart, sc: &Scale, rev: bool, base: f64) {
        let nser = g.series.len();
        if nser == 0 {
            return;
        }
        let stacked = matches!(g.grouping, Grouping::Stacked | Grouping::PercentStacked);
        let pct = g.grouping == Grouping::PercentStacked;
        let ov = g.overlap.unwrap_or(if stacked { 100.0 } else { 0.0 }) / 100.0;
        let gap = g.gap_width / 100.0;
        let per = if stacked { 1.0 } else { nser as f64 };
        let slot = c.slot();
        let bw = slot / (per - (per - 1.0) * ov + gap);
        let total = bw * (per - (per - 1.0) * ov);
        let vary = g.vary_colors && nser == 1;
        let mut pos_sum = vec![0.0f64; c.n];
        let mut neg_sum = vec![0.0f64; c.n];
        let totals: Vec<f64> = (0..c.n)
            .map(|i| {
                g.series
                    .iter()
                    .map(|s| s.vals.get(i).copied().flatten().unwrap_or(0.0).abs())
                    .sum::<f64>()
            })
            .collect();
        let mut labels: Vec<Item> = vec![];
        for (j, s) in g.series.iter().enumerate() {
            let d = self.dlbls_for(g, s).cloned();
            let sname = series_name(s, j);
            let ltx = d.as_ref().map(|d| self.label_tx(d));
            for i in 0..c.n {
                let Some(Some(v)) = s.vals.get(i).copied() else {
                    continue;
                };
                let k = if stacked {
                    0.0
                } else if (!c.hz && !c.cat_rev) || (c.hz && c.cat_rev) {
                    j as f64
                } else {
                    per - 1.0 - j as f64
                };
                let cc = c.cat(i as f64);
                // category direction: horizontal charts grow downward in y, vertical rightward in x
                let start = cc - total / 2.0 + k * bw * (1.0 - ov);
                let (v0, v1) = if stacked {
                    let vv = if pct && totals[i] > 0.0 {
                        v / totals[i]
                    } else {
                        v
                    };
                    if vv >= 0.0 {
                        let a = pos_sum[i];
                        pos_sum[i] += vv;
                        (a, a + vv)
                    } else {
                        let a = neg_sum[i];
                        neg_sum[i] += vv;
                        (a, a + vv)
                    }
                } else {
                    (base, v)
                };
                let a = c.val(sc, rev, v0);
                let b = c.val(sc, rev, v1);
                let (lo, hi) = (a.min(b), a.max(b));
                let (x, y, w, h) = if c.hz {
                    (lo, start, hi - lo, bw)
                } else {
                    (start, lo, bw, hi - lo)
                };
                let fill_default = if vary {
                    self.point_color(g, s, i)
                } else {
                    self.env.auto_color(s.idx)
                };
                let dpt = s.dpts.iter().find(|p| p.idx == i);
                let fill = match dpt {
                    Some(p) if p.sp.fill.is_some() => self.env.fill_of(&p.sp, Some(fill_default)),
                    _ => self.env.fill_of(&s.sp, Some(fill_default)),
                };
                let stroke = match dpt {
                    Some(p) if p.sp.line.is_some() => self.env.stroke_of(&p.sp, None),
                    _ => self.env.stroke_of(&s.sp, None),
                };
                self.body.push(Item::Rect {
                    x,
                    y,
                    w,
                    h,
                    fill,
                    stroke,
                });
                if let (Some(d), Some(tx)) = (&d, &ltx) {
                    let shown = if pct { Some(v1 - v0) } else { None };
                    let text = self.label_text(d, s, &sname, i, v, shown);
                    if let Some(text) = text {
                        let tw = self.env.width(tx, &text);
                        let lh = self.env.lh(tx);
                        let pos = d.pos.clone().unwrap_or_else(|| {
                            if stacked {
                                "ctr".into()
                            } else {
                                "outEnd".into()
                            }
                        });
                        let positive = v >= 0.0;
                        let (cx, cy, al) =
                            label_pos_bar(&pos, c.hz, x, y, w, h, tw, lh, positive, rev);
                        labels.push(self.text(tx, &text, cx, cy, al, 0.0));
                    }
                }
            }
        }
        self.front.extend(labels);
    }

    // ── lines and areas ──────────────────────────────────────────────────

    fn lines(&mut self, g: &Group, c: &Cart, sc: &Scale, rev: bool, base: f64) {
        let stacked = matches!(g.grouping, Grouping::Stacked | Grouping::PercentStacked);
        let pct = g.grouping == Grouping::PercentStacked;
        let area = g.kind == Kind::Area;
        let mut cum = vec![0.0f64; c.n];
        let totals: Vec<f64> = (0..c.n)
            .map(|i| {
                g.series
                    .iter()
                    .map(|s| s.vals.get(i).copied().flatten().unwrap_or(0.0).abs())
                    .sum::<f64>()
            })
            .collect();
        let mut labels: Vec<Item> = vec![];
        let mut ser_items: Vec<Item> = vec![];
        for (j, s) in g.series.iter().enumerate() {
            // value positions (None = gap)
            let mut pts: Vec<Option<(f64, f64, f64)>> = vec![]; // (x, y, lower y)
            for i in 0..c.n {
                let v = s.vals.get(i).copied().flatten();
                let v = match (v, self.cs.disp_blanks_as.as_str()) {
                    (None, "zero") => Some(0.0),
                    (v, _) => v,
                };
                match v {
                    None => pts.push(None),
                    Some(v) => {
                        let vv = if pct && totals[i] > 0.0 {
                            v / totals[i]
                        } else {
                            v
                        };
                        let (lo, hi) = if stacked {
                            let a = cum[i];
                            cum[i] += vv;
                            (a, a + vv)
                        } else {
                            (base, vv)
                        };
                        let (px, py) = c.pt(c.cat(i as f64), c.val(sc, rev, hi));
                        let (_, ly) = c.pt(c.cat(i as f64), c.val(sc, rev, lo));
                        pts.push(Some((px, py, ly)));
                    }
                }
            }
            let span = self.cs.disp_blanks_as == "span";
            let segs = segments(&pts, span);
            if area {
                let fill = self.series_fill(g, s);
                let stroke = self.env.stroke_of(&s.sp, None);
                for seg in &segs {
                    let mut p = P::default();
                    p.m(seg[0].0, seg[0].1);
                    for q in &seg[1..] {
                        p.l(q.0, q.1);
                    }
                    for q in seg.iter().rev() {
                        p.l(q.0, q.2);
                    }
                    p.z();
                    ser_items.push(Item::Path {
                        d: p.0,
                        fill,
                        stroke: stroke.clone(),
                    });
                }
            } else if self.has_line(g, s) {
                if let Some(st) = self.series_stroke(g, s) {
                    let smooth = s.smooth;
                    for seg in &segs {
                        let line: Vec<(f64, f64)> = seg.iter().map(|q| (q.0, q.1)).collect();
                        let d = if smooth && line.len() > 2 {
                            smooth_path(&line)
                        } else {
                            let mut p = P::default();
                            p.m(line[0].0, line[0].1);
                            for q in &line[1..] {
                                p.l(q.0, q.1);
                            }
                            p.0
                        };
                        ser_items.push(Item::Path {
                            d,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
            }
            if let Some(sym) = self.marker_symbol(g, s) {
                let size = s.marker.as_ref().and_then(|m| m.size).unwrap_or(5.0) * 96.0 / 72.0;
                for (i, q) in pts.iter().enumerate() {
                    let Some(q) = q else { continue };
                    let mk = s.marker.as_ref();
                    let color = self.env.auto_color(s.idx);
                    let fill = mk
                        .and_then(|m| self.env.fill_of(&m.sp, None))
                        .or(Some(color));
                    let stroke =
                        mk.and_then(|m| self.env.stroke_of(&m.sp, None))
                            .or(Some(Stroke {
                                color: fill.unwrap_or(color),
                                width: 1.0,
                                dash: vec![],
                                round: false,
                            }));
                    let _ = i;
                    let before = self.body.len();
                    self.marker_item(&sym, q.0, q.1, size, fill, stroke, false);
                    // markers draw above their series lines
                    if let Some(it) = self.body.pop() {
                        let _ = before;
                        ser_items.push(it);
                    }
                }
            }
            if let Some(d) = self.dlbls_for(g, s).cloned() {
                let tx = self.label_tx(&d);
                let sname = series_name(s, j);
                for (i, q) in pts.iter().enumerate() {
                    let (Some(q), Some(Some(v))) = (q, s.vals.get(i).copied()) else {
                        continue;
                    };
                    if let Some(text) = self.label_text(&d, s, &sname, i, v, None) {
                        let tw = self.env.width(&tx, &text);
                        let lh = self.env.lh(&tx);
                        let (cx, cy, al) = label_pos_point(
                            d.pos.as_deref().unwrap_or(if area { "ctr" } else { "r" }),
                            q.0,
                            q.1,
                            tw,
                            lh,
                        );
                        labels.push(self.text(&tx, &text, cx, cy, al, 0.0));
                    }
                }
            }
        }
        self.body.extend(ser_items);
        self.front.extend(labels);
    }

    // ── scatter ──────────────────────────────────────────────────────────

    fn scatter(&mut self, g: &Group, c: &Cart, xs: &Scale, ys: &Scale, rev: bool) {
        let inner = c.inner;
        let mut labels: Vec<Item> = vec![];
        for (j, s) in g.series.iter().enumerate() {
            let n = s.vals.len();
            let mut pts: Vec<Option<(f64, f64, f64)>> = vec![];
            for i in 0..n {
                let x = s.xs.get(i).copied().flatten().unwrap_or(i as f64 + 1.0);
                match s.vals.get(i).copied().flatten() {
                    Some(y) => {
                        let px = inner.x + (x - xs.min) / (xs.max - xs.min) * inner.w;
                        let py = c.val(ys, rev, y);
                        pts.push(Some((px, py, py)));
                    }
                    None => pts.push(None),
                }
            }
            let segs = segments(&pts, self.cs.disp_blanks_as == "span");
            if self.has_line(g, s) {
                if let Some(st) = self.series_stroke(g, s) {
                    let smooth = s.smooth || g.style_smooth;
                    for seg in &segs {
                        let line: Vec<(f64, f64)> = seg.iter().map(|q| (q.0, q.1)).collect();
                        let d = if smooth && line.len() > 2 {
                            smooth_path(&line)
                        } else {
                            let mut p = P::default();
                            p.m(line[0].0, line[0].1);
                            for q in &line[1..] {
                                p.l(q.0, q.1);
                            }
                            p.0
                        };
                        self.body.push(Item::Path {
                            d,
                            fill: None,
                            stroke: Some(st.clone()),
                        });
                    }
                }
            }
            if let Some(sym) = self.marker_symbol(g, s) {
                let size = s.marker.as_ref().and_then(|m| m.size).unwrap_or(5.0) * 96.0 / 72.0;
                let color = self.env.auto_color(s.idx);
                let mk = s.marker.as_ref();
                let fill = mk
                    .and_then(|m| self.env.fill_of(&m.sp, None))
                    .or(Some(color));
                let stroke = mk
                    .and_then(|m| self.env.stroke_of(&m.sp, None))
                    .or_else(|| {
                        fill.map(|c| Stroke {
                            color: c,
                            width: 1.0,
                            dash: vec![],
                            round: false,
                        })
                    });
                for q in pts.iter().flatten() {
                    self.marker_item(&sym, q.0, q.1, size, fill, stroke.clone(), false);
                }
            }
            if let Some(d) = self.dlbls_for(g, s).cloned() {
                let tx = self.label_tx(&d);
                let sname = series_name(s, j);
                for (i, q) in pts.iter().enumerate() {
                    let (Some(q), Some(Some(v))) = (q, s.vals.get(i).copied()) else {
                        continue;
                    };
                    if let Some(text) = self.label_text(&d, s, &sname, i, v, None) {
                        let tw = self.env.width(&tx, &text);
                        let lh = self.env.lh(&tx);
                        let (cx, cy, al) =
                            label_pos_point(d.pos.as_deref().unwrap_or("r"), q.0, q.1, tw, lh);
                        labels.push(self.text(&tx, &text, cx, cy, al, 0.0));
                    }
                }
            }
        }
        self.front.extend(labels);
    }
}

/// Runs of consecutive present points (a gap splits a run unless `span`).
fn segments(pts: &[Option<(f64, f64, f64)>], span: bool) -> Vec<Vec<(f64, f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64, f64)>> = vec![];
    let mut cur: Vec<(f64, f64, f64)> = vec![];
    for p in pts {
        match p {
            Some(q) => cur.push(*q),
            None => {
                if !span && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Catmull-Rom spline through the points as cubic Béziers.
fn smooth_path(p: &[(f64, f64)]) -> String {
    let mut path = P::default();
    path.m(p[0].0, p[0].1);
    for i in 0..p.len() - 1 {
        let p0 = if i == 0 { p[0] } else { p[i - 1] };
        let p1 = p[i];
        let p2 = p[i + 1];
        let p3 = if i + 2 < p.len() { p[i + 2] } else { p[i + 1] };
        let t = 1.0 / 6.0;
        path.c(
            p1.0 + (p2.0 - p0.0) * t,
            p1.1 + (p2.1 - p0.1) * t,
            p2.0 - (p3.0 - p1.0) * t,
            p2.1 - (p3.1 - p1.1) * t,
            p2.0,
            p2.1,
        );
    }
    path.0
}

#[allow(clippy::too_many_arguments)]
fn label_pos_bar(
    pos: &str,
    hz: bool,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    tw: f64,
    lh: f64,
    positive: bool,
    rev: bool,
) -> (f64, f64, Align) {
    let pos_end_is_high = positive != rev;
    if hz {
        let cy = y + h / 2.0;
        // end of the bar: right for positive (unless reversed)
        let end_right = pos_end_is_high;
        match pos {
            "ctr" => (x + w / 2.0, cy, Align::Center),
            "inBase" => {
                if end_right {
                    (x + 4.0, cy, Align::Left)
                } else {
                    (x + w - 4.0, cy, Align::Right)
                }
            }
            "inEnd" => {
                if end_right {
                    (x + w - 4.0, cy, Align::Right)
                } else {
                    (x + 4.0, cy, Align::Left)
                }
            }
            _ => {
                if end_right {
                    (x + w + 4.0, cy, Align::Left)
                } else {
                    (x - 4.0, cy, Align::Right)
                }
            }
        }
    } else {
        let cx = x + w / 2.0;
        let _ = tw;
        let up = pos_end_is_high;
        match pos {
            "ctr" => (cx, y + h / 2.0, Align::Center),
            "inBase" => {
                if up {
                    (cx, y + h - lh / 2.0 - 2.0, Align::Center)
                } else {
                    (cx, y + lh / 2.0 + 2.0, Align::Center)
                }
            }
            "inEnd" => {
                if up {
                    (cx, y + lh / 2.0 + 2.0, Align::Center)
                } else {
                    (cx, y + h - lh / 2.0 - 2.0, Align::Center)
                }
            }
            _ => {
                if up {
                    (cx, y - lh / 2.0 - 2.0, Align::Center)
                } else {
                    (cx, y + h + lh / 2.0 + 2.0, Align::Center)
                }
            }
        }
    }
}

fn label_pos_point(pos: &str, x: f64, y: f64, tw: f64, lh: f64) -> (f64, f64, Align) {
    let _ = tw;
    match pos {
        "t" => (x, y - lh / 2.0 - 4.0, Align::Center),
        "b" => (x, y + lh / 2.0 + 4.0, Align::Center),
        "l" => (x - 6.0, y, Align::Right),
        "ctr" => (x, y, Align::Center),
        _ => (x + 6.0, y, Align::Left),
    }
}
