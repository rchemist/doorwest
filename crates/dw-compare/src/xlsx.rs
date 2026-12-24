//! Spreadsheets: rows are aligned first, so that an inserted row is one inserted row and not
//! a change of every cell below it; columns likewise.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::ooxml::{part, relations, required};
use crate::package::Package;
use crate::units::{clean, Collector};
use crate::xml::Element;
use crate::{diff, Area, ChangeKind, Error, ErrorCode, Place};

const MAX_CELLS: usize = 1_000_000;
/// Text of all cells (bytes). One long shared string or formula may be repeated in every cell,
/// so a small file could otherwise fill the memory.
const MAX_CELL_TEXT: usize = 256 * 1024 * 1024;
const MAX_ROW: usize = 1_048_576;
const MAX_COLUMN: usize = 16_384;
/// Columns are aligned only in sheets this narrow.
const MAX_ALIGNED_COLUMNS: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// The stored or computed value as shown to a person.
    value: String,
    formula: Option<String>,
}

impl Cell {
    fn shown(&self) -> &str {
        match &self.formula {
            Some(formula) => formula,
            None => &self.value,
        }
    }

    /// The same formula with a value missing on one side is the same cell: programs that do
    /// not calculate leave it out.
    fn same(&self, other: &Self) -> bool {
        self.formula == other.formula
            && (self.value == other.value
                || (self.formula.is_some() && (self.value.is_empty() || other.value.is_empty())))
    }
}

/// Column (from 0) to cell.
type Row = BTreeMap<usize, Cell>;

pub struct Sheet {
    name: String,
    /// Row number (from 0) and its non-empty cells.
    rows: Vec<(usize, Row)>,
}

fn column_name(mut column: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (column % 26) as u8);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// `B7` to (row 6, column 1).
fn address(text: &str) -> Option<(usize, usize)> {
    let letters = text.bytes().take_while(u8::is_ascii_uppercase).count();
    if letters == 0 || letters > 3 {
        return None;
    }
    let column = text.as_bytes()[..letters]
        .iter()
        .fold(0, |n, b| n * 26 + (b - b'A') as usize + 1);
    let row: usize = text[letters..].parse().ok()?;
    ((1..=MAX_ROW).contains(&row) && column <= MAX_COLUMN).then(|| (row - 1, column - 1))
}

/// Moves the relative references of a shared formula by `rows` and `columns`.
fn shift(formula: &str, rows: isize, columns: isize) -> String {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut quote = None;
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            i += 1;
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            out.push(c);
            i += 1;
            continue;
        }
        let starts = (c == '$' || c.is_ascii_uppercase()) && (i == 0 || !word(chars[i - 1]));
        if starts {
            let mut k = i;
            let fixed_column = chars[k] == '$';
            k += usize::from(fixed_column);
            let from = k;
            while k < chars.len() && chars[k].is_ascii_uppercase() {
                k += 1;
            }
            let letters: String = chars[from..k].iter().collect();
            let fixed_row = k < chars.len() && chars[k] == '$';
            k += usize::from(fixed_row);
            let digits_from = k;
            while k < chars.len() && chars[k].is_ascii_digit() {
                k += 1;
            }
            let digits: String = chars[digits_from..k].iter().collect();
            let ends = k == chars.len() || !(word(chars[k]) || chars[k] == '(' || chars[k] == '!');
            if let Some((row, column)) = address(&format!("{letters}{digits}")).filter(|_| ends) {
                let moved = |at: usize, by: isize, fixed: bool| {
                    if fixed {
                        at
                    } else {
                        at.saturating_add_signed(by)
                    }
                };
                if fixed_column {
                    out.push('$');
                }
                out.push_str(&column_name(moved(column, columns, fixed_column)));
                if fixed_row {
                    out.push('$');
                }
                out.push_str(&(moved(row, rows, fixed_row) + 1).to_string());
                i = k;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Text of a shared or inline string: plain and rich runs, without phonetic guides.
fn string(element: &Element) -> String {
    let mut out = String::new();
    for child in &element.children {
        match child.name.as_str() {
            "t" => out.push_str(&child.text),
            "r" => out.push_str(&string(child)),
            _ => {}
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Format {
    Plain,
    Date,
    Percent,
}

fn formats(package: &Package, path: Option<&str>) -> Result<Vec<Format>, Error> {
    let Some(styles) = path.map(|p| part(package, p)).transpose()?.flatten() else {
        return Ok(Vec::new());
    };
    let custom: HashMap<&str, &str> = styles
        .child("numFmts")
        .into_iter()
        .flat_map(|n| n.named("numFmt"))
        .filter_map(|n| Some((n.attr("numFmtId")?, n.attr("formatCode")?)))
        .collect();
    let of = |id: &str| match (id.parse::<u32>().unwrap_or(0), custom.get(id)) {
        (_, Some(code)) => {
            // Quoted text and bracketed colors are not date letters.
            let mut bare = String::new();
            let mut until = None;
            for c in code.chars() {
                match (until, c) {
                    (Some(end), c) if c == end => until = None,
                    (Some(_), _) => {}
                    (None, '"') => until = Some('"'),
                    (None, '[') => until = Some(']'),
                    (None, c) => bare.push(c.to_ascii_lowercase()),
                }
            }
            if bare.contains(['y', 'd']) {
                Format::Date
            } else if bare.contains('%') {
                Format::Percent
            } else {
                Format::Plain
            }
        }
        (14..=17 | 22 | 27..=31 | 36 | 50..=58, None) => Format::Date,
        (9 | 10, None) => Format::Percent,
        _ => Format::Plain,
    };
    Ok(styles
        .child("cellXfs")
        .into_iter()
        .flat_map(|x| x.named("xf"))
        .map(|x| of(x.attr("numFmtId").unwrap_or("0")))
        .collect())
}

/// A day number as `yyyy-mm-dd`, with the time of day when there is one.
fn date(serial: f64, from_1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let mut days = serial.floor() as i64;
    let mut seconds = ((serial - serial.floor()) * 86400.0).round() as i64;
    if seconds == 86400 {
        (days, seconds) = (days + 1, 0);
    }
    // Days since 1970-01-01.
    let unix = days - if from_1904 { 24107 } else { 25569 };
    let z = unix + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let mut out = format!("{year:04}-{month:02}-{day:02}");
    if seconds > 0 {
        out += &format!(" {:02}:{:02}", seconds / 3600, seconds / 60 % 60);
    }
    Some(out)
}

fn number(text: &str, format: Format, from_1904: bool) -> String {
    let Ok(value) = text.parse::<f64>() else {
        return text.to_string();
    };
    // 15 significant digits, as spreadsheets show: 0.1+0.2 is 0.3.
    let rounded: f64 = format!("{value:.14e}").parse().unwrap_or(value);
    match format {
        Format::Date => date(rounded, from_1904).unwrap_or_else(|| rounded.to_string()),
        Format::Percent => format!(
            "{}%",
            number(&(rounded * 100.0).to_string(), Format::Plain, false)
        ),
        Format::Plain => rounded.to_string(),
    }
}

pub fn read(package: &Package) -> Result<Vec<Sheet>, Error> {
    let workbook = required(package, "xl/workbook.xml")?;
    let rels = relations(package, "xl/workbook.xml")?;
    let of_kind = |kind: &str| {
        rels.values()
            .find(|(k, _)| k == kind)
            .map(|(_, path)| path.as_str())
    };
    let strings: Vec<String> = match of_kind("sharedStrings") {
        Some(path) => part(package, path)?
            .map(|root| root.named("si").map(string).collect())
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let formats = formats(package, of_kind("styles"))?;
    let from_1904 = workbook
        .child("workbookPr")
        .and_then(|p| p.attr("date1904"))
        .is_some_and(|v| v == "1" || v == "true");

    let mut sheets = Vec::new();
    let mut total = 0usize;
    let mut text = 0usize;
    for sheet in workbook
        .child("sheets")
        .into_iter()
        .flat_map(|s| s.named("sheet"))
    {
        let name = sheet.attr("name").unwrap_or_default().to_string();
        let Some((_, path)) = sheet.attr("r:id").and_then(|id| rels.get(id)) else {
            return Err(Error::broken("a sheet has no part"));
        };
        let root = required(package, path)?;
        let mut shared: HashMap<String, (usize, usize, String)> = HashMap::new();
        let mut rows: BTreeMap<usize, Row> = BTreeMap::new();
        let mut row_at = 0;
        for row in root
            .child("sheetData")
            .into_iter()
            .flat_map(|d| d.named("row"))
        {
            row_at = row
                .attr("r")
                .and_then(|r| r.parse::<usize>().ok())
                .filter(|r| (1..=MAX_ROW).contains(r))
                .map_or(row_at + 1, |r| r);
            let mut column_at = 0;
            for c in row.named("c") {
                let (r, column) = c
                    .attr("r")
                    .and_then(address)
                    .unwrap_or((row_at - 1, column_at));
                column_at = column + 1;
                let kind = c.attr("t").unwrap_or("n");
                let raw = c.child("v").map(|v| v.text.as_str()).unwrap_or_default();
                let value = match kind {
                    "s" => raw
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| strings.get(i).cloned())
                        .unwrap_or_default(),
                    "inlineStr" => c.child("is").map(string).unwrap_or_default(),
                    "b" => if raw == "1" { "TRUE" } else { "FALSE" }.to_string(),
                    "n" if !raw.is_empty() => {
                        let style = c.attr("s").and_then(|s| s.parse::<usize>().ok());
                        let format = style
                            .and_then(|s| formats.get(s).copied())
                            .unwrap_or(Format::Plain);
                        number(raw, format, from_1904)
                    }
                    _ => raw.to_string(),
                };
                let formula = c.child("f").and_then(|f| {
                    let group = f.attr("si").unwrap_or_default();
                    if f.attr("t") == Some("shared") {
                        if f.text.is_empty() {
                            let (from_row, from_column, first) = shared.get(group)?;
                            return Some(shift(
                                first,
                                r as isize - *from_row as isize,
                                column as isize - *from_column as isize,
                            ));
                        }
                        shared.insert(group.to_string(), (r, column, f.text.clone()));
                    }
                    (!f.text.is_empty()).then(|| f.text.clone())
                });
                text += value.len() + formula.as_ref().map_or(0, String::len);
                if text > MAX_CELL_TEXT {
                    return Err(Error::new(ErrorCode::TooLarge, "cell text"));
                }
                let cell = Cell {
                    value: clean(&value),
                    formula: formula.map(|f| format!("={}", clean(&f))),
                };
                if cell.formula.is_some() || !cell.value.is_empty() {
                    total += 1;
                    if total > MAX_CELLS {
                        return Err(Error::new(ErrorCode::TooLarge, "too many cells"));
                    }
                    rows.entry(r).or_default().insert(column, cell);
                }
            }
        }
        sheets.push(Sheet {
            name,
            rows: rows.into_iter().collect(),
        });
    }
    Ok(sheets)
}

fn place(sheet: &str, row: usize, column: usize) -> Place {
    Place {
        area: Area::Sheet,
        sheet: Some(sheet.to_string()),
        cell: Some(format!("{}{}", column_name(column), row + 1)),
        row: Some(row + 1),
        column: Some(column + 1),
        ..Default::default()
    }
}

fn sheet_place(name: &str) -> Place {
    Place {
        area: Area::SheetName,
        sheet: Some(name.to_string()),
        ..Default::default()
    }
}

fn whole_row(sheet: &str, (r, row): &(usize, Row), kind: ChangeKind, out: &mut Collector) {
    for (&column, cell) in row {
        let at = place(sheet, *r, column);
        let side = Some((cell.shown(), &at));
        match kind {
            ChangeKind::Removed => out.push(kind, side, None),
            _ => out.push(kind, None, side),
        }
    }
}

pub fn compare(old: &[Sheet], new: &[Sheet], out: &mut Collector) {
    // Sheets pair by name; of the rest, those at the same position were renamed.
    let mut partner: HashMap<usize, usize> = HashMap::new();
    let mut used = HashSet::new();
    for (j, sheet) in new.iter().enumerate() {
        if let Some(i) = old.iter().position(|s| s.name == sheet.name) {
            if used.insert(i) {
                partner.insert(j, i);
            }
        }
    }
    for j in 0..new.len().min(old.len()) {
        if !partner.contains_key(&j) && used.insert(j) {
            partner.insert(j, j);
        }
    }
    for (j, sheet) in new.iter().enumerate() {
        match partner.get(&j) {
            Some(&i) => {
                let before = &old[i];
                if before.name != sheet.name {
                    out.push(
                        ChangeKind::Changed,
                        Some((&before.name, &sheet_place(&before.name))),
                        Some((&sheet.name, &sheet_place(&sheet.name))),
                    );
                }
                grid(before, sheet, out);
            }
            None => {
                out.push(
                    ChangeKind::Added,
                    None,
                    Some((&sheet.name, &sheet_place(&sheet.name))),
                );
                for row in &sheet.rows {
                    whole_row(&sheet.name, row, ChangeKind::Added, out);
                }
            }
        }
    }
    for (i, sheet) in old.iter().enumerate() {
        if !used.contains(&i) {
            out.push(
                ChangeKind::Removed,
                Some((&sheet.name, &sheet_place(&sheet.name))),
                None,
            );
            for row in &sheet.rows {
                whole_row(&sheet.name, row, ChangeKind::Removed, out);
            }
        }
    }
}

/// The new column of each old column.
fn columns(old: &Sheet, new: &Sheet) -> HashMap<usize, usize> {
    let collect = |sheet: &Sheet| {
        let mut columns: BTreeMap<usize, HashSet<String>> = BTreeMap::new();
        for (_, row) in &sheet.rows {
            for (&column, cell) in row {
                columns
                    .entry(column)
                    .or_default()
                    .insert(cell.shown().to_string());
            }
        }
        columns
    };
    let (a, b) = (collect(old), collect(new));
    if a.len() > MAX_ALIGNED_COLUMNS || b.len() > MAX_ALIGNED_COLUMNS {
        return a.keys().map(|&c| (c, c)).collect();
    }
    let a: Vec<_> = a.into_iter().collect();
    let b: Vec<_> = b.into_iter().collect();
    let mut scores = vec![None; a.len() * b.len()];
    for (x, (i, left)) in a.iter().enumerate() {
        for (y, (j, right)) in b.iter().enumerate() {
            let shared = left.intersection(right).count();
            let alike = shared as f32 / (left.len() + right.len() - shared) as f32;
            // Staying in place wins ties and columns whose every value changed.
            let here = i == j;
            if alike > 0.3 || here {
                scores[x * b.len() + y] = Some(alike + if here { 0.1 } else { 0.0 });
            }
        }
    }
    diff::pairs(a.len(), b.len(), |x, y| scores[x * b.len() + y])
        .into_iter()
        .map(|(x, y)| (a[x].0, b[y].0))
        .collect()
}

fn grid(old: &Sheet, new: &Sheet, out: &mut Collector) {
    let columns = columns(old, new);
    let kept: HashSet<usize> = columns.values().copied().collect();
    // Old rows in the new column numbering; cells of removed columns are set aside.
    let mapped: Vec<Row> = old
        .rows
        .iter()
        .map(|(_, row)| {
            row.iter()
                .filter_map(|(c, cell)| Some((*columns.get(c)?, cell.clone())))
                .collect()
        })
        .collect();
    let mut ids: HashMap<String, u32> = HashMap::new();
    let mut key = |row: &Row| {
        let text: String = row
            .iter()
            .map(|(c, cell)| format!("{c}\u{1}{}\u{2}", cell.shown()))
            .collect();
        let next = ids.len() as u32;
        *ids.entry(text).or_insert(next)
    };
    let a: Vec<u32> = mapped.iter().map(&mut key).collect();
    // Cells of added columns do not keep two rows from matching.
    let b: Vec<u32> = new
        .rows
        .iter()
        .map(|(_, row)| {
            let shared: Row = row
                .iter()
                .filter(|(c, _)| kept.contains(c))
                .map(|(c, cell)| (*c, cell.clone()))
                .collect();
            key(&shared)
        })
        .collect();

    let mut matched = diff::matches(&a, &b);
    // A row removed in one place and added unchanged in another has moved.
    let mut removed: HashSet<usize> = (0..a.len()).collect();
    let mut added: HashSet<usize> = (0..b.len()).collect();
    for (i, j) in &matched {
        removed.remove(i);
        added.remove(j);
    }
    let mut gone: HashMap<u32, Vec<usize>> = HashMap::new();
    for i in (0..a.len()).rev() {
        // A single cell is too common a row to follow.
        if removed.contains(&i) && mapped[i].len() > 1 {
            gone.entry(a[i]).or_default().push(i);
        }
    }
    let (mut left, mut came) = (HashSet::new(), HashSet::new());
    for (j, id) in b.iter().enumerate() {
        if !added.contains(&j) {
            continue;
        }
        if let Some(i) = gone.get_mut(id).and_then(Vec::pop) {
            left.insert(i);
            came.insert(j);
            moved_row(old, i, new, j, out);
        }
    }
    matched.push((a.len(), b.len()));
    let (mut i0, mut j0) = (0, 0);
    for (i1, j1) in matched {
        // Rows of a gap pair when they share cells, or stand alone.
        let gap_old: Vec<usize> = (i0..i1).filter(|i| !left.contains(i)).collect();
        let gap_new: Vec<usize> = (j0..j1).filter(|j| !came.contains(j)).collect();
        let lone = gap_old.len() == 1 && gap_new.len() == 1;
        let paired = diff::pairs(gap_old.len(), gap_new.len(), |x, y| {
            let (before, (r, after)) = (&mapped[gap_old[x]], &new.rows[gap_new[y]]);
            let shared = before
                .iter()
                .filter(|(c, cell)| after.get(c).is_some_and(|o| o.shown() == cell.shown()))
                .count();
            let alike = shared as f32 / before.len().max(after.len()).max(1) as f32;
            let here = old.rows[gap_old[x]].0 == *r;
            (lone || here || alike >= 0.3).then_some(alike + if here { 0.1 } else { 0.01 })
        });
        let (mut x, mut y) = (0, 0);
        let end = (gap_old.len(), gap_new.len());
        for &(px, py) in paired.iter().chain([end].iter()) {
            for &i in &gap_old[x..px] {
                whole_row(&old.name, &old.rows[i], ChangeKind::Removed, out);
            }
            for &j in &gap_new[y..py] {
                whole_row(&new.name, &new.rows[j], ChangeKind::Added, out);
            }
            if px < end.0 && py < end.1 {
                row(old, gap_old[px], new, gap_new[py], &columns, out);
            }
            (x, y) = (px + 1, py + 1);
        }
        // The matched row itself may differ in cached values only.
        if i1 < a.len() && j1 < b.len() {
            row(old, i1, new, j1, &columns, out);
        }
        (i0, j0) = (i1 + 1, j1 + 1);
    }
}

/// One change for the whole row, its cells separated by tabs.
fn moved_row(old: &Sheet, i: usize, new: &Sheet, j: usize, out: &mut Collector) {
    let of = |sheet: &Sheet, at: usize| {
        let (r, row) = &sheet.rows[at];
        let text: Vec<&str> = row.values().map(Cell::shown).collect();
        let column = row.keys().next().copied().unwrap_or(0);
        (text.join("\t"), place(&sheet.name, *r, column))
    };
    let (a, b) = (of(old, i), of(new, j));
    out.push(ChangeKind::Moved, Some((&a.0, &a.1)), Some((&b.0, &b.1)));
}

fn row(
    old: &Sheet,
    i: usize,
    new: &Sheet,
    j: usize,
    columns: &HashMap<usize, usize>,
    out: &mut Collector,
) {
    let ((old_row, before), (new_row, after)) = (&old.rows[i], &new.rows[j]);
    let mut seen = HashSet::new();
    for (&c, cell) in before {
        let was = place(&old.name, *old_row, c);
        let now = columns.get(&c).and_then(|n| {
            seen.insert(*n);
            Some((*n, after.get(n)?))
        });
        match now {
            Some((n, other)) if !cell.same(other) => {
                let at = place(&new.name, *new_row, n);
                // With an unchanged formula the difference is in what it computes.
                let (a, b) = if cell.formula.is_some() && cell.formula == other.formula {
                    (cell.value.as_str(), other.value.as_str())
                } else {
                    (cell.shown(), other.shown())
                };
                out.push(ChangeKind::Changed, Some((a, &was)), Some((b, &at)));
            }
            Some(_) => {}
            None => out.push(ChangeKind::Removed, Some((cell.shown(), &was)), None),
        }
    }
    for (&c, cell) in after {
        if !seen.contains(&c) {
            let at = place(&new.name, *new_row, c);
            out.push(ChangeKind::Added, None, Some((cell.shown(), &at)));
        }
    }
}
