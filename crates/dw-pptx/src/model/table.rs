//! Tables (`a:tbl` inside a graphic frame).
use crate::color::Color;
use crate::model::fill::{Fill, Line};
use crate::model::shape::Span;
use crate::model::text::TextBody;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellProps {
    pub mar_l: Option<i64>,
    pub mar_r: Option<i64>,
    pub mar_t: Option<i64>,
    pub mar_b: Option<i64>,
    pub anchor: Option<String>,
    pub vert: Option<String>,
    pub fill: Option<Fill>,
    pub ln_l: Option<Line>,
    pub ln_r: Option<Line>,
    pub ln_t: Option<Line>,
    pub ln_b: Option<Line>,
    pub ln_tl_to_br: Option<Line>,
    pub ln_bl_to_tr: Option<Line>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub grid_span: u32,
    pub row_span: u32,
    pub h_merge: bool,
    pub v_merge: bool,
    pub props: CellProps,
    pub text: Option<TextBody>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub h: i64,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub first_row: bool,
    pub first_col: bool,
    pub last_row: bool,
    pub last_col: bool,
    pub band_row: bool,
    pub band_col: bool,
    /// `a:tableStyleId` GUID text.
    pub style_id: Option<String>,
    /// Column widths (EMU).
    pub cols: Vec<i64>,
    pub rows: Vec<Row>,
}

/// One part of a table style (`a:wholeTbl`, `a:band1H`, `a:firstRow`, ...).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableStylePart {
    pub fill: Option<Fill>,
    pub text_color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub ln_l: Option<Line>,
    pub ln_r: Option<Line>,
    pub ln_t: Option<Line>,
    pub ln_b: Option<Line>,
    pub ln_inside_h: Option<Line>,
    pub ln_inside_v: Option<Line>,
}

/// A style from `ppt/tableStyles.xml`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableStyle {
    pub id: String,
    pub name: String,
    pub whole_tbl: Option<TableStylePart>,
    pub band1_h: Option<TableStylePart>,
    pub band2_h: Option<TableStylePart>,
    pub band1_v: Option<TableStylePart>,
    pub band2_v: Option<TableStylePart>,
    pub first_row: Option<TableStylePart>,
    pub last_row: Option<TableStylePart>,
    pub first_col: Option<TableStylePart>,
    pub last_col: Option<TableStylePart>,
    /// `a:tblBg`: the fill behind the cells.
    pub tbl_bg: Option<Fill>,
    pub se_cell: Option<TableStylePart>,
    pub sw_cell: Option<TableStylePart>,
    pub ne_cell: Option<TableStylePart>,
    pub nw_cell: Option<TableStylePart>,
}
