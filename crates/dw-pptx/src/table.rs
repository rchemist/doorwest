//! Tables: grid and merges, table style layering, borders, cell margins and text boxes,
//! and cell hit areas. Pure functions from the parsed model to a layout; drawing is left to the
//! display list. Lengths are EMU in the model and CSS px in the layout.
//!
//! Rules that the spec leaves open were measured and are marked "measured" in the comments:
//! in PowerPoint, on the baseline deck and on a synthetic probe deck (default style parts,
//! column bands, corners, `a:tblBg`, cell borders that meet, row heights under a short
//! frame). What no deck showed is marked "assumed".
use crate::color::{Color, ColorBase, Rgba, SchemeColor};
use crate::deck::Deck;
use crate::error::Result;
use crate::model::fill::{Fill, Line};
use crate::model::shape::FrameContent;
use crate::model::shape::{Shape, Xfrm};
use crate::model::table::{Cell, CellProps, Table, TableStyle, TableStylePart};
use crate::model::text::{RunProps, TextBody};
use crate::model::theme::ColorMap;
use crate::style::effective_color_map;
use crate::text::resolve::{emu_px, Anchor, Vert};
use crate::text::{layout_body, LaidOutBody, LayoutOpts, Measurer, TextEnv};

/// `a:tableStyleId` of PowerPoint's default table style ("Medium Style 2 – Accent 1").
pub const DEFAULT_STYLE_ID: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";
/// The null GUID: PowerPoint writes it when a table has no style.
pub const NO_STYLE_ID: &str = "{00000000-0000-0000-0000-000000000000}";
/// Cell margins when `a:tcPr` says nothing: 0.1 in left and right.
pub const DEFAULT_MARGIN_X: i64 = 91_440;
/// … and 0.05 in top and bottom.
pub const DEFAULT_MARGIN_Y: i64 = 45_720;
/// 0.5 pt: the line of a table without a style, and the width of a line that states none.
pub const HAIRLINE: i64 = 6_350;

const PT: i64 = 12_700;
/// Grids larger than this skip the shared-edge resolution.
const MAX_SLOTS: usize = 1 << 22;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// One border of a cell. `width` is in px; a line of width 0 with a visible color is a
/// hairline. `NONE` is "no line".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub color: Rgba,
    pub width: f64,
}

impl Edge {
    pub const NONE: Edge = Edge {
        color: Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        },
        width: 0.0,
    };
}

/// Text defaults of the table style (`a:tcTxStyle`). A `None` field leaves the text alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

/// One `a:tc` that is not a merge continuation, with its resolved box and style.
#[derive(Clone, Debug, PartialEq)]
pub struct CellLayout {
    /// `a:tr` index and the cell's index in that row: the pair P1 edit spots use.
    pub row: usize,
    pub col: usize,
    /// First grid column.
    pub grid_col: usize,
    pub col_span: u32,
    pub row_span: u32,
    /// Unrotated box in slide px. The frame's rotation and flips are not applied.
    pub rect: Rect,
    /// Left, top, right, bottom, px.
    pub margins: [f64; 4],
    pub anchor: Anchor,
    pub anchor_ctr: bool,
    pub vert: Vert,
    /// Style fill after the cell's own; `None` = no fill (also `a:noFill`).
    pub fill: Option<Rgba>,
    pub top: Edge,
    pub right: Edge,
    pub bottom: Edge,
    pub left: Edge,
    /// Text laid out in `rect` minus `margin`; `None` when the cell has no text body.
    pub text: Option<LaidOutBody>,
}

impl CellLayout {
    pub fn merged(&self) -> bool {
        self.col_span > 1 || self.row_span > 1
    }

    /// The P1 edit spot of this cell (`{slide path}#{shape id}/c{row},{col}`).
    pub fn spot_id(&self, path: &str, shape_id: u32) -> String {
        format!("{}#{}/c{},{}", path, shape_id, self.row, self.col)
    }
}

/// Where the style of a laid-out table came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleOrigin {
    /// `tableStyles.xml` defines the style the table points to.
    File,
    /// The table names PowerPoint's default style and the file does not define it: approximated
    /// from the theme colors. The display list records a `Skip`.
    BuiltinDefault,
    /// No `tableStyleId`, or the null GUID: a plain thin grid without fills.
    Unstyled,
    /// A GUID that neither the file nor this engine knows: drawn like `Unstyled`, `Skip`.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableLayout {
    /// Origin cells in document order; merge continuations are left out.
    pub cells: Vec<CellLayout>,
    /// Left edge of every grid column (px); length = columns + 1.
    pub col_x: Vec<f64>,
    /// Top edge of every row after rows grew to fit their text (px); length = rows + 1.
    pub row_y: Vec<f64>,
    /// The style's `a:tblBg`, painted under the cells; `None` when the style has none.
    pub bg: Option<Rgba>,
    pub style: StyleOrigin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitArea {
    pub row: usize,
    pub col: usize,
    /// P1 edit spot id.
    pub id: String,
    /// Cell corners in slide px, clockwise from the top left, after rotation and flips.
    pub poly: [[f64; 2]; 4],
}

pub fn layout_table(
    t: &Table,
    xfrm: Option<&Xfrm>,
    styles: &[TableStyle],
    env: &TextEnv,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> TableLayout {
    let (st, style) = resolve_style(t, styles, env);
    let rows = t.rows.len();
    let (start, cols) = grid_columns(t);
    let items = origin_cells(t, &start);
    let (ox, oy, ex, ey) = xfrm
        .map(|x| {
            (
                emu_px(x.off_x),
                emu_px(x.off_y),
                emu_px(x.ext_cx),
                emu_px(x.ext_cy),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0, 0.0));
    let col_w = sizes(&t.cols, cols, ex, xfrm.is_some(), false);
    let declared: Vec<i64> = t.rows.iter().map(|r| r.h).collect();
    let base = sizes(&declared, rows, ey, xfrm.is_some(), true);
    let mut heights = base.clone();
    let resolved: Vec<Resolved> = items
        .iter()
        .map(|it| {
            let cell = &t.rows[it.pos.r].cells[it.ci];
            cell_style(
                t,
                &st,
                &it.pos,
                rows,
                cols,
                env,
                &cell.props,
                style == StyleOrigin::BuiltinDefault,
            )
        })
        .collect();
    // Rows grow to hold their text (measured: both PowerPoint and LibreOffice do).
    let mut wide: Vec<(usize, f64)> = Vec::new();
    let mut laid: Vec<Option<LaidOutBody>> = vec![None; items.len()];
    for (i, (it, res)) in items.iter().zip(&resolved).enumerate() {
        let cell = &t.rows[it.pos.r].cells[it.ci];
        if cell.text.is_none() {
            continue;
        }
        let (w, h) = span_size(&col_w, &heights, &it.pos);
        let out = cell_text(cell, res.text.clone(), env, w, h, m, opts);
        if vert_of(&cell.props, cell.text.as_ref().unwrap()) == Vert::Horz {
            if it.pos.rs == 1 {
                heights[it.pos.r] = heights[it.pos.r].max(out.fit_height);
            } else {
                wide.push((i, out.fit_height));
            }
        }
        laid[i] = Some(out);
    }
    // A cell over several rows grows only the last of them.
    for (i, need) in wide {
        let p = &items[i].pos;
        let h = span_size(&col_w, &heights, p).1;
        if need > h {
            heights[p.r + p.rs - 1] += need - h;
        }
    }
    let col_x = cumsum(&col_w, ox);
    let row_y = cumsum(&heights, oy);
    let mut cells: Vec<CellLayout> = Vec::with_capacity(items.len());
    let mut direct: Vec<[bool; 4]> = Vec::with_capacity(items.len());
    for (it, res) in items.iter().zip(&resolved) {
        let cell = &t.rows[it.pos.r].cells[it.ci];
        let (w, h) = span_size(&col_w, &heights, &it.pos);
        cells.push(CellLayout {
            row: it.pos.r,
            col: it.ci,
            grid_col: it.pos.c,
            col_span: it.pos.cs as u32,
            row_span: it.pos.rs as u32,
            rect: Rect {
                x: col_x[it.pos.c],
                y: row_y[it.pos.r],
                w,
                h,
            },
            margins: margin_emu(&cell.props).map(emu_px),
            anchor: anchor_of(&cell.props),
            anchor_ctr: cell
                .text
                .as_ref()
                .is_some_and(|b| b.body_pr.anchor_ctr == Some(true)),
            vert: cell
                .text
                .as_ref()
                .map_or(Vert::Horz, |b| vert_of(&cell.props, b)),
            fill: res.fill,
            top: res.edges[0],
            right: res.edges[1],
            bottom: res.edges[2],
            left: res.edges[3],
            text: None,
        });
        direct.push(res.direct);
    }
    resolve_edges(&mut cells, &direct, rows, cols, is_plain(style));
    for (i, c) in cells.iter_mut().enumerate() {
        let it = &items[i];
        let cell = &t.rows[it.pos.r].cells[it.ci];
        // A moved row changes the box: lay the text out again in the final one.
        let moved = heights[it.pos.r..it.pos.r + it.pos.rs] != base[it.pos.r..it.pos.r + it.pos.rs];
        c.text = match laid[i].take() {
            Some(out) if !moved => Some(out),
            _ => t.rows[it.pos.r].cells[it.ci].text.as_ref().map(|_| {
                cell_text(
                    cell,
                    resolved[i].text.clone(),
                    env,
                    c.rect.w,
                    c.rect.h,
                    m,
                    opts,
                )
            }),
        };
    }
    TableLayout {
        cells,
        col_x,
        row_y,
        bg: st
            .tbl_bg
            .as_ref()
            .and_then(|f| style_fill(env, f))
            .filter(|c| c.a > 0),
        style,
    }
}

/// Hit areas of the cells a tap can land in: every laid-out cell, so the origin of a merge
/// (it spans its whole area); continuation cells are not cells and get none.
impl TableLayout {
    pub fn width(&self) -> f64 {
        self.col_x.last().copied().unwrap_or(0.0) - self.col_x.first().copied().unwrap_or(0.0)
    }

    pub fn height(&self) -> f64 {
        self.row_y.last().copied().unwrap_or(0.0) - self.row_y.first().copied().unwrap_or(0.0)
    }

    pub fn hit_areas(&self, xfrm: Option<&Xfrm>, path: &str, shape_id: u32) -> Vec<HitArea> {
        let (cx, cy, deg, fh, fv) = xfrm
            .map(|x| {
                (
                    emu_px(x.off_x) + emu_px(x.ext_cx) / 2.0,
                    emu_px(x.off_y) + emu_px(x.ext_cy) / 2.0,
                    x.rot as f64 / 60_000.0,
                    x.flip_h,
                    x.flip_v,
                )
            })
            .unwrap_or((0.0, 0.0, 0.0, false, false));
        let (sin, cos) = deg.to_radians().sin_cos();
        self.cells
            .iter()
            .map(|c| {
                let r = c.rect;
                let corners = [
                    [r.x, r.y],
                    [r.x + r.w, r.y],
                    [r.x + r.w, r.y + r.h],
                    [r.x, r.y + r.h],
                ];
                let poly = corners.map(|[x, y]| {
                    // Clockwise, around the frame's center.
                    let (mut dx, mut dy) = (x - cx, y - cy);
                    if fh {
                        dx = -dx;
                    }
                    if fv {
                        dy = -dy;
                    }
                    [cx + dx * cos - dy * sin, cy + dx * sin + dy * cos]
                });
                HitArea {
                    row: c.row,
                    col: c.col,
                    id: c.spot_id(path, shape_id),
                    poly,
                }
            })
            .collect()
    }
}

/// One table graphic frame of a slide with its layout.
pub struct TableBox {
    pub shape_id: u32,
    pub name: String,
    pub path: String,
    pub xfrm: Option<Xfrm>,
    pub layout: TableLayout,
}

/// Tables at the top level of slide `i`, in document order. Cell text inherits the
/// presentation's `defaultTextStyle`.
pub fn layout_slide_tables(
    deck: &Deck,
    i: usize,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Result<Vec<TableBox>> {
    let ctx = deck.slide_context(i)?;
    Ok(layout_slide_tables_ctx(deck, &ctx, m, opts))
}

/// [`layout_slide_tables`] for a slide context the caller already holds.
pub fn layout_slide_tables_ctx(
    deck: &Deck,
    ctx: &crate::deck::SlideContext,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> Vec<TableBox> {
    let map = effective_color_map(
        ctx.slide.color_map_override.as_ref(),
        ctx.layout
            .as_ref()
            .and_then(|l| l.color_map_override.as_ref()),
        ctx.master
            .as_ref()
            .map(|m| &m.color_map)
            .unwrap_or(&ColorMap::default_map()),
    );
    let theme = ctx.theme.clone();
    let mut env = TextEnv::plain(&theme, &map);
    env.inherited.push(&deck.presentation().default_text_style);
    env.slide_number = Some(ctx.index as u32 + 1);
    let styles = deck.table_styles();
    ctx.slide
        .common
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Frame(f) if matches!(f.content, FrameContent::Table(_)) => {
                let FrameContent::Table(t) = &f.content else {
                    unreachable!()
                };
                Some(TableBox {
                    shape_id: f.base.id,
                    name: f.base.name.clone(),
                    path: ctx.slide.path.clone(),
                    xfrm: f.xfrm,
                    layout: layout_table(t, f.xfrm.as_ref(), &styles, &env, m, opts),
                })
            }
            _ => None,
        })
        .collect()
}

// ── internals ──────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Whole,
    Band1H,
    Band2H,
    Band1V,
    Band2V,
    LastCol,
    FirstCol,
    LastRow,
    FirstRow,
    Se,
    Sw,
    Ne,
    Nw,
}

fn part(st: &TableStyle, k: Kind) -> Option<&TableStylePart> {
    match k {
        Kind::Whole => st.whole_tbl.as_ref(),
        Kind::Band1H => st.band1_h.as_ref(),
        Kind::Band2H => st.band2_h.as_ref(),
        Kind::Band1V => st.band1_v.as_ref(),
        Kind::Band2V => st.band2_v.as_ref(),
        Kind::LastCol => st.last_col.as_ref(),
        Kind::FirstCol => st.first_col.as_ref(),
        Kind::LastRow => st.last_row.as_ref(),
        Kind::FirstRow => st.first_row.as_ref(),
        Kind::Se => st.se_cell.as_ref(),
        Kind::Sw => st.sw_cell.as_ref(),
        Kind::Ne => st.ne_cell.as_ref(),
        Kind::Nw => st.nw_cell.as_ref(),
    }
}

fn solid(c: Color) -> Fill {
    Fill::Solid(c)
}

fn scheme(s: SchemeColor) -> Color {
    Color {
        base: ColorBase::Scheme(s),
        transforms: vec![],
    }
}

fn line_of(w: i64, c: Color) -> Line {
    Line {
        w: Some(w),
        fill: Some(solid(c)),
        ..Line::default()
    }
}

/// Mix a color with white by `t` (0 = the color, 1 = white) in linear-light sRGB. This is
/// what the theme's "lighter 60 % / 80 %" table fills are (measured: accent `2E6FD8` gives
/// `CDD5F0` and `E8EBF8`, both exact).
pub fn tint(c: Rgba, t: f64) -> Rgba {
    let ch = |v: u8| {
        let s = v as f64 / 255.0;
        let lin = if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        };
        let m = lin + (1.0 - lin) * t;
        let out = if m <= 0.0031308 {
            12.92 * m
        } else {
            1.055 * m.powf(1.0 / 2.4) - 0.055
        };
        (out * 255.0).round().clamp(0.0, 255.0) as u8
    };
    Rgba {
        r: ch(c.r),
        g: ch(c.g),
        b: ch(c.b),
        a: c.a,
    }
}

/// A table without a style: a thin black grid, no fills (measured on the baseline deck).
fn plain_style() -> TableStyle {
    let black = line_of(HAIRLINE, Color::srgb(0, 0, 0));
    TableStyle {
        id: String::new(),
        name: String::new(),
        whole_tbl: Some(TableStylePart {
            ln_l: Some(black.clone()),
            ln_r: Some(black.clone()),
            ln_t: Some(black.clone()),
            ln_b: Some(black.clone()),
            ln_inside_h: Some(black.clone()),
            ln_inside_v: Some(black),
            ..TableStylePart::default()
        }),
        ..TableStyle::default()
    }
}

/// PowerPoint's default table style ("Medium Style 2 – Accent 1") from the theme: accent 1
/// header, footer, first and last columns under white bold text, banded body in "lighter
/// 60 % / 80 %", white inner lines. Measured on a probe deck rendered by PowerPoint.
fn builtin_default(env: &TextEnv) -> TableStyle {
    let a = env.rgba(&scheme(SchemeColor::Accent1));
    let white = scheme(SchemeColor::Lt1);
    let tx = scheme(SchemeColor::Tx1);
    let white_1 = line_of(PT, white.clone());
    let white_3 = line_of(3 * PT, white);
    let white_text = Some(scheme(SchemeColor::Lt1));
    let bold = Some(true);
    // A band row or column is its tint alone: the lines between body cells all come from
    // `wholeTbl` (measured: 1 pt white on every body boundary, banded or not).
    let banded = |t: f64| TableStylePart {
        fill: Some(solid(Color::srgb(tint(a, t).r, tint(a, t).g, tint(a, t).b))),
        ..TableStylePart::default()
    };
    let end_col = TableStylePart {
        fill: Some(solid(scheme(SchemeColor::Accent1))),
        text_color: white_text.clone(),
        bold,
        ln_inside_h: Some(white_1.clone()),
        ..TableStylePart::default()
    };
    TableStyle {
        id: DEFAULT_STYLE_ID.to_string(),
        name: "Medium Style 2 - Accent 1".to_string(),
        whole_tbl: Some(TableStylePart {
            text_color: Some(tx.clone()),
            ln_inside_h: Some(white_1.clone()),
            ln_inside_v: Some(white_1.clone()),
            ..TableStylePart::default()
        }),
        band1_h: Some(banded(0.6)),
        band2_h: Some(banded(0.8)),
        band1_v: Some(banded(0.6)),
        band2_v: Some(banded(0.8)),
        first_row: Some(TableStylePart {
            fill: Some(solid(scheme(SchemeColor::Accent1))),
            text_color: white_text.clone(),
            bold,
            ln_b: Some(white_3.clone()),
            ln_inside_h: Some(white_3),
            ln_inside_v: Some(white_1.clone()),
            ..TableStylePart::default()
        }),
        // The last row is a footer bar: the accent under white bold text.
        last_row: Some(TableStylePart {
            fill: Some(solid(scheme(SchemeColor::Accent1))),
            text_color: white_text.clone(),
            bold,
            ln_t: Some(line_of(3 * PT, scheme(SchemeColor::Lt1))),
            ..TableStylePart::default()
        }),
        first_col: Some(end_col),
        last_col: Some(TableStylePart {
            fill: Some(solid(scheme(SchemeColor::Accent1))),
            text_color: white_text,
            bold,
            ln_inside_h: Some(white_1),
            ..TableStylePart::default()
        }),
        ..TableStyle::default()
    }
}

/// A table without a usable style: its grid lines are the default black hairlines.
fn is_plain(style: StyleOrigin) -> bool {
    matches!(style, StyleOrigin::Unstyled | StyleOrigin::Unknown)
}

fn resolve_style(t: &Table, styles: &[TableStyle], env: &TextEnv) -> (TableStyle, StyleOrigin) {
    let id = t.style_id.as_deref().map(str::trim);
    match id {
        None | Some(NO_STYLE_ID) => (plain_style(), StyleOrigin::Unstyled),
        Some(id) => match styles.iter().find(|s| s.id.eq_ignore_ascii_case(id)) {
            Some(s) => (s.clone(), StyleOrigin::File),
            None if id.eq_ignore_ascii_case(DEFAULT_STYLE_ID) => {
                (builtin_default(env), StyleOrigin::BuiltinDefault)
            }
            None => (plain_style(), StyleOrigin::Unknown),
        },
    }
}

fn fill_color(env: &TextEnv, f: &Fill) -> Option<Rgba> {
    match f {
        Fill::Solid(c) => Some(env.rgba(c)),
        Fill::Gradient { stops, .. } => stops.first().map(|s| env.rgba(&s.color)),
        Fill::Pattern { fg, .. } => Some(env.rgba(fg)),
        Fill::None => Some(Edge::NONE.color),
        _ => None,
    }
}

/// A cell's style fills; a picture or group fill is ignored, a gradient becomes its first stop.
fn style_fill(env: &TextEnv, f: &Fill) -> Option<Rgba> {
    match f {
        Fill::Solid(_) | Fill::None | Fill::Gradient { .. } | Fill::Pattern { .. } => {
            fill_color(env, f)
        }
        _ => None,
    }
}

/// The edge a `a:lnL`-like element draws. No fill child, `a:noFill`, a picture or a group
/// fill: no line. No `w`: 0.5 pt.
fn edge_of(env: &TextEnv, l: &Line) -> Edge {
    match l.fill.as_ref().and_then(|f| fill_color(env, f)) {
        Some(color) if color.a > 0 => Edge {
            color,
            width: emu_px(l.w.unwrap_or(HAIRLINE).max(0)),
        },
        _ => Edge::NONE,
    }
}

struct Pos {
    r: usize,
    c: usize,
    rs: usize,
    cs: usize,
}

/// The style parts over a cell, lowest first: the order of `CT_TableStyle` is its layering
/// order, so `firstRow` wins over `firstCol` where they meet.
///
/// `builtin` is the built-in default style, which bands differently when rows and columns are
/// both banded: the column bands show in the second band rows only (measured; a style from
/// `tableStyles.xml` layers both, as written).
fn layers(t: &Table, p: &Pos, rows: usize, cols: usize, builtin: bool) -> Vec<Kind> {
    let mut out = vec![Kind::Whole];
    let head = usize::from(t.first_row);
    let lead = usize::from(t.first_col);
    let row_banded = t.band_row && p.r >= head && !(t.last_row && p.r + p.rs >= rows);
    let second = if row_banded {
        out.push(if (p.r - head).is_multiple_of(2) {
            Kind::Band1H
        } else {
            Kind::Band2H
        });
        (p.r - head) % 2 == 1
    } else {
        false
    };
    let column_banded = t.band_col && p.c >= lead && !(t.last_col && p.c + p.cs >= cols);
    if column_banded && (second || !row_banded || !builtin) {
        out.push(if (p.c - lead).is_multiple_of(2) {
            Kind::Band1V
        } else {
            Kind::Band2V
        });
    }
    if t.last_col && p.c + p.cs >= cols {
        out.push(Kind::LastCol);
    }
    if t.first_col && p.c == 0 {
        out.push(Kind::FirstCol);
    }
    if t.last_row && p.r + p.rs >= rows {
        out.push(Kind::LastRow);
    }
    if t.first_row && p.r == 0 {
        out.push(Kind::FirstRow);
    }
    // A corner part lies over all the others, and only where both of its flags meet.
    let top = t.first_row && p.r == 0;
    let bottom = t.last_row && p.r + p.rs >= rows;
    if t.last_col && p.c + p.cs >= cols {
        out.extend(
            [bottom.then_some(Kind::Se), top.then_some(Kind::Ne)]
                .into_iter()
                .flatten(),
        );
    }
    if t.first_col && p.c == 0 {
        out.extend(
            [bottom.then_some(Kind::Sw), top.then_some(Kind::Nw)]
                .into_iter()
                .flatten(),
        );
    }
    out
}

/// The lines one style part gives a cell: top, right, bottom, left. `insideH`/`insideV` on
/// inner edges and `top`/`bottom`/`left`/`right` on the table's edges — and on the own edge
/// of the band the part styles (`firstRow` draws its `bottom` under the header row).
fn part_edges<'a>(
    st: &'a TableStyle,
    k: Kind,
    p: &Pos,
    rows: usize,
    cols: usize,
) -> [Option<&'a Line>; 4] {
    let Some(x) = part(st, k) else {
        return [None; 4];
    };
    let last_r = p.r + p.rs >= rows;
    let last_c = p.c + p.cs >= cols;
    // Own edges (top, right, bottom, left) of the band the part styles: both ends of a row
    // or column part (`firstRow` draws its `top` and its `bottom`). A corner part's are the
    // two table edges it sits on (`nwCell` draws `top` and `left`).
    let own: [bool; 4] = match k {
        Kind::FirstRow => [true, false, true, false],
        Kind::LastRow => [true, false, true, false],
        Kind::FirstCol => [false, true, false, true],
        Kind::LastCol => [false, true, false, true],
        Kind::Nw => [true, false, false, true],
        Kind::Ne => [true, true, false, false],
        Kind::Sw => [false, false, true, true],
        Kind::Se => [false, true, true, false],
        _ => [false; 4],
    };
    // `own`: the part styles the band this edge closes or opens, so its outer line applies
    // there (`firstRow/a:bottom` under the header row).
    let pick = |own: bool, edge: bool, outer: Option<&'a Line>, inner: Option<&'a Line>| {
        if own || edge {
            outer
        } else {
            inner
        }
    };
    [
        pick(own[0], p.r == 0, x.ln_t.as_ref(), x.ln_inside_h.as_ref()),
        pick(own[1], last_c, x.ln_r.as_ref(), x.ln_inside_v.as_ref()),
        pick(own[2], last_r, x.ln_b.as_ref(), x.ln_inside_h.as_ref()),
        pick(own[3], p.c == 0, x.ln_l.as_ref(), x.ln_inside_v.as_ref()),
    ]
}

struct Item {
    /// Cell index in its row.
    ci: usize,
    pos: Pos,
}

/// Grid column of every cell and the number of grid columns.
fn grid_columns(t: &Table) -> (Vec<Vec<usize>>, usize) {
    let mut start: Vec<Vec<usize>> = Vec::with_capacity(t.rows.len());
    let mut cols = t.cols.len();
    for row in &t.rows {
        let mut v: Vec<usize> = Vec::with_capacity(row.cells.len());
        let mut c = 0usize;
        let mut i = 0usize;
        while let Some(cell) = row.cells.get(i) {
            v.push(c);
            if cell.h_merge || cell.v_merge {
                // A continuation that follows nothing: one column of its own.
                c += 1;
                i += 1;
                continue;
            }
            let n = followers(&row.cells[i + 1..], |f| f.h_merge && !f.v_merge);
            for k in 1..=n {
                v.push(c + k);
            }
            c += cell.grid_span.clamp(1, 63).max(1 + n as u32) as usize;
            i += 1 + n;
        }
        cols = cols.max(c);
        start.push(v);
    }
    (start, cols)
}

fn followers(cells: &[Cell], f: impl Fn(&Cell) -> bool) -> usize {
    cells.iter().take_while(|c| f(c)).count()
}

/// The cells that are not merge continuations. ECMA-376 states a merge on the origin
/// (`gridSpan`/`rowSpan`) and lists the covered cells as `hMerge`/`vMerge` continuations;
/// a file may give either, so the span is the larger of the two.
fn origin_cells(t: &Table, start: &[Vec<usize>]) -> Vec<Item> {
    let rows = t.rows.len();
    let mut items: Vec<Item> = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            if cell.h_merge || cell.v_merge {
                continue;
            }
            let c = start[r][ci];
            let h = followers(&row.cells[ci + 1..], |f| f.h_merge && !f.v_merge);
            let below = (r + 1..rows).take_while(|k| {
                start[*k]
                    .iter()
                    .position(|&x| x == c)
                    .is_some_and(|j| t.rows[*k].cells[j].v_merge && !t.rows[*k].cells[j].h_merge)
            });
            items.push(Item {
                ci,
                pos: Pos {
                    r,
                    c,
                    rs: cell.row_span.clamp(1, 63).max(1 + below.count() as u32) as usize,
                    cs: cell.grid_span.clamp(1, 63).max(1 + h as u32) as usize,
                },
            });
        }
    }
    items
}

/// Column widths or row heights in px. The frame stretches or shrinks the declared column
/// widths to its extent; sizes that are all zero share the extent. Rows keep their declared
/// heights whatever the frame height (`no_shrink`; PowerPoint and LibreOffice both keep them —
/// tables deck slides 1-2 against both baselines).
fn sizes(decl: &[i64], n: usize, ext: f64, has_frame: bool, no_shrink: bool) -> Vec<f64> {
    let sum: i64 = decl.iter().map(|v| (*v).max(0)).sum();
    let k = if has_frame && sum > 0 {
        let k = ext / emu_px(sum);
        if no_shrink {
            1.0
        } else {
            k
        }
    } else if has_frame && n > 0 {
        ext / n as f64
    } else {
        1.0
    };
    (0..n)
        .map(|i| decl.get(i).map_or(0.0, |v| emu_px((*v).max(0))) * k)
        .collect()
}

fn cumsum(v: &[f64], off: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(v.len() + 1);
    out.push(off);
    for x in v {
        out.push(out.last().unwrap_or(&off) + x);
    }
    out
}

fn span_size(col_w: &[f64], heights: &[f64], p: &Pos) -> (f64, f64) {
    let sum = |v: &[f64], a: usize, n: usize| v[a..(a + n).min(v.len())].iter().sum::<f64>();
    (sum(col_w, p.c, p.cs), sum(heights, p.r, p.rs))
}

fn anchor_of(p: &CellProps) -> Anchor {
    match p.anchor.as_deref() {
        Some("b") => Anchor::Bottom,
        Some("ctr") => Anchor::Center,
        _ => Anchor::Top,
    }
}

fn vert_of(p: &CellProps, body: &TextBody) -> Vert {
    // `a:tcPr/@vert` over the text body's.
    match p
        .vert
        .as_deref()
        .or(body.body_pr.vert.as_deref())
        .unwrap_or("horz")
    {
        "vert" | "mongolianVert" => Vert::Rot90,
        "vert270" => Vert::Rot270,
        "eaVert" => Vert::EaVert,
        "wordArtVert" | "wordArtVertRtl" => Vert::Stacked,
        _ => Vert::Horz,
    }
}

/// Left, top, right, bottom, EMU.
fn margin_emu(p: &CellProps) -> [i64; 4] {
    [
        p.mar_l.unwrap_or(DEFAULT_MARGIN_X),
        p.mar_t.unwrap_or(DEFAULT_MARGIN_Y),
        p.mar_r.unwrap_or(DEFAULT_MARGIN_X),
        p.mar_b.unwrap_or(DEFAULT_MARGIN_Y),
    ]
}

struct Resolved {
    fill: Option<Rgba>,
    /// Top, right, bottom, left.
    edges: [Edge; 4],
    /// Per edge: stated by the cell itself, not by the table style.
    direct: [bool; 4],
    text: TextStyle,
}

/// Fill, edges and text defaults of a cell: style layers low to high, then the cell's own.
#[allow(clippy::too_many_arguments)]
fn cell_style(
    t: &Table,
    st: &TableStyle,
    p: &Pos,
    rows: usize,
    cols: usize,
    env: &TextEnv,
    own: &CellProps,
    builtin: bool,
) -> Resolved {
    let mut fill = None;
    let mut text = TextStyle::default();
    let mut e: [Option<Edge>; 4] = [None; 4];
    for k in layers(t, p, rows, cols, builtin) {
        if let Some(x) = part(st, k) {
            if let Some(f) = x.fill.as_ref().and_then(|f| style_fill(env, f)) {
                fill = Some(f);
            }
            if x.text_color.is_some() {
                text.color = x.text_color.clone();
            }
            text.bold = x.bold.or(text.bold);
            text.italic = x.italic.or(text.italic);
        }
        for (i, l) in part_edges(st, k, p, rows, cols).into_iter().enumerate() {
            if let Some(l) = l {
                e[i] = Some(edge_of(env, l));
            }
        }
    }
    if let Some(f) = own.fill.as_ref().and_then(|f| fill_color(env, f)) {
        fill = Some(f);
    }
    let mut direct = [false; 4];
    for (i, l) in [&own.ln_t, &own.ln_r, &own.ln_b, &own.ln_l]
        .into_iter()
        .enumerate()
    {
        if let Some(l) = l {
            e[i] = Some(edge_of(env, l));
            direct[i] = true;
        }
    }
    Resolved {
        fill: fill.filter(|f| f.a > 0),
        edges: e.map(|e| e.unwrap_or(Edge::NONE)),
        direct,
        text,
    }
}

/// Lay a cell's text out in a `w`×`h` box: margins, anchor and vertical writing from the
/// cell; text color and emphasis from the table style where the text says nothing.
fn cell_text(
    cell: &Cell,
    ts: TextStyle,
    env: &TextEnv,
    w: f64,
    h: f64,
    m: &dyn Measurer,
    opts: &LayoutOpts,
) -> LaidOutBody {
    let body = cell.text.as_ref().expect("cell with a text body");
    let mar = margin_emu(&cell.props);
    let mut b = body.clone();
    b.body_pr.l_ins = Some(mar[0]);
    b.body_pr.t_ins = Some(mar[1]);
    b.body_pr.r_ins = Some(mar[2]);
    b.body_pr.b_ins = Some(mar[3]);
    if cell.props.anchor.is_some() {
        b.body_pr.anchor = cell.props.anchor.clone();
    }
    if cell.props.vert.is_some() {
        b.body_pr.vert = cell.props.vert.clone();
    }
    let mut cenv = TextEnv::plain(env.theme, env.color_map);
    cenv.inherited = env.inherited.clone();
    cenv.inherited_body = env.inherited_body.clone();
    cenv.slide_number = env.slide_number;
    cenv.font_ref_color = ts.color.clone().or_else(|| env.font_ref_color.clone());
    let apply = |rp: &mut Option<RunProps>| {
        if rp.is_none() && ts.color.is_none() && ts.bold.is_none() && ts.italic.is_none() {
            return;
        }
        let rp = rp.get_or_insert_with(RunProps::default);
        if rp.fill.is_none() {
            rp.fill = ts.color.clone().map(Fill::Solid);
        }
        rp.b = rp.b.or(ts.bold);
        rp.i = rp.i.or(ts.italic);
    };
    for para in &mut b.paragraphs {
        for run in &mut para.runs {
            apply(&mut run.props);
        }
        apply(&mut para.end_props);
        if let Some(pp) = &mut para.props {
            apply(&mut pp.def_rpr);
        }
    }
    // The insets carry the margins: the box is the whole cell.
    layout_body(&b, &cenv, w.max(0.0), h.max(0.0), m, opts)
}

#[derive(Clone, Copy)]
struct Cand {
    edge: Edge,
    /// The cell states this edge itself (`a:tcPr`), as a line or `a:noFill`.
    direct: bool,
}

/// Of two borders on one edge — `a` from the cell that comes first, its right or bottom
/// side, `b` from the next cell's left or top — one line for both cells.
///
/// Measured in PowerPoint: a border the first cell states wins, whatever the next cell
/// says (`[red 1pt | blue 3pt]` is red 1pt, `a:noFill` on the first side leaves no line, also
/// against a line on the second). In a table without a style the grid line the first cell
/// does not state stays black and takes the second cell's width. The next cell's `a:noFill`
/// does not remove a line the first cell has from the style either. Not measured, assumed:
/// in a styled table the next cell's own line beats the style's line, and of two style
/// lines the thicker, then the later.
fn wins(a: Cand, b: Cand, plain: bool) -> Cand {
    if a.direct {
        return a;
    }
    if plain && a.edge.color.a > 0 {
        let taken = b.direct && b.edge.color.a > 0;
        return Cand {
            edge: Edge {
                color: a.edge.color,
                width: if taken { b.edge.width } else { a.edge.width },
            },
            direct: false,
        };
    }
    if b.direct && b.edge.color.a > 0 {
        return b;
    }
    if a.edge.width > b.edge.width {
        a
    } else {
        b
    }
}

/// Neighbouring cells disagree where they meet. Make every shared edge one line in both
/// cells; a merged cell takes the line of the first part of each of its sides. `plain`: the
/// table has no style, so an edge no cell states is the default grid line.
fn resolve_edges(
    cells: &mut [CellLayout],
    direct: &[[bool; 4]],
    rows: usize,
    cols: usize,
    plain: bool,
) {
    if rows.saturating_mul(cols) > MAX_SLOTS {
        return;
    }
    let mut h: Vec<Option<Cand>> = vec![None; (rows + 1) * cols];
    let mut v: Vec<Option<Cand>> = vec![None; rows * (cols + 1)];
    let put = |slot: &mut Option<Cand>, edge: Edge, direct: bool| {
        let new = Cand { edge, direct };
        *slot = Some(match *slot {
            Some(old) => wins(old, new, plain),
            None => new,
        });
    };
    let geo = |c: &CellLayout| (c.row, c.grid_col, c.row_span as usize, c.col_span as usize);
    for (c, d) in cells.iter().zip(direct) {
        let (r, c0, rs, cs) = geo(c);
        for k in c0..c0 + cs {
            if r < rows && k < cols {
                put(&mut h[r * cols + k], c.top, d[0]);
            }
            if r + rs <= rows && k < cols {
                put(&mut h[(r + rs) * cols + k], c.bottom, d[2]);
            }
        }
        for k in r..r + rs {
            if k < rows && c0 + cs <= cols {
                put(&mut v[k * (cols + 1) + c0 + cs], c.right, d[1]);
            }
            if k < rows {
                put(&mut v[k * (cols + 1) + c0], c.left, d[3]);
            }
        }
    }
    for c in cells.iter_mut() {
        let (r, c0, rs, cs) = geo(c);
        if r < rows && c0 < cols {
            c.top = h[r * cols + c0].map_or(c.top, |x| x.edge);
        }
        if r + rs <= rows && c0 < cols {
            c.bottom = h[(r + rs) * cols + c0].map_or(c.bottom, |x| x.edge);
        }
        if r < rows && c0 + cs <= cols {
            c.right = v[r * (cols + 1) + c0 + cs].map_or(c.right, |x| x.edge);
        }
        if r < rows {
            c.left = v[r * (cols + 1) + c0].map_or(c.left, |x| x.edge);
        }
    }
}
