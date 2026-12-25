//! Tables: grid, merged cells, borders, shading and nested tables.

use super::para::Story;
use super::props::{border, shading, twips};
use super::{Part, Writer};
use rhwp::model::shape::{CaptionDirection, HorzAlign};
use rhwp::model::table::{Cell, Table, VerticalAlign};

/// Widths of the grid columns, solved from the cells.
fn column_widths(table: &Table, columns: usize) -> Vec<i64> {
    let mut widths = vec![0i64; columns];
    let mut spans: Vec<(usize, usize, i64)> = table
        .cells
        .iter()
        .map(|c| {
            (
                usize::from(c.col),
                usize::from(c.col_span.max(1)),
                i64::from(c.width),
            )
        })
        .filter(|&(col, span, _)| col + span <= columns)
        .collect();
    spans.sort_by_key(|&(_, span, _)| span);
    for &(col, span, width) in &spans {
        let unknown: Vec<usize> = (col..col + span).filter(|&c| widths[c] == 0).collect();
        if unknown.is_empty() {
            continue;
        }
        let known: i64 = widths[col..col + span].iter().sum();
        let share = (width - known).max(0) / unknown.len() as i64;
        for c in unknown {
            widths[c] = share;
        }
    }
    let total = i64::from(table.common.width);
    let known: i64 = widths.iter().sum();
    let empty = widths.iter().filter(|&&w| w == 0).count() as i64;
    if empty > 0 {
        let share = ((total - known) / empty).max(500);
        for width in widths.iter_mut().filter(|w| **w == 0) {
            *width = share;
        }
    }
    widths
}

impl Writer<'_> {
    pub(super) fn table(&mut self, table: &Table, part: &mut Part) -> String {
        let rows = usize::from(table.row_count);
        let columns = usize::from(table.col_count);
        if rows == 0 || columns == 0 || rows.saturating_mul(columns) > 1_000_000 {
            self.report
                .add("table.invalid", "table with an unusable grid dropped");
            return String::new();
        }
        if !table.common.treat_as_char {
            self.report
                .add("table.floating", "floating table placed in the text flow");
        }
        if !table.zones.is_empty() {
            self.report
                .add("table.zone", "cell-zone decoration not carried over");
        }
        // Which cell covers each grid position.
        let mut owner: Vec<Option<usize>> = vec![None; rows * columns];
        for (index, cell) in table.cells.iter().enumerate() {
            let (r0, c0) = (usize::from(cell.row), usize::from(cell.col));
            let r1 = (r0 + usize::from(cell.row_span.max(1))).min(rows);
            let c1 = (c0 + usize::from(cell.col_span.max(1))).min(columns);
            for r in r0..r1 {
                for c in c0..c1 {
                    owner[r * columns + c] = Some(index);
                }
            }
        }
        // A cell is written where its own anchor shows; one outside the grid or under
        // another cell never is.
        for (index, cell) in table.cells.iter().enumerate() {
            let (r, c) = (usize::from(cell.row), usize::from(cell.col));
            let shown = r < rows && c < columns && owner[r * columns + c] == Some(index);
            let content = cell
                .paragraphs
                .iter()
                .any(|p| !p.text.trim().is_empty() || !p.controls.is_empty());
            if !shown && content {
                self.report
                    .add("table.cellDropped", "cell outside or under the table grid");
            }
        }
        let widths = column_widths(table, columns);

        let mut out = String::from("<w:tbl><w:tblPr>");
        let total: i64 = widths.iter().sum();
        out.push_str(&format!(
            "<w:tblW w:w=\"{}\" w:type=\"dxa\"/>",
            twips(total)
        ));
        match table.common.horz_align {
            HorzAlign::Center => out.push_str("<w:jc w:val=\"center\"/>"),
            HorzAlign::Right => out.push_str("<w:jc w:val=\"right\"/>"),
            _ => {}
        }
        if table.cell_spacing > 0 {
            out.push_str(&format!(
                "<w:tblCellSpacing w:w=\"{}\" w:type=\"dxa\"/>",
                twips(i64::from(table.cell_spacing) / 2)
            ));
        }
        out.push_str("<w:tblLayout w:type=\"fixed\"/><w:tblCellMar>");
        for (side, value) in [
            ("top", table.padding.top),
            ("left", table.padding.left),
            ("bottom", table.padding.bottom),
            ("right", table.padding.right),
        ] {
            out.push_str(&format!(
                "<w:{side} w:w=\"{}\" w:type=\"dxa\"/>",
                twips(i64::from(value)).max(0)
            ));
        }
        out.push_str("</w:tblCellMar></w:tblPr><w:tblGrid>");
        for &width in &widths {
            out.push_str(&format!("<w:gridCol w:w=\"{}\"/>", twips(width).max(1)));
        }
        out.push_str("</w:tblGrid>");

        for r in 0..rows {
            let height = table
                .cells
                .iter()
                .filter(|c| usize::from(c.row) == r && c.row_span <= 1)
                .map(|c| i64::from(c.height))
                .max()
                .unwrap_or(0);
            let header = table.repeat_header
                && table
                    .cells
                    .iter()
                    .any(|c| usize::from(c.row) == r && (c.is_header || r == 0));
            out.push_str("<w:tr><w:trPr>");
            if height > 0 {
                out.push_str(&format!(
                    "<w:trHeight w:val=\"{}\" w:hRule=\"atLeast\"/>",
                    twips(height)
                ));
            }
            if header {
                out.push_str("<w:tblHeader/>");
            }
            out.push_str("</w:trPr>");
            let mut c = 0;
            while c < columns {
                let Some(index) = owner[r * columns + c] else {
                    out.push_str(&format!(
                        "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr><w:p/></w:tc>",
                        twips(widths[c])
                    ));
                    c += 1;
                    continue;
                };
                let cell = &table.cells[index];
                let span = (usize::from(cell.col) + usize::from(cell.col_span.max(1)))
                    .min(columns)
                    .saturating_sub(c)
                    .max(1);
                let width: i64 = widths[c..c + span].iter().sum();
                let continues = usize::from(cell.row) != r;
                out.push_str("<w:tc>");
                out.push_str(&self.cell_properties(table, cell, width, span, continues));
                if continues {
                    out.push_str("<w:p/>");
                } else {
                    let content = self.story(&cell.paragraphs, Story::Cell, part, None);
                    out.push_str(&content);
                }
                out.push_str("</w:tc>");
                c += span;
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");

        match &table.caption {
            Some(caption) => {
                let text = self.story(&caption.paragraphs, Story::Cell, part, None);
                match caption.direction {
                    CaptionDirection::Top => text + &out,
                    CaptionDirection::Bottom => out + &text,
                    _ => {
                        self.report
                            .add("caption.side", "side caption moved below its object");
                        out + &text
                    }
                }
            }
            None => out,
        }
    }

    fn cell_properties(
        &mut self,
        table: &Table,
        cell: &Cell,
        width: i64,
        span: usize,
        continues: bool,
    ) -> String {
        let mut out = format!("<w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>", twips(width));
        if span > 1 {
            out.push_str(&format!("<w:gridSpan w:val=\"{span}\"/>"));
        }
        if cell.row_span > 1 {
            out.push_str(if continues {
                "<w:vMerge/>"
            } else {
                "<w:vMerge w:val=\"restart\"/>"
            });
        }
        let id = if cell.border_fill_id != 0 {
            cell.border_fill_id
        } else {
            table.border_fill_id
        };
        if let Some(fill) = self.border_fill(id).cloned() {
            out.push_str("<w:tcBorders>");
            out.push_str(&border("top", &fill.borders[2], 0));
            out.push_str(&border("left", &fill.borders[0], 0));
            out.push_str(&border("bottom", &fill.borders[3], 0));
            out.push_str(&border("right", &fill.borders[1], 0));
            // Diagonals: attribute bits 5..7 are the backslash, 2..4 the slash.
            let line = rhwp::model::style::BorderLine {
                line_type: rhwp::model::style::BorderLineType::Solid,
                width: fill.diagonal.width,
                color: fill.diagonal.color,
            };
            if (fill.attr >> 5) & 7 != 0 {
                out.push_str(&border("tl2br", &line, 0));
            }
            if (fill.attr >> 2) & 7 != 0 {
                out.push_str(&border("tr2bl", &line, 0));
            }
            out.push_str("</w:tcBorders>");
        }
        if let Some(value) = self.fill_color(id) {
            out.push_str(&shading(&value));
        }
        if cell.apply_inner_margin {
            out.push_str("<w:tcMar>");
            for (side, value) in [
                ("top", cell.padding.top),
                ("left", cell.padding.left),
                ("bottom", cell.padding.bottom),
                ("right", cell.padding.right),
            ] {
                out.push_str(&format!(
                    "<w:{side} w:w=\"{}\" w:type=\"dxa\"/>",
                    twips(i64::from(value)).max(0)
                ));
            }
            out.push_str("</w:tcMar>");
        }
        if cell.text_direction != 0 {
            out.push_str("<w:textDirection w:val=\"tbRl\"/>");
        }
        match cell.vertical_align {
            VerticalAlign::Center => out.push_str("<w:vAlign w:val=\"center\"/>"),
            VerticalAlign::Bottom => out.push_str("<w:vAlign w:val=\"bottom\"/>"),
            VerticalAlign::Top => {}
        }
        out.push_str("</w:tcPr>");
        out
    }
}
