//! Chart model (`c:chartSpace`): what the layout needs and nothing else. Values come from the
//! caches inside the chart part (`c:numCache`, `c:strCache`); the embedded workbook is never read.
use crate::model::fill::{Fill, Line};
use crate::model::parse::{self, Ctx, NS_A, NS_C};
use crate::opc::Rels;
use crate::xml::{Elem, Node};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Radar,
    /// Bubble, stock, surface, pie-of-pie: not drawn; frame and title only.
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    Clustered,
    Standard,
    Stacked,
    PercentStacked,
}

/// A fill and line pair (`c:spPr`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fmt {
    pub fill: Option<Fill>,
    pub line: Option<Line>,
    pub present: bool,
}

/// Text properties from `c:txPr` or the first run of rich text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextFmt {
    /// 1/100 pt
    pub sz: Option<i64>,
    pub b: Option<bool>,
    pub i: Option<bool>,
    pub fill: Option<Fill>,
    pub latin: Option<String>,
    pub ea: Option<String>,
    /// `a:bodyPr rot` (60000ths of a degree)
    pub rot: Option<i64>,
    pub vert: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManualLayout {
    pub inner: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    /// `xMode`/`yMode` = `edge` (absolute fraction) rather than `factor` (offset from default).
    pub x_edge: bool,
    pub y_edge: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Title {
    /// One entry per paragraph.
    pub lines: Vec<String>,
    pub fmt: TextFmt,
    pub layout: Option<ManualLayout>,
    pub overlay: bool,
    pub sp: Fmt,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DLbls {
    pub delete: bool,
    pub show_val: bool,
    pub show_cat: bool,
    pub show_ser: bool,
    pub show_pct: bool,
    pub show_legend_key: bool,
    pub num_fmt: Option<String>,
    pub source_linked: bool,
    pub pos: Option<String>,
    pub fmt: TextFmt,
    pub sp: Fmt,
    pub separator: Option<String>,
    /// Point indices whose label is deleted (`c:dLbl/c:delete`).
    pub deleted_pts: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marker {
    pub symbol: Option<String>,
    /// points (2..72)
    pub size: Option<f64>,
    pub sp: Fmt,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DPt {
    pub idx: usize,
    pub sp: Fmt,
    pub explosion: Option<f64>,
    pub marker: Option<Marker>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    pub idx: usize,
    pub order: usize,
    pub name: String,
    pub cats: Vec<String>,
    pub vals: Vec<Option<f64>>,
    pub xs: Vec<Option<f64>>,
    /// `c:formatCode` of the value cache.
    pub fmt_code: String,
    pub sp: Fmt,
    pub marker: Option<Marker>,
    pub dpts: Vec<DPt>,
    pub dlbls: Option<DLbls>,
    pub smooth: bool,
    pub explosion: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub kind: Kind,
    /// Source element name (`bar3DChart`, ...), for the skip note.
    pub elem: String,
    pub grouping: Grouping,
    /// `c:barDir val="bar"`
    pub horizontal: bool,
    pub vary_colors: bool,
    pub series: Vec<Series>,
    pub gap_width: f64,
    pub overlap: Option<f64>,
    pub ax_ids: Vec<i64>,
    pub hole_size: f64,
    pub first_slice_ang: f64,
    /// `radarStyle` = filled
    pub filled: bool,
    /// Scatter/line: lines drawn by default.
    pub style_lines: bool,
    pub style_smooth: bool,
    /// `lineChart/c:marker val`
    pub markers: bool,
    pub dlbls: Option<DLbls>,
    pub three_d: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    Cat,
    Val,
    Date,
    Ser,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub id: i64,
    pub kind: AxisKind,
    pub delete: bool,
    /// `l|r|t|b`
    pub pos: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub log_base: Option<f64>,
    pub reversed: bool,
    pub major_grid: Option<Fmt>,
    pub minor_grid: Option<Fmt>,
    pub title: Option<Title>,
    pub num_fmt: Option<String>,
    pub source_linked: bool,
    pub major_tick: String,
    pub minor_tick: String,
    pub tick_lbl_pos: String,
    pub sp: Fmt,
    pub fmt: TextFmt,
    pub cross_ax: i64,
    /// `autoZero|min|max`
    pub crosses: String,
    pub crosses_at: Option<f64>,
    /// `between|midCat`
    pub cross_between: String,
    pub major_unit: Option<f64>,
    pub tick_lbl_skip: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Legend {
    /// `r|l|t|b|tr`
    pub pos: String,
    pub layout: Option<ManualLayout>,
    pub overlay: bool,
    pub sp: Fmt,
    pub fmt: TextFmt,
    pub deleted_entries: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartSpace {
    pub title: Option<Title>,
    pub auto_title_deleted: bool,
    pub plot_layout: Option<ManualLayout>,
    pub groups: Vec<Group>,
    pub axes: Vec<Axis>,
    pub legend: Option<Legend>,
    pub disp_blanks_as: String,
    pub space_sp: Fmt,
    pub plot_sp: Fmt,
    pub fmt: TextFmt,
    pub rounded: bool,
    /// Parts of the chart the engine does not draw (3D view, data table, trendlines, ...).
    pub skipped: Vec<String>,
}

// ── parsing ──────────────────────────────────────────────────────────────

fn val<'a>(e: &'a Elem, child: &str) -> Option<&'a str> {
    e.child(NS_C, child).and_then(|c| c.attr("val"))
}

fn val_f(e: &Elem, child: &str) -> Option<f64> {
    val(e, child).and_then(|v| v.trim().parse::<f64>().ok())
}

fn val_b(e: &Elem, child: &str) -> Option<bool> {
    // CT_Boolean: `val` defaults to true when the element is present without it.
    e.child(NS_C, child)
        .map(|c| !matches!(c.attr("val"), Some("0") | Some("false")))
}

fn pct(s: Option<f64>) -> Option<f64> {
    s
}

fn empty_cx(rels: &Rels) -> Ctx<'_> {
    Ctx { part: "", rels }
}

fn sp_pr(e: &Elem, cx: &Ctx) -> Fmt {
    let Some(p) = e.child(NS_C, "spPr") else {
        return Fmt::default();
    };
    Fmt {
        fill: parse::fill_child(p, cx),
        line: p.child(NS_A, "ln").map(|l| parse::line(l, cx)),
        present: true,
    }
}

fn text_fmt(tx: &Elem, cx: &Ctx) -> TextFmt {
    let mut f = TextFmt::default();
    if let Some(b) = tx.child(NS_A, "bodyPr") {
        f.rot = b.attr("rot").and_then(|v| v.parse().ok());
        f.vert = b.attr("vert").map(str::to_string);
    }
    let mut rp = None;
    if let Some(p) = tx.child(NS_A, "p") {
        rp = p.child(NS_A, "pPr").and_then(|pp| pp.child(NS_A, "defRPr"));
        if rp.is_none() {
            rp = p.child(NS_A, "r").and_then(|r| r.child(NS_A, "rPr"));
        }
    }
    if let Some(r) = rp {
        let r = parse::run_props(r, cx);
        f.sz = r.sz;
        f.b = r.b;
        f.i = r.i;
        f.fill = r.fill;
        f.latin = r.latin;
        f.ea = r.ea;
    }
    f
}

/// Merge the first run's properties over the paragraph default (rich text keeps size on the run).
fn rich_fmt(rich: &Elem, cx: &Ctx) -> TextFmt {
    let mut f = text_fmt(rich, cx);
    if let Some(r) = rich
        .child(NS_A, "p")
        .and_then(|p| p.child(NS_A, "r"))
        .and_then(|r| r.child(NS_A, "rPr"))
    {
        let r = parse::run_props(r, cx);
        f.sz = r.sz.or(f.sz);
        f.b = r.b.or(f.b);
        f.i = r.i.or(f.i);
        f.fill = r.fill.or(f.fill);
        f.latin = r.latin.or(f.latin);
        f.ea = r.ea.or(f.ea);
    }
    f
}

fn manual_layout(e: &Elem) -> Option<ManualLayout> {
    let m = e.child(NS_C, "layout")?.child(NS_C, "manualLayout")?;
    Some(ManualLayout {
        inner: val(m, "layoutTarget") == Some("inner"),
        x: val_f(m, "x"),
        y: val_f(m, "y"),
        w: val_f(m, "w"),
        h: val_f(m, "h"),
        x_edge: val(m, "xMode") == Some("edge"),
        y_edge: val(m, "yMode") == Some("edge"),
    })
}

fn rich_lines(rich: &Elem) -> Vec<String> {
    let mut out = Vec::new();
    for p in rich.elems().filter(|e| e.is(NS_A, "p")) {
        let mut s = String::new();
        for r in p.elems() {
            if r.is(NS_A, "r") || r.is(NS_A, "fld") {
                if let Some(t) = r.child(NS_A, "t") {
                    s.push_str(&t.text());
                }
            } else if r.is(NS_A, "br") {
                out.push(std::mem::take(&mut s));
            }
        }
        out.push(s);
    }
    out
}

fn title(e: &Elem, cx: &Ctx) -> Title {
    let mut t = Title {
        overlay: val_b(e, "overlay").unwrap_or(false),
        layout: manual_layout(e),
        sp: sp_pr(e, cx),
        ..Default::default()
    };
    if let Some(tx) = e.child(NS_C, "tx") {
        if let Some(rich) = tx.child(NS_C, "rich") {
            t.lines = rich_lines(rich);
            t.fmt = rich_fmt(rich, cx);
        } else if let Some(sr) = tx.child(NS_C, "strRef") {
            t.lines = str_points(sr).into_iter().take(1).collect();
        }
    }
    if let Some(tp) = e.child(NS_C, "txPr") {
        let d = text_fmt(tp, cx);
        t.fmt.sz = t.fmt.sz.or(d.sz);
        t.fmt.b = t.fmt.b.or(d.b);
        t.fmt.i = t.fmt.i.or(d.i);
        t.fmt.fill = t.fmt.fill.take().or(d.fill);
        t.fmt.latin = t.fmt.latin.take().or(d.latin);
        t.fmt.rot = t.fmt.rot.or(d.rot);
    }
    t
}

/// Points of a `c:strRef`/`c:strLit`/`c:multiLvlStrRef` in index order (missing ones empty).
fn str_points(e: &Elem) -> Vec<String> {
    let cache = e
        .child(NS_C, "strCache")
        .or_else(|| e.child(NS_C, "numCache"))
        .or_else(|| {
            // multi-level: innermost level is the first `c:lvl`
            e.child(NS_C, "multiLvlStrCache")
                .and_then(|m| m.child(NS_C, "lvl"))
        })
        .unwrap_or(e);
    points(cache, |v| v.to_string())
}

fn points<T: Default + Clone>(cache: &Elem, f: impl Fn(&str) -> T) -> Vec<T> {
    let count = val(cache, "ptCount")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut out: Vec<T> = vec![T::default(); count.min(100_000)];
    for p in cache.elems().filter(|p| p.is(NS_C, "pt")) {
        let Some(i) = p.attr("idx").and_then(|v| v.parse::<usize>().ok()) else {
            continue;
        };
        if i >= 100_000 {
            continue;
        }
        if i >= out.len() {
            out.resize(i + 1, T::default());
        }
        if let Some(v) = p.child(NS_C, "v") {
            out[i] = f(&v.text());
        }
    }
    out
}

fn num_data(e: &Elem) -> (Vec<Option<f64>>, String) {
    let cache = e
        .child(NS_C, "numRef")
        .and_then(|r| r.child(NS_C, "numCache"))
        .or_else(|| e.child(NS_C, "numLit"));
    let Some(c) = cache else {
        // a category/x axis written as text is still a list of labels, not numbers
        return (vec![], String::new());
    };
    let code = c
        .child(NS_C, "formatCode")
        .map(|f| f.text())
        .unwrap_or_default();
    (
        points(c, |v| {
            v.trim().parse::<f64>().ok().filter(|x| x.is_finite())
        }),
        code,
    )
}

fn cat_data(e: &Elem) -> Vec<String> {
    for n in ["strRef", "strLit", "multiLvlStrRef"] {
        if let Some(r) = e.child(NS_C, n) {
            return str_points(r);
        }
    }
    if let Some(r) = e.child(NS_C, "numRef") {
        let code = r
            .child(NS_C, "numCache")
            .and_then(|c| c.child(NS_C, "formatCode"))
            .map(|f| f.text())
            .unwrap_or_default();
        return str_points(r)
            .into_iter()
            .map(|s| match s.trim().parse::<f64>() {
                Ok(v) if !s.is_empty() => super::fmt::format_number(v, &code),
                _ => s,
            })
            .collect();
    }
    if let Some(r) = e.child(NS_C, "numLit") {
        return str_points(r);
    }
    vec![]
}

fn marker(e: &Elem, cx: &Ctx) -> Marker {
    Marker {
        symbol: val(e, "symbol").map(str::to_string),
        size: val_f(e, "size"),
        sp: sp_pr(e, cx),
    }
}

fn dlbls(e: &Elem, cx: &Ctx) -> DLbls {
    let mut d = DLbls {
        delete: val_b(e, "delete").unwrap_or(false),
        show_val: val_b(e, "showVal").unwrap_or(false),
        show_cat: val_b(e, "showCatName").unwrap_or(false),
        show_ser: val_b(e, "showSerName").unwrap_or(false),
        show_pct: val_b(e, "showPercent").unwrap_or(false),
        show_legend_key: val_b(e, "showLegendKey").unwrap_or(false),
        pos: val(e, "dLblPos").map(str::to_string),
        sp: sp_pr(e, cx),
        separator: e.child(NS_C, "separator").map(|s| s.text()),
        ..Default::default()
    };
    if let Some(nf) = e.child(NS_C, "numFmt") {
        d.num_fmt = nf.attr("formatCode").map(str::to_string);
        d.source_linked = matches!(nf.attr("sourceLinked"), Some("1") | Some("true"));
    }
    if let Some(t) = e.child(NS_C, "txPr") {
        d.fmt = text_fmt(t, cx);
    }
    for l in e.elems().filter(|l| l.is(NS_C, "dLbl")) {
        if val_b(l, "delete") == Some(true) {
            if let Some(i) = val(l, "idx").and_then(|v| v.parse().ok()) {
                d.deleted_pts.push(i);
            }
        }
    }
    d
}

fn series(e: &Elem, cx: &Ctx, kind: Kind) -> Series {
    let mut s = Series {
        idx: val(e, "idx").and_then(|v| v.parse().ok()).unwrap_or(0),
        order: val(e, "order").and_then(|v| v.parse().ok()).unwrap_or(0),
        sp: sp_pr(e, cx),
        smooth: val_b(e, "smooth").unwrap_or(false),
        explosion: val_f(e, "explosion"),
        ..Default::default()
    };
    if let Some(tx) = e.child(NS_C, "tx") {
        s.name = if let Some(r) = tx.child(NS_C, "strRef") {
            str_points(r).into_iter().next().unwrap_or_default()
        } else {
            tx.child(NS_C, "v").map(|v| v.text()).unwrap_or_default()
        };
    }
    if let Some(m) = e.child(NS_C, "marker") {
        s.marker = Some(marker(m, cx));
    }
    for d in e.elems().filter(|d| d.is(NS_C, "dPt")) {
        s.dpts.push(DPt {
            idx: val(d, "idx").and_then(|v| v.parse().ok()).unwrap_or(0),
            sp: sp_pr(d, cx),
            explosion: val_f(d, "explosion"),
            marker: d.child(NS_C, "marker").map(|m| marker(m, cx)),
        });
    }
    if let Some(d) = e.child(NS_C, "dLbls") {
        s.dlbls = Some(dlbls(d, cx));
    }
    match kind {
        Kind::Scatter => {
            if let Some(x) = e.child(NS_C, "xVal") {
                let (nums, _) = num_data(x);
                if nums.is_empty() {
                    // text x values: plotted as 1, 2, 3 ...
                    s.xs = cat_data(x)
                        .iter()
                        .enumerate()
                        .map(|(i, _)| Some(i as f64 + 1.0))
                        .collect();
                    s.cats = cat_data(x);
                } else {
                    s.xs = nums;
                }
            }
            if let Some(y) = e.child(NS_C, "yVal") {
                let (v, code) = num_data(y);
                s.vals = v;
                s.fmt_code = code;
            }
        }
        _ => {
            if let Some(c) = e.child(NS_C, "cat") {
                s.cats = cat_data(c);
            }
            if let Some(v) = e.child(NS_C, "val") {
                let (v, code) = num_data(v);
                s.vals = v;
                s.fmt_code = code;
            }
        }
    }
    s
}

fn group(e: &Elem, cx: &Ctx, cs: &mut ChartSpace) -> Option<Group> {
    let name = e.local.as_str();
    let (kind, three_d) = match name {
        "barChart" => (Kind::Bar, false),
        "bar3DChart" => (Kind::Bar, true),
        "lineChart" => (Kind::Line, false),
        "line3DChart" => (Kind::Line, true),
        "areaChart" => (Kind::Area, false),
        "area3DChart" => (Kind::Area, true),
        "pieChart" => (Kind::Pie, false),
        "pie3DChart" => (Kind::Pie, true),
        "doughnutChart" => (Kind::Doughnut, false),
        "scatterChart" => (Kind::Scatter, false),
        "radarChart" => (Kind::Radar, false),
        "bubbleChart" | "stockChart" | "surfaceChart" | "surface3DChart" | "ofPieChart" => {
            (Kind::Unsupported, false)
        }
        _ => return None,
    };
    let grouping = match val(e, "grouping") {
        Some("stacked") => Grouping::Stacked,
        Some("percentStacked") => Grouping::PercentStacked,
        Some("standard") => Grouping::Standard,
        Some("clustered") => Grouping::Clustered,
        _ => {
            if kind == Kind::Bar {
                Grouping::Clustered
            } else {
                Grouping::Standard
            }
        }
    };
    let sty = val(e, "scatterStyle").or_else(|| val(e, "radarStyle"));
    let mut g = Group {
        kind,
        elem: name.to_string(),
        grouping,
        horizontal: val(e, "barDir") == Some("bar"),
        vary_colors: val_b(e, "varyColors").unwrap_or(matches!(kind, Kind::Pie | Kind::Doughnut)),
        series: vec![],
        gap_width: val_f(e, "gapWidth").unwrap_or(150.0),
        overlap: val_f(e, "overlap"),
        ax_ids: e
            .elems()
            .filter(|a| a.is(NS_C, "axId"))
            .filter_map(|a| a.attr("val").and_then(|v| v.parse().ok()))
            .collect(),
        hole_size: val_f(e, "holeSize").unwrap_or(50.0),
        first_slice_ang: val_f(e, "firstSliceAng").unwrap_or(0.0),
        filled: sty == Some("filled"),
        style_lines: matches!(
            sty,
            Some("line") | Some("lineMarker") | Some("smooth") | Some("smoothMarker")
        ) || kind == Kind::Line
            || kind == Kind::Radar,
        style_smooth: matches!(sty, Some("smooth") | Some("smoothMarker")),
        markers: if kind == Kind::Line {
            val_b(e, "marker").unwrap_or(false)
        } else {
            true
        },
        dlbls: e.child(NS_C, "dLbls").map(|d| dlbls(d, cx)),
        three_d,
    };
    if kind == Kind::Unsupported {
        cs.skipped.push(format!("chart type {name}"));
    }
    if three_d {
        cs.skipped.push("3D view drawn flat".to_string());
    }
    for s in e.elems().filter(|s| s.is(NS_C, "ser")) {
        let ser = series(s, cx, kind);
        if s.child(NS_C, "trendline").is_some() {
            cs.skipped.push("trendline".to_string());
        }
        if s.child(NS_C, "errBars").is_some() {
            cs.skipped.push("error bars".to_string());
        }
        g.series.push(ser);
    }
    // Series draw in `order`, not document order.
    g.series.sort_by_key(|s| s.order);
    Some(g)
}

fn axis(e: &Elem, cx: &Ctx) -> Axis {
    let kind = match e.local.as_str() {
        "catAx" => AxisKind::Cat,
        "dateAx" => AxisKind::Date,
        "serAx" => AxisKind::Ser,
        _ => AxisKind::Val,
    };
    let sc = e.child(NS_C, "scaling");
    let grid = |n: &str| e.child(NS_C, n).map(|g| sp_pr(g, cx));
    let nf = e.child(NS_C, "numFmt");
    Axis {
        id: val(e, "axId").and_then(|v| v.parse().ok()).unwrap_or(0),
        kind,
        delete: val_b(e, "delete").unwrap_or(false),
        pos: val(e, "axPos").unwrap_or("l").to_string(),
        min: sc.and_then(|s| val_f(s, "min")),
        max: sc.and_then(|s| val_f(s, "max")),
        log_base: sc.and_then(|s| val_f(s, "logBase")),
        reversed: sc.and_then(|s| val(s, "orientation")) == Some("maxMin"),
        major_grid: grid("majorGridlines"),
        minor_grid: grid("minorGridlines"),
        title: e.child(NS_C, "title").map(|t| title(t, cx)),
        num_fmt: nf.and_then(|n| n.attr("formatCode")).map(str::to_string),
        source_linked: nf
            .and_then(|n| n.attr("sourceLinked"))
            .map(|v| matches!(v, "1" | "true"))
            .unwrap_or(false),
        major_tick: val(e, "majorTickMark").unwrap_or("cross").to_string(),
        minor_tick: val(e, "minorTickMark").unwrap_or("cross").to_string(),
        tick_lbl_pos: val(e, "tickLblPos").unwrap_or("nextTo").to_string(),
        sp: sp_pr(e, cx),
        fmt: e
            .child(NS_C, "txPr")
            .map(|t| text_fmt(t, cx))
            .unwrap_or_default(),
        cross_ax: val(e, "crossAx").and_then(|v| v.parse().ok()).unwrap_or(0),
        crosses: val(e, "crosses").unwrap_or("autoZero").to_string(),
        crosses_at: val_f(e, "crossesAt"),
        cross_between: val(e, "crossBetween").unwrap_or("between").to_string(),
        major_unit: pct(val_f(e, "majorUnit")),
        tick_lbl_skip: val(e, "tickLblSkip").and_then(|v| v.parse().ok()),
    }
}

fn legend(e: &Elem, cx: &Ctx) -> Legend {
    Legend {
        pos: val(e, "legendPos").unwrap_or("r").to_string(),
        layout: manual_layout(e),
        overlay: val_b(e, "overlay").unwrap_or(false),
        sp: sp_pr(e, cx),
        fmt: e
            .child(NS_C, "txPr")
            .map(|t| text_fmt(t, cx))
            .unwrap_or_default(),
        deleted_entries: e
            .elems()
            .filter(|l| l.is(NS_C, "legendEntry") && val_b(l, "delete") == Some(true))
            .filter_map(|l| val(l, "idx").and_then(|v| v.parse().ok()))
            .collect(),
    }
}

/// Parse a chart part. Anything unreadable becomes an empty chart (frame only).
pub fn parse(root: &Elem) -> ChartSpace {
    let rels = Rels::default();
    let cx = empty_cx(&rels);
    let mut cs = ChartSpace {
        disp_blanks_as: "gap".into(),
        ..Default::default()
    };
    cs.rounded = val_b(root, "roundedCorners").unwrap_or(false);
    cs.space_sp = sp_pr(root, &cx);
    if let Some(t) = root.child(NS_C, "txPr") {
        cs.fmt = text_fmt(t, &cx);
    }
    let Some(chart) = root.child(NS_C, "chart") else {
        return cs;
    };
    cs.title = chart.child(NS_C, "title").map(|t| title(t, &cx));
    cs.auto_title_deleted = val_b(chart, "autoTitleDeleted").unwrap_or(false);
    if let Some(v) = val(chart, "dispBlanksAs") {
        cs.disp_blanks_as = v.to_string();
    }
    if chart.child(NS_C, "view3D").is_some() {
        cs.skipped.push("3D view drawn flat".to_string());
    }
    if let Some(l) = chart.child(NS_C, "legend") {
        cs.legend = Some(legend(l, &cx));
    }
    if let Some(pa) = chart.child(NS_C, "plotArea") {
        cs.plot_layout = manual_layout(pa);
        cs.plot_sp = sp_pr(pa, &cx);
        if pa.child(NS_C, "dTable").is_some() {
            cs.skipped.push("data table".to_string());
        }
        for n in &pa.children {
            let Node::Elem(c) = n else { continue };
            if c.ns != NS_C {
                continue;
            }
            match c.local.as_str() {
                "catAx" | "valAx" | "dateAx" | "serAx" => cs.axes.push(axis(c, &cx)),
                _ => {
                    if let Some(g) = group(c, &cx, &mut cs) {
                        cs.groups.push(g);
                    }
                }
            }
        }
    }
    cs.skipped.dedup();
    cs
}

pub fn parse_bytes(data: &[u8]) -> crate::error::Result<ChartSpace> {
    let doc = crate::xml::parse(data)?;
    Ok(parse(&doc.root))
}
