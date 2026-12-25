//! 에이전트가 읽을 문서 모형. 엔진이 낸 평평한 ODF(fodt·fods·fodp)에서 글·표·칸·슬라이드를 뽑는다.
//! LibreOffice는 이름 공간 접두사를 늘 같게 적으므로 접두사를 붙인 이름으로 고른다.

use quick_xml::events::Event;
use quick_xml::Reader;

/// XML 요소 하나(글 조각은 이름 없는 마디).
#[derive(Debug, Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn find(&self, name: &str) -> Option<&Node> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(name))
    }

    fn child<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }
}

fn unescape(raw: &str) -> String {
    quick_xml::escape::unescape(raw)
        .map(|s| s.into_owned())
        .unwrap_or_else(|_| raw.to_string())
}

fn tree(xml: &[u8]) -> Option<Node> {
    let xml = std::str::from_utf8(xml).ok()?;
    let mut reader = Reader::from_str(xml);
    let mut stack = vec![Node::default()];
    let element = |e: &quick_xml::events::BytesStart| Node {
        name: e.name().as_ref().to_string(),
        attrs: e
            .attributes()
            .flatten()
            .map(|a| (a.key.as_ref().to_string(), unescape(&a.value)))
            .collect(),
        ..Node::default()
    };
    let push_text = |stack: &mut Vec<Node>, text: String| {
        if let Some(top) = stack.last_mut() {
            top.children.push(Node {
                text,
                ..Node::default()
            });
        }
    };
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => stack.push(element(&e)),
            Event::Empty(e) => {
                let node = element(&e);
                stack.last_mut()?.children.push(node);
            }
            Event::End(_) => {
                let node = stack.pop()?;
                stack.last_mut()?.children.push(node);
            }
            Event::Text(e) => push_text(&mut stack, e.to_string()),
            Event::GeneralRef(e) => {
                let name: &str = &e;
                push_text(&mut stack, unescape(&format!("&{name};")));
            }
            Event::CData(e) => push_text(&mut stack, e.to_string()),
            Event::Eof => break,
            _ => {}
        }
    }
    stack.pop()
}

/// 문단 글. 자동 줄바꿈·탭·공백 요소를 글자로 옮기고 주석·각주 본문과 그림 데이터는 뺀다.
fn inline_text(node: &Node, out: &mut String) {
    for child in &node.children {
        match child.name.as_str() {
            "" => out.push_str(&child.text),
            "text:s" => {
                let n = child
                    .attr("text:c")
                    .and_then(|c| c.parse().ok())
                    .unwrap_or(1);
                out.extend(std::iter::repeat_n(' ', n));
            }
            "text:tab" => out.push('\t'),
            "text:line-break" => out.push('\n'),
            "office:annotation" | "text:note" | "office:binary-data" => {}
            _ => inline_text(child, out),
        }
    }
}

fn text_of(node: &Node) -> String {
    let mut out = String::new();
    inline_text(node, &mut out);
    out
}

/// 요소 안의 문단들(목록·구역 안쪽까지)을 줄로.
fn paragraphs_of(node: &Node, out: &mut Vec<String>) {
    for child in &node.children {
        match child.name.as_str() {
            "text:p" | "text:h" => out.push(text_of(child)),
            _ => paragraphs_of(child, out),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockKind {
    Paragraph,
    Heading(u32),
    ListItem,
    /// 표 안의 문단. `table`은 문서 안 표 번호(0부터).
    Cell {
        table: usize,
        row: usize,
        column: usize,
    },
}

/// 글 문서의 문단 하나.
#[derive(Debug, Clone)]
pub struct Block {
    pub kind: BlockKind,
    pub text: String,
    /// 1부터. 저장 때 남는 쪽 나눔 표시로 센 것이라 어림이다.
    pub page: u32,
    /// 문단 스타일 이름("Heading_20_1", "Text_20_body" …). 자동 스타일은 부모 이름.
    pub style: String,
}

struct TextWalk<'a> {
    styles: std::collections::HashMap<&'a str, &'a str>,
    breaks: std::collections::HashSet<&'a str>,
    blocks: Vec<Block>,
    page: u32,
    tables: usize,
}

impl<'a> TextWalk<'a> {
    fn paragraph(&mut self, node: &'a Node, kind: BlockKind) {
        let own = node.attr("text:style-name").unwrap_or_default();
        if self.breaks.contains(own) || node.find("text:soft-page-break").is_some() {
            // 문서 첫머리의 나눔은 쪽을 넘기지 않는다.
            if !self.blocks.is_empty() {
                self.page += 1;
            }
        }
        let style = self.styles.get(own).copied().unwrap_or(own);
        self.blocks.push(Block {
            kind,
            text: text_of(node),
            page: self.page,
            style: style.to_string(),
        });
    }

    fn walk(&mut self, node: &'a Node, in_list: bool) {
        for child in &node.children {
            match child.name.as_str() {
                "text:h" => {
                    let level = child
                        .attr("text:outline-level")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1);
                    self.paragraph(child, BlockKind::Heading(level));
                }
                "text:p" if in_list => self.paragraph(child, BlockKind::ListItem),
                "text:p" => self.paragraph(child, BlockKind::Paragraph),
                "text:soft-page-break" => self.page += 1,
                "text:list" => self.walk(child, true),
                "table:table" => self.table(child),
                "text:sequence-decls" | "office:forms" | "text:tracked-changes" => {}
                _ => self.walk(child, in_list),
            }
        }
    }

    fn table(&mut self, node: &'a Node) {
        let table = self.tables;
        self.tables += 1;
        let mut rows = Vec::new();
        collect_rows(node, &mut rows);
        for (row, cells) in rows.iter().enumerate() {
            let mut column = 0usize;
            for cell in &cells.children {
                if cell.name != "table:table-cell" && cell.name != "table:covered-table-cell" {
                    continue;
                }
                let mut lines = Vec::new();
                paragraphs_of(cell, &mut lines);
                if cell.name == "table:table-cell" {
                    self.blocks.push(Block {
                        kind: BlockKind::Cell { table, row, column },
                        text: lines.join("\n"),
                        page: self.page,
                        style: String::new(),
                    });
                }
                column += 1;
            }
        }
    }
}

fn collect_rows<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    for child in &node.children {
        match child.name.as_str() {
            "table:table-row" => out.push(child),
            "table:table-header-rows" | "table:table-row-group" | "table:table-rows" => {
                collect_rows(child, out)
            }
            _ => {}
        }
    }
}

pub fn text_blocks(xml: &[u8]) -> Option<Vec<Block>> {
    let root = tree(xml)?;
    let mut styles = std::collections::HashMap::new();
    let mut breaks = std::collections::HashSet::new();
    if let Some(auto) = root.find("office:automatic-styles") {
        for style in auto.child("style:style") {
            let Some(name) = style.attr("style:name") else {
                continue;
            };
            if let Some(parent) = style.attr("style:parent-style-name") {
                styles.insert(name, parent);
            }
            if style
                .find("style:paragraph-properties")
                .is_some_and(|p| p.attr("fo:break-before") == Some("page"))
            {
                breaks.insert(name);
            }
        }
    }
    let body = root.find("office:text")?;
    let mut walk = TextWalk {
        styles,
        breaks,
        blocks: Vec::new(),
        page: 1,
        tables: 0,
    };
    walk.walk(body, false);
    Some(walk.blocks)
}

/// 값이 있는 칸 하나(0부터).
#[derive(Debug, Clone)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub text: String,
    /// "=SUM(A2:A3)" 꼴.
    pub formula: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Sheet {
    pub name: String,
    pub cells: Vec<Cell>,
    /// 열 너비·행 높이(twip), 값이 있는 곳까지.
    pub widths: Vec<i64>,
    pub heights: Vec<i64>,
    /// 값이 있는 칸이 읽는 상한을 넘어 `cells`에 다 담기지 않았다.
    pub truncated: bool,
}

impl Sheet {
    /// 값이 있는 마지막 행·열의 다음(비었으면 0, 0).
    pub fn extent(&self) -> (usize, usize) {
        self.cells.iter().fold((0, 0), |(r, c), cell| {
            (r.max(cell.row + 1), c.max(cell.column + 1))
        })
    }
}

/// "2.258cm"·"0.889in" → twip.
pub fn length_twips(text: &str) -> Option<i64> {
    let split = text.find(|c: char| c.is_ascii_alphabetic())?;
    let value: f64 = text[..split].parse().ok()?;
    let per = match &text[split..] {
        "cm" => 1440.0 / 2.54,
        "mm" => 144.0 / 2.54,
        "in" => 1440.0,
        "pt" => 20.0,
        _ => return None,
    };
    Some((value * per).round() as i64)
}

/// ODF 수식("of:=SUM([.A2:.A3])")을 화면에서 치는 꼴로.
fn plain_formula(text: &str) -> String {
    let body = text.split_once(":=").map_or(text, |(_, b)| b);
    let body = body.strip_prefix('=').unwrap_or(body);
    let mut out = String::from("=");
    let mut reference = false;
    let mut quoted = false;
    let mut previous = '\0';
    for c in body.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' if !quoted => {
                reference = true;
                previous = c;
                continue;
            }
            ']' if !quoted => {
                reference = false;
                continue;
            }
            // "[.A2:.A3]"의 앞 점, "[$S.A1]"의 $는 버린다.
            '.' if reference && (previous == '[' || previous == ':') => continue,
            '$' if reference && previous == '[' => continue,
            _ => {}
        }
        previous = c;
        out.push(c);
    }
    out
}

fn repeat(node: &Node, attribute: &str) -> usize {
    node.attr(attribute)
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
}

/// 반복 표시(빈 칸 1024열 등)를 펼치는 상한.
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 1_024;

pub fn sheets(xml: &[u8]) -> Option<Vec<Sheet>> {
    let root = tree(xml)?;
    let mut sizes = std::collections::HashMap::new();
    if let Some(auto) = root.find("office:automatic-styles") {
        for style in auto.child("style:style") {
            let size = style
                .find("style:table-column-properties")
                .and_then(|p| p.attr("style:column-width"))
                .or_else(|| {
                    style
                        .find("style:table-row-properties")
                        .and_then(|p| p.attr("style:row-height"))
                });
            if let (Some(name), Some(size)) =
                (style.attr("style:name"), size.and_then(length_twips))
            {
                sizes.insert(name, size);
            }
        }
    }
    let size = |node: &Node, default: i64| {
        node.attr("table:style-name")
            .and_then(|n| sizes.get(n).copied())
            .unwrap_or(default)
    };
    let body = root.find("office:spreadsheet")?;
    let mut out = Vec::new();
    for table in body.child("table:table") {
        let mut widths = Vec::new();
        collect_columns(table, &mut |column| {
            let n = repeat(column, "table:number-columns-repeated");
            let room = MAX_COLUMNS.saturating_sub(widths.len());
            widths.extend(std::iter::repeat_n(size(column, 1280), n.min(room)));
        });
        let mut rows = Vec::new();
        collect_rows(table, &mut rows);
        let mut cells = Vec::new();
        let mut heights = Vec::new();
        let mut truncated = false;
        let mut row = 0;
        for node in rows {
            let times = repeat(node, "table:number-rows-repeated");
            let mut line = Vec::new();
            let mut column = 0usize;
            for cell in &node.children {
                if cell.name != "table:table-cell" && cell.name != "table:covered-table-cell" {
                    continue;
                }
                let n = repeat(cell, "table:number-columns-repeated");
                let mut lines = Vec::new();
                paragraphs_of(cell, &mut lines);
                let text = lines.join("\n");
                let formula = cell.attr("table:formula").map(plain_formula);
                if !text.is_empty() || formula.is_some() {
                    truncated |= column.saturating_add(n) > MAX_COLUMNS;
                    for i in 0..n.min(MAX_COLUMNS.saturating_sub(column)) {
                        line.push((column + i, text.clone(), formula.clone()));
                    }
                }
                column += n;
            }
            // 빈 행의 큰 반복은 자리만 센다.
            let written = if line.is_empty() {
                0
            } else {
                times.min(MAX_ROWS.saturating_sub(row))
            };
            truncated |= !line.is_empty() && written < times;
            for i in 0..written {
                for (column, text, formula) in &line {
                    cells.push(Cell {
                        row: row + i,
                        column: *column,
                        text: text.clone(),
                        formula: formula.clone(),
                    });
                }
            }
            let room = 2_000usize.saturating_sub(heights.len());
            heights.extend(std::iter::repeat_n(size(node, 256), times.min(room)));
            row = row.saturating_add(times);
        }
        let mut sheet = Sheet {
            name: table.attr("table:name").unwrap_or_default().to_string(),
            cells,
            widths,
            heights,
            truncated,
        };
        let (rows, columns) = sheet.extent();
        sheet.widths.resize(columns, 1280);
        sheet.heights.resize(rows.min(2_000), 256);
        out.push(sheet);
    }
    Some(out)
}

/// 시트 하나의 표시값을 CSV로. BOM 있는 UTF-8(BOM이 없으면 엑셀이 한글을 깨뜨린다), 줄 끝은
/// CRLF. 다 읽지 못한 시트는 잘린 파일을 내는 대신 None.
pub fn csv(sheet: &Sheet) -> Option<Vec<u8>> {
    if sheet.truncated {
        return None;
    }
    let filled = || sheet.cells.iter().filter(|c| !c.text.is_empty());
    let width = filled().map(|c| c.column + 1).max().unwrap_or(0);
    let mut out = String::from('\u{feff}');
    let (mut row, mut column) = (0, 0);
    // cells는 행·열 차례다. 마지막 행까지 모든 행의 칸 수를 같게 낸다.
    for cell in filled() {
        while (row, column) < (cell.row, cell.column) {
            column += 1;
            if column < width {
                out.push(',');
            } else {
                out.push_str("\r\n");
                (row, column) = (row + 1, 0);
            }
        }
        if cell.text.contains([',', '"', '\n', '\r']) {
            out.push('"');
            out.push_str(&cell.text.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(&cell.text);
        }
    }
    if width > 0 {
        out.extend(std::iter::repeat_n(',', width - 1 - column));
        out.push_str("\r\n");
    }
    Some(out.into_bytes())
}

fn collect_columns<'a>(node: &'a Node, each: &mut impl FnMut(&'a Node)) {
    for child in &node.children {
        match child.name.as_str() {
            "table:table-column" => each(child),
            "table:table-columns" | "table:table-column-group" | "table:table-header-columns" => {
                collect_columns(child, each)
            }
            _ => {}
        }
    }
}

/// 슬라이드의 글 상자 하나.
#[derive(Debug, Clone)]
pub struct Frame {
    /// "title" | "outline" | "subtitle" | "" (그 밖의 글 상자)
    pub class: String,
    /// 장의 개체 가운데 몇 번째인지(0부터). Tab 키가 이 순서로 고른다.
    pub order: usize,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Slide {
    pub frames: Vec<Frame>,
    /// 그림·도형까지 센 개체 수.
    pub objects: usize,
}

impl Slide {
    pub fn title(&self) -> Option<&Frame> {
        self.frames.iter().find(|f| f.class == "title")
    }

    pub fn body(&self) -> Option<&Frame> {
        self.frames
            .iter()
            .find(|f| f.class == "outline" || f.class == "subtitle")
    }

    /// 개체가 제목·본문 자리뿐인가.
    pub fn plain(&self) -> bool {
        let own = |f: &&Frame| matches!(f.class.as_str(), "title" | "outline" | "subtitle");
        !self.frames.is_empty() && self.frames.iter().filter(own).count() == self.objects
    }

    pub fn is_empty(&self) -> bool {
        self.frames
            .iter()
            .all(|f| f.lines.iter().all(String::is_empty))
    }
}

pub fn slides(xml: &[u8]) -> Option<Vec<Slide>> {
    let root = tree(xml)?;
    let body = root.find("office:presentation")?;
    let slide = |page: &Node| {
        let mut slide = Slide::default();
        let objects = page.children.iter().filter(|c| c.name.starts_with("draw:"));
        for (order, node) in objects.enumerate() {
            slide.objects += 1;
            let mut lines = Vec::new();
            paragraphs_of(node, &mut lines);
            let text_box = node.name == "draw:frame"
                && (node.find("draw:text-box").is_some() || node.find("table:table").is_some());
            if !text_box && lines.iter().all(String::is_empty) {
                continue;
            }
            slide.frames.push(Frame {
                class: node
                    .attr("presentation:class")
                    .unwrap_or_default()
                    .to_string(),
                order,
                lines,
            });
        }
        slide
    };
    Some(body.child("draw:page").map(slide).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_pads_rows_quotes_and_refuses_a_cut_sheet() {
        let cell = |row, column, text: &str| Cell {
            row,
            column,
            text: text.into(),
            formula: None,
        };
        let mut sheet = Sheet {
            name: "s".into(),
            cells: vec![cell(0, 1, "a,b"), cell(2, 0, "말 \"q\""), cell(2, 2, "")],
            widths: Vec::new(),
            heights: Vec::new(),
            truncated: false,
        };
        let text = String::from_utf8(csv(&sheet).unwrap()).unwrap();
        assert_eq!(text, "\u{feff},\"a,b\"\r\n,\r\n\"말 \"\"q\"\"\",\r\n");
        sheet.truncated = true;
        assert_eq!(csv(&sheet), None);
    }

    #[test]
    fn an_inline_picture_is_not_read_as_text() {
        let xml = br#"<office:document><office:body><office:text><text:p>a<draw:frame><draw:image><office:binary-data>iVBORw0KGgo=</office:binary-data></draw:image></draw:frame>b</text:p><text:p><draw:frame><draw:text-box><text:p>box</text:p></draw:text-box></draw:frame></text:p></office:text></office:body></office:document>"#;
        let blocks = text_blocks(xml).unwrap();
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["ab", "box"]);
    }

    #[test]
    fn formulas_and_lengths() {
        assert_eq!(plain_formula("of:=SUM([.A2:.A3])"), "=SUM(A2:A3)");
        assert_eq!(plain_formula("of:=[$Sheet2.B1]*2.5"), "=Sheet2.B1*2.5");
        assert_eq!(
            plain_formula(r#"of:=IF([.A1]>0;"[.x]";"")"#),
            r#"=IF(A1>0;"[.x]";"")"#
        );
        assert_eq!(length_twips("2.54cm"), Some(1440));
        assert_eq!(length_twips("1in"), Some(1440));
        assert_eq!(length_twips("auto"), None);
    }

    #[test]
    fn text_blocks_keep_order_levels_and_cells() {
        let xml = br#"<office:document><office:automatic-styles><style:style style:name="P1" style:parent-style-name="Heading_20_1"/></office:automatic-styles><office:body><office:text><text:h text:style-name="P1" text:outline-level="1">T &amp; U</text:h><text:p>a<text:s text:c="2"/>b</text:p><text:list><text:list-item><text:p>x</text:p></text:list-item></text:list><table:table><table:table-row><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table><text:p><text:soft-page-break/>next</text:p></office:text></office:body></office:document>"#;
        let blocks = text_blocks(xml).unwrap();
        let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["T & U", "a  b", "x", "c", "next"]);
        assert_eq!(blocks[0].kind, BlockKind::Heading(1));
        assert_eq!(blocks[0].style, "Heading_20_1");
        assert_eq!(blocks[2].kind, BlockKind::ListItem);
        assert_eq!(blocks[4].page, 2);
    }
}
