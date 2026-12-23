//! Office 문서의 에이전트 도구(MCP `doc_*`). 도구 이름·입력 모양은 HWP의 studio 도구와 같고,
//! 읽기는 평평한 ODF 내보내기(`odf`)에서, 쓰기는 화면과 같은 `.uno:` 명령·붙이기로 한다.
//! 결과 글은 모델이 읽는 영어다. 한 쓰기가 남긴 undo 단계 수를 함께 돌려줘 변경 카드가 되돌린다.

use serde::Serialize;
use serde_json::{json, Value};

use super::odf::{self, Block, BlockKind, Sheet, Slide};
use super::office::{LokError, LokResult, Office};

/// 한 번에 돌려주는 글 상한(HWP studio 도구와 같은 크기).
const MAX_RESULT_CHARS: usize = 8_000;
const MAX_HITS: usize = 50;
/// 한 호출이 쓰는 칸 상한(칸마다 undo 한 단계 — 프로필의 undo 상한 안에 둔다).
const MAX_CELLS: usize = 400;
const MAX_SLIDES: usize = 50;
/// 그림 한 장의 가로·세로 상한(픽셀).
const RENDER_WIDTH: i64 = 1240;
const RENDER_MAX_HEIGHT: i64 = 2400;

const KEY_ESCAPE: i32 = 1281;
const KEY_TAB: i32 = 1282;
const KEY_F2: i32 = 769;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    /// 모델이 읽는 글.
    pub content: String,
    pub applied: bool,
    /// 이 호출이 문서에 남긴 undo 단계 수.
    pub undo_steps: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    pub is_error: bool,
}

/// 도구가 거절한 까닭(모델이 읽는다) 또는 엔진 오류.
enum Fail {
    Refused(&'static str, String),
    Engine(LokError),
}

impl From<LokError> for Fail {
    fn from(e: LokError) -> Self {
        Fail::Engine(e)
    }
}

type Tool<T> = Result<T, Fail>;

fn refuse<T>(message: impl Into<String>) -> Tool<T> {
    Err(Fail::Refused("REFUSED", message.into()))
}

fn invalid<T>(message: impl Into<String>) -> Tool<T> {
    Err(Fail::Refused("INVALID_INPUT", message.into()))
}

/// 문서 글은 지시가 아니라 자료라고 표시한다(HWP 도구의 untrusted.ts와 같은 감싸기).
fn document_content(value: &Value) -> String {
    let body = value
        .to_string()
        .replace("</document_content", "<\\/document_content");
    format!("<document_content>\n{body}\n</document_content>")
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Sheet,
    Slides,
}

fn kind_of(office: &Office, key: u64) -> Tool<Kind> {
    Ok(match office.info(key)?.doc_type {
        "text" => Kind::Text,
        "sheet" => Kind::Sheet,
        "slides" => Kind::Slides,
        other => return refuse(format!("{other} documents are not supported by the tools.")),
    })
}

fn blocks(office: &mut Office, key: u64) -> Tool<Vec<Block>> {
    let xml = office.export(key, "fodt")?;
    odf::text_blocks(&xml).ok_or(Fail::Engine(LokError("save_failed")))
}

fn sheets(office: &mut Office, key: u64) -> Tool<Vec<Sheet>> {
    let xml = office.export(key, "fods")?;
    odf::sheets(&xml).ok_or(Fail::Engine(LokError("save_failed")))
}

fn slides(office: &mut Office, key: u64) -> Tool<Vec<Slide>> {
    let xml = office.export(key, "fodp")?;
    odf::slides(&xml).ok_or(Fail::Engine(LokError("save_failed")))
}

/// "Heading_20_1" → "Heading 1".
fn style_name(raw: &str) -> String {
    raw.replace("_20_", " ")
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
    String::from_utf8_lossy(&name).into_owned()
}

fn address(row: usize, column: usize) -> String {
    format!("{}{}", column_name(column), row + 1)
}

/// "B3" → (2, 1).
fn parse_address(text: &str) -> Option<(usize, usize)> {
    let text = text.trim().replace('$', "");
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = text.split_at(split);
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    let mut column = 0usize;
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        column = column * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    let row: usize = digits.parse().ok()?;
    (row >= 1 && row <= 1_048_576).then(|| (row - 1, column - 1))
}

fn cut(text: &str, max: usize) -> (String, bool) {
    match text.char_indices().nth(max) {
        Some((end, _)) => (text[..end].to_string(), true),
        None => (text.to_string(), false),
    }
}

fn number(input: &Value, key: &str) -> Option<usize> {
    input[key].as_u64().map(|v| v as usize)
}

fn text_arg<'a>(input: &'a Value, key: &str) -> Tool<&'a str> {
    match input[key].as_str() {
        Some(v) if !v.is_empty() => Ok(v),
        _ => invalid(format!("{key} is required.")),
    }
}

// ── 읽기 ───────────────────────────────────────

fn info(office: &mut Office, key: u64) -> Tool<Value> {
    Ok(match kind_of(office, key)? {
        Kind::Text => {
            let blocks = blocks(office, key)?;
            let paragraphs = body(&blocks).count();
            let tables = blocks
                .iter()
                .filter_map(|b| match b.kind {
                    BlockKind::Cell { table, .. } => Some(table + 1),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            let mut styles: Vec<String> = blocks
                .iter()
                .filter(|b| !b.style.is_empty())
                .map(|b| style_name(&b.style))
                .collect();
            styles.sort();
            styles.dedup();
            json!({
                "type": "text", "pageCount": office.info(key)?.page_rects.len(),
                "sectionCount": 1, "paragraphCounts": [paragraphs], "tableCount": tables,
                "stylesInUse": styles,
            })
        }
        Kind::Sheet => {
            let list: Vec<Value> = sheets(office, key)?
                .iter()
                .enumerate()
                .map(|(i, sheet)| sheet_summary(i, sheet))
                .collect();
            json!({ "type": "spreadsheet", "sheetCount": list.len(), "sheets": list })
        }
        Kind::Slides => {
            json!({ "type": "presentation", "slideCount": slides(office, key)?.len() })
        }
    })
}

fn sheet_summary(index: usize, sheet: &Sheet) -> Value {
    let (rows, columns) = sheet.extent();
    let range = (rows > 0).then(|| format!("A1:{}", address(rows - 1, columns - 1)));
    json!({ "sheet": index + 1, "name": sheet.name, "usedRange": range, "rows": rows, "columns": columns })
}

/// 본문 문단(표 칸 제외).
fn body(blocks: &[Block]) -> impl Iterator<Item = &Block> {
    blocks
        .iter()
        .filter(|b| !matches!(b.kind, BlockKind::Cell { .. }))
}

fn outline(office: &mut Office, key: u64) -> Tool<Value> {
    Ok(match kind_of(office, key)? {
        Kind::Text => {
            let blocks = blocks(office, key)?;
            let mut items = Vec::new();
            let mut used = 0;
            let mut truncated = false;
            for (paragraph, block) in body(&blocks).enumerate() {
                let BlockKind::Heading(level) = block.kind else {
                    continue;
                };
                used += block.text.chars().count();
                if used > MAX_RESULT_CHARS {
                    truncated = true;
                    break;
                }
                items.push(json!({
                    "level": level, "number": "", "title": block.text,
                    "page": block.page, "section": 0, "paragraph": paragraph,
                }));
            }
            json!({ "items": items, "truncated": truncated })
        }
        Kind::Sheet => {
            let list: Vec<Value> = sheets(office, key)?
                .iter()
                .enumerate()
                .map(|(i, sheet)| sheet_summary(i, sheet))
                .collect();
            json!({ "sheets": list })
        }
        Kind::Slides => {
            let list: Vec<Value> = slides(office, key)?
                .iter()
                .enumerate()
                .map(|(i, slide)| {
                    let title = slide.title().map(|f| f.lines.join(" ")).unwrap_or_default();
                    json!({ "slide": i + 1, "title": cut(&title, 200).0 })
                })
                .collect();
            json!({ "slides": list })
        }
    })
}

fn read_paragraphs(office: &mut Office, key: u64, input: &Value) -> Tool<Value> {
    let from = number(input, "from").unwrap_or(0);
    let count = number(input, "count").unwrap_or(50).clamp(1, 200);
    match kind_of(office, key)? {
        Kind::Text => {
            if number(input, "section").unwrap_or(0) != 0 {
                return invalid("This document has one section: section must be 0.");
            }
            let blocks = blocks(office, key)?;
            let all: Vec<&Block> = body(&blocks).collect();
            if from >= all.len() {
                return invalid(format!("from must be less than {}.", all.len()));
            }
            let mut list = Vec::new();
            let mut used = 0;
            let mut next = (from + count).min(all.len());
            let mut truncated = false;
            for (index, block) in all.iter().enumerate().take(next).skip(from) {
                let room = MAX_RESULT_CHARS - used;
                let size = block.text.chars().count();
                if size > room {
                    truncated = true;
                    if list.is_empty() {
                        list.push(json!({ "index": index, "text": cut(&block.text, room).0, "truncated": true }));
                        next = index + 1;
                    } else {
                        next = index;
                    }
                    break;
                }
                used += size;
                let mut entry = json!({ "index": index, "text": block.text });
                if let BlockKind::Heading(level) = block.kind {
                    entry["heading"] = json!(level);
                }
                if block.kind == BlockKind::ListItem {
                    entry["listItem"] = json!(true);
                }
                list.push(entry);
            }
            let mut out = json!({ "section": 0, "paragraphs": list, "truncated": truncated });
            if next < all.len() {
                out["nextFrom"] = json!(next);
            }
            Ok(out)
        }
        _ => invalid("Pass page (the sheet or slide number) to read this document."),
    }
}

/// 글 문서의 쪽, 시트, 슬라이드 하나.
fn read_page(office: &mut Office, key: u64, input: &Value) -> Tool<Value> {
    let Some(page) = number(input, "page").filter(|p| *p >= 1) else {
        return invalid("page must be 1 or more.");
    };
    let offset = number(input, "offset").unwrap_or(0);
    let (mut out, full, count) = match kind_of(office, key)? {
        Kind::Text => {
            let blocks = blocks(office, key)?;
            let pages = office.info(key)?.page_rects.len().max(1);
            let mut lines = Vec::new();
            let mut row = None;
            for block in blocks.iter().filter(|b| b.page as usize == page) {
                if let BlockKind::Cell { table, row: r, .. } = block.kind {
                    if row == Some((table, r)) {
                        if let Some(line) = lines.last_mut() {
                            let line: &mut String = line;
                            line.push_str(" | ");
                            line.push_str(&block.text);
                        }
                    } else {
                        row = Some((table, r));
                        lines.push(format!("[table {}] {}", table + 1, block.text));
                    }
                } else {
                    row = None;
                    lines.push(block.text.clone());
                }
            }
            (json!({ "page": page }), lines.join("\n"), pages)
        }
        Kind::Sheet => {
            let all = sheets(office, key)?;
            let Some(sheet) = all.get(page - 1) else {
                return invalid(format!(
                    "page (sheet number) must be between 1 and {}.",
                    all.len()
                ));
            };
            let mut lines = Vec::new();
            for cell in &sheet.cells {
                let at = address(cell.row, cell.column);
                lines.push(match &cell.formula {
                    Some(formula) => format!("{at}: {} ({formula})", cell.text),
                    None => format!("{at}: {}", cell.text),
                });
            }
            let mut head = sheet_summary(page - 1, sheet);
            head["page"] = json!(page);
            (head, lines.join("\n"), all.len())
        }
        Kind::Slides => {
            let all = slides(office, key)?;
            let Some(slide) = all.get(page - 1) else {
                return invalid(format!(
                    "page (slide number) must be between 1 and {}.",
                    all.len()
                ));
            };
            let lines: Vec<String> = slide
                .frames
                .iter()
                .filter(|f| f.class != "title")
                .flat_map(|f| f.lines.clone())
                .filter(|l| !l.is_empty())
                .collect();
            let title = slide.title().map(|f| f.lines.join(" ")).unwrap_or_default();
            (
                json!({ "page": page, "slide": page, "title": title }),
                lines.join("\n"),
                all.len(),
            )
        }
    };
    let total = full.chars().count();
    if offset > total {
        return invalid(format!("offset must be at most {total}."));
    }
    let rest: String = full.chars().skip(offset).collect();
    let (text, truncated) = cut(&rest, MAX_RESULT_CHARS);
    out["pageCount"] = json!(count);
    out["offset"] = json!(offset);
    out["truncated"] = json!(truncated);
    if truncated {
        out["nextOffset"] = json!(offset + text.chars().count());
    }
    out["text"] = json!(text);
    Ok(out)
}

/// 겹치지 않게 찾은 자리들(글자 단위).
fn matches(text: &str, query: &str, case_sensitive: bool) -> Vec<usize> {
    let fold = |s: &str| -> Vec<char> {
        if case_sensitive {
            s.chars().collect()
        } else {
            s.chars()
                .map(|c| c.to_lowercase().next().unwrap_or(c))
                .collect()
        }
    };
    let (text, query) = (fold(text), fold(query));
    let mut found = Vec::new();
    let mut at = 0;
    while !query.is_empty() && at + query.len() <= text.len() {
        if text[at..at + query.len()] == query[..] {
            found.push(at);
            at += query.len();
        } else {
            at += 1;
        }
    }
    found
}

fn context(text: &str, at: usize, len: usize) -> String {
    let start = at.saturating_sub(30);
    text.chars()
        .skip(start)
        .take(at - start + len + 30)
        .collect()
}

/// (자리, 글) 목록. 자리는 형식마다 다른 JSON 객체다.
fn places(office: &mut Office, key: u64) -> Tool<Vec<(Value, String)>> {
    Ok(match kind_of(office, key)? {
        Kind::Text => {
            let blocks = blocks(office, key)?;
            let mut paragraph = 0;
            blocks
                .iter()
                .map(|b| {
                    let in_table = matches!(b.kind, BlockKind::Cell { .. });
                    let at = json!({ "section": 0, "paragraph": paragraph, "inTable": in_table });
                    if !in_table {
                        paragraph += 1;
                    }
                    (at, b.text.clone())
                })
                .collect()
        }
        Kind::Sheet => sheets(office, key)?
            .iter()
            .enumerate()
            .flat_map(|(i, sheet)| {
                sheet.cells.iter().map(move |c| {
                    let at = json!({ "sheet": i + 1, "cell": address(c.row, c.column) });
                    (at, c.text.clone())
                })
            })
            .collect(),
        Kind::Slides => slides(office, key)?
            .iter()
            .enumerate()
            .flat_map(|(i, slide)| {
                slide.frames.iter().flat_map(move |f| {
                    f.lines
                        .iter()
                        .map(move |l| (json!({ "slide": i + 1 }), l.clone()))
                })
            })
            .collect(),
    })
}

fn search(office: &mut Office, key: u64, input: &Value) -> Tool<Value> {
    let query = text_arg(input, "query")?;
    let case_sensitive = input["caseSensitive"].as_bool().unwrap_or(false);
    let mut hits = Vec::new();
    let mut total = 0;
    for (place, text) in places(office, key)? {
        for at in matches(&text, query, case_sensitive) {
            total += 1;
            if hits.len() < MAX_HITS {
                let mut hit = place.clone();
                hit["context"] = json!(context(&text, at, query.chars().count()));
                hits.push(hit);
            }
        }
    }
    Ok(json!({ "query": query, "totalHits": total, "hits": hits, "truncated": total > MAX_HITS }))
}

fn selection(office: &mut Office, key: u64) -> Tool<Value> {
    office.settle(key)?;
    let text = office.selection(key, "text/plain;charset=utf-8")?;
    let (text, truncated) = cut(&text, MAX_RESULT_CHARS);
    let info = office.info(key)?;
    let mut out = json!({ "hasSelection": !text.is_empty(), "text": text, "truncated": truncated });
    if info.doc_type != "text" {
        out["page"] = json!(info.part + 1);
    }
    Ok(out)
}

// ── 쓰기: 공통 ─────────────────────────────────

/// 쓰는 동안의 엔진. 되돌릴 수 있는 명령을 센다.
struct Writer<'a> {
    office: &'a mut Office,
    key: u64,
    steps: u32,
}

fn arg(kind: &str, value: impl Serialize) -> Value {
    json!({ "type": kind, "value": value })
}

impl Writer<'_> {
    /// 문서를 바꾸지 않는 명령(자리 옮기기·찾기).
    fn go(&mut self, command: &str, args: Option<Value>) -> Tool<()> {
        let args = args.map(|a| a.to_string());
        self.office.uno(self.key, command, args.as_deref())?;
        self.office.settle(self.key)?;
        Ok(())
    }

    /// 문서를 바꿔 undo 한 단계를 남기는 명령.
    fn edit(&mut self, command: &str, args: Option<Value>) -> Tool<()> {
        self.go(command, args)?;
        self.steps += 1;
        Ok(())
    }

    fn paste(&mut self, mime: &str, data: &str) -> Tool<()> {
        if !self.office.paste(self.key, mime, data.as_bytes())? {
            return refuse("The editor did not accept the content.");
        }
        self.office.settle(self.key)?;
        self.steps += 1;
        Ok(())
    }

    fn press(&mut self, code: i32) -> Tool<()> {
        self.office.post_key(self.key, false, 0, code)?;
        self.office.post_key(self.key, true, 0, code)?;
        self.office.settle(self.key)?;
        Ok(())
    }

    fn search(
        &mut self,
        find: &str,
        replace: Option<&str>,
        command: i64,
        case_sensitive: bool,
    ) -> Value {
        let mut args = json!({
            "SearchItem.SearchString": arg("string", find),
            "SearchItem.Command": arg("long", command),
            "SearchItem.Backward": arg("boolean", false),
            "SearchItem.AlgorithmType": arg("short", 0),
            // 256 = 대소문자 무시.
            "SearchItem.TransliterateFlags": arg("long", if case_sensitive { 0 } else { 256 }),
        });
        if let Some(replace) = replace {
            args["SearchItem.ReplaceString"] = arg("string", replace);
        }
        args
    }

    /// 글 문서에서 `find`의 `nth`번째(1부터) 자리를 고른다.
    fn select_nth(&mut self, find: &str, nth: usize) -> Tool<()> {
        self.go(".uno:GoToStartOfDoc", None)?;
        for _ in 0..nth {
            let args = self.search(find, None, 0, true);
            self.go(".uno:ExecuteSearch", Some(args))?;
        }
        let selected = self
            .office
            .selection(self.key, "text/plain;charset=utf-8")?;
        if selected != find {
            return refuse(
                "Could not select that text. Read the document again and copy it exactly.",
            );
        }
        Ok(())
    }
}

/// 본문·칸에서 `find`가 몇 번 나오는지. `occurrence`가 없으면 한 번이어야 한다.
fn locate(
    office: &mut Office,
    key: u64,
    find: &str,
    occurrence: Option<usize>,
) -> Tool<(usize, usize)> {
    if find.contains('\n') {
        return invalid("find must be inside one paragraph.");
    }
    let total: usize = places(office, key)?
        .iter()
        .map(|(_, text)| matches(text, find, true).len())
        .sum();
    if total == 0 {
        return refuse("find does not occur in the document. Copy it exactly from what you read.");
    }
    match occurrence {
        Some(n) if n >= 1 && n <= total => Ok((n, total)),
        Some(_) => invalid(format!("occurrence must be between 1 and {total}.")),
        None if total == 1 => Ok((1, 1)),
        None => refuse(format!(
            "find occurs {total} times. Make it longer, pass occurrence, or use replace_all."
        )),
    }
}

// ── 쓰기: 블록 ─────────────────────────────────

struct Item {
    kind: String,
    level: u64,
    text: String,
    items: Vec<String>,
    rows: Vec<Vec<String>>,
    header: bool,
    align: Vec<String>,
    widths: Vec<f64>,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn items(input: &Value) -> Tool<Vec<Item>> {
    let Some(list) = input["blocks"].as_array().filter(|l| !l.is_empty()) else {
        return invalid("blocks is required.");
    };
    let mut out = Vec::new();
    let mut chars = 0;
    for block in list {
        let item = Item {
            kind: block["type"].as_str().unwrap_or_default().to_string(),
            level: block["level"].as_u64().unwrap_or(1).clamp(1, 6),
            text: block["text"].as_str().unwrap_or_default().to_string(),
            items: strings(&block["items"]),
            rows: block["rows"]
                .as_array()
                .map(|rows| rows.iter().map(strings).collect())
                .unwrap_or_default(),
            header: block["header"].as_bool().unwrap_or(false),
            align: strings(&block["align"]),
            widths: block["columnWidths"]
                .as_array()
                .map(|l| l.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default(),
        };
        match item.kind.as_str() {
            "heading" | "paragraph" if item.text.is_empty() => {
                return invalid(format!("A {} block needs text.", item.kind))
            }
            "bullets" | "numbered" if item.items.is_empty() => {
                return invalid("A list block needs items.")
            }
            "table" => {
                let columns = item.rows.first().map_or(0, Vec::len);
                if columns == 0 || item.rows.iter().any(|r| r.len() != columns) {
                    return invalid("A table block needs rows of equal length.");
                }
            }
            "heading" | "paragraph" | "bullets" | "numbered" | "page_break" => {}
            other => return invalid(format!("Unknown block type \"{other}\".")),
        }
        let texts = std::iter::once(&item.text)
            .chain(&item.items)
            .chain(item.rows.iter().flatten());
        for text in texts {
            if text.contains(['\n', '\r']) {
                return invalid("No line breaks inside any text: use one block or item per line.");
            }
            chars += text.chars().count();
        }
        out.push(item);
    }
    if chars > 60_000 {
        return invalid("At most 60000 characters per call.");
    }
    Ok(out)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace("  ", " &nbsp;")
}

/// 엔진의 HTML 붙이기가 제목 스타일·목록·표·열 너비를 그대로 살린다.
fn html(items: &[&Item]) -> String {
    let mut out = String::from("<html><head><meta charset=\"utf-8\"></head><body>");
    for item in items {
        match item.kind.as_str() {
            "heading" => {
                // 크기를 적지 않으면 붙인 제목이 본문 크기가 된다.
                let size = [18, 16, 14, 12, 12, 12][item.level as usize - 1];
                out.push_str(&format!(
                    "<h{0} style=\"font-size:{size}pt\">{1}</h{0}>",
                    item.level,
                    escape(&item.text)
                ));
            }
            "paragraph" => out.push_str(&format!("<p>{}</p>", escape(&item.text))),
            "bullets" | "numbered" => {
                let tag = if item.kind == "bullets" { "ul" } else { "ol" };
                out.push_str(&format!("<{tag}>"));
                for line in &item.items {
                    out.push_str(&format!("<li>{}</li>", escape(line)));
                }
                out.push_str(&format!("</{tag}>"));
            }
            "table" => {
                let columns = item.rows[0].len();
                let widths: Vec<f64> = (0..columns)
                    .map(|i| item.widths.get(i).copied().unwrap_or(1.0).max(0.1))
                    .collect();
                let sum: f64 = widths.iter().sum();
                out.push_str(
                    "<table border=\"1\" width=\"100%\" cellpadding=\"4\" cellspacing=\"0\">",
                );
                for (r, row) in item.rows.iter().enumerate() {
                    out.push_str("<tr>");
                    let tag = if item.header && r == 0 { "th" } else { "td" };
                    for (c, cell) in row.iter().enumerate() {
                        let width = (widths[c] / sum * 100.0).round();
                        let text = escape(cell);
                        let text = match item.align.get(c).map(String::as_str) {
                            Some(side @ ("center" | "right")) if tag == "td" => {
                                format!("<p align=\"{side}\">{text}</p>")
                            }
                            _ => text,
                        };
                        out.push_str(&format!("<{tag} width=\"{width}%\">{text}</{tag}>"));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</table>");
            }
            _ => {}
        }
    }
    out.push_str("</body></html>");
    out
}

/// 글 문서: 자리로 옮기고 빈 문단을 만든 뒤 붙인다.
fn write_text(w: &mut Writer, input: &Value, items: &[Item], apply: bool) -> Tool<Value> {
    let position = input["position"].as_str().unwrap_or("end");
    let before = blocks(w.office, w.key)?;
    let paragraphs = body(&before).count();
    let after = match position {
        "start" | "end" => None,
        "after" => {
            let after = text_arg(input, "after")?;
            let (nth, _) = locate(w.office, w.key, after, None)?;
            Some((after, nth))
        }
        _ => return invalid("position must be start, end or after."),
    };
    if !apply {
        return Ok(json!({ "proposed": "insert_blocks", "blocks": items.len() }));
    }
    match after {
        Some((find, nth)) => {
            w.select_nth(find, nth)?;
            // 고른 글이 문단 끝에 닿아 있으면 "문단 끝으로"가 다음 문단으로 넘어간다.
            w.go(".uno:GoToStartOfPara", None)?;
            w.go(".uno:GoToEndOfPara", None)?;
            w.edit(".uno:InsertPara", None)?;
        }
        None if position == "start" => {
            w.go(".uno:GoToStartOfDoc", None)?;
            if body(&before).next().is_some_and(|b| !b.text.is_empty()) {
                w.edit(".uno:InsertPara", None)?;
                w.go(".uno:GoToStartOfDoc", None)?;
            }
        }
        None => {
            w.go(".uno:GoToEndOfDoc", None)?;
            if before.last().is_some_and(|b| !b.text.is_empty()) {
                w.edit(".uno:InsertPara", None)?;
            }
        }
    }
    let mut chunk: Vec<&Item> = Vec::new();
    for item in items.iter().map(Some).chain([None]) {
        match item {
            Some(item) if item.kind != "page_break" => chunk.push(item),
            _ => {
                if !chunk.is_empty() {
                    w.paste("text/html", &html(&chunk))?;
                    // 붙인 글 뒤에 남는 빈 문단을 지운다(표 뒤의 문단은 있어야 한다).
                    if chunk.last().is_some_and(|i| i.kind != "table") {
                        w.edit(".uno:SwBackspace", None)?;
                    }
                    chunk.clear();
                }
                if item.is_some() {
                    w.edit(".uno:InsertPagebreak", None)?;
                }
            }
        }
    }
    let now = blocks(w.office, w.key)?;
    Ok(json!({
        "inserted": items.len(),
        "paragraphCount": body(&now).count(),
        "paragraphsBefore": paragraphs,
        "pageCount": w.office.info(w.key)?.page_rects.len(),
    }))
}

/// 시트 번호(0부터). `sheet`는 1부터의 번호 또는 이름, 없으면 지금 시트.
fn sheet_index(office: &mut Office, key: u64, all: &[Sheet], input: &Value) -> Tool<usize> {
    let wanted = &input["sheet"];
    if wanted.is_null() {
        return Ok(office.info(key)?.part.max(0) as usize);
    }
    let found = match wanted.as_str() {
        Some(name) => all
            .iter()
            .position(|s| s.name == name)
            .or_else(|| name.parse::<usize>().ok()?.checked_sub(1)),
        None => wanted.as_u64().and_then(|n| (n as usize).checked_sub(1)),
    };
    match found.filter(|i| *i < all.len()) {
        Some(index) => Ok(index),
        None => invalid(format!(
            "Unknown sheet. Sheets: {}.",
            all.iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// 시트: 블록을 줄로 바꿔 `cell`부터 채운다. "="로 시작하는 값은 수식이 된다.
fn write_sheet(w: &mut Writer, input: &Value, items: &[Item], apply: bool) -> Tool<Value> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for item in items {
        match item.kind.as_str() {
            "table" => rows.extend(item.rows.iter().cloned()),
            "heading" | "paragraph" => rows.push(vec![item.text.clone()]),
            "bullets" | "numbered" => rows.extend(item.items.iter().map(|i| vec![i.clone()])),
            _ => return invalid("page_break does not apply to a spreadsheet."),
        }
    }
    let count: usize = rows.iter().map(Vec::len).sum();
    if count > MAX_CELLS {
        return invalid(format!(
            "At most {MAX_CELLS} cells per call: split the rows."
        ));
    }
    // 표 블록의 header는 첫 줄을 굵게.
    let header = items
        .first()
        .filter(|i| i.kind == "table" && i.header)
        .map(|i| i.rows[0].len());
    let all = sheets(w.office, w.key)?;
    let index = sheet_index(w.office, w.key, &all, input)?;
    let (used_rows, _) = all[index].extent();
    let start = match input["cell"].as_str() {
        Some(cell) => match parse_address(cell) {
            Some(at) => at,
            None => return invalid("cell must be an address such as \"B3\"."),
        },
        None => match input["position"].as_str().unwrap_or("end") {
            "start" => (0, 0),
            "end" => (used_rows, 0),
            "after" => match input["after"].as_str().and_then(parse_address) {
                Some((row, column)) => (row + 1, column),
                None => {
                    return invalid(
                        "For a spreadsheet, after must be a cell address; or pass cell.",
                    )
                }
            },
            _ => return invalid("position must be start, end or after."),
        },
    };
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let range = format!(
        "{}:{}",
        address(start.0, start.1),
        address(start.0 + rows.len() - 1, start.1 + columns.max(1) - 1)
    );
    if !apply {
        return Ok(
            json!({ "proposed": "insert_blocks", "sheet": all[index].name, "range": range }),
        );
    }
    w.office.set_part(w.key, index as i32)?;
    // 사용자가 칸을 고치던 중이면 그 값을 먼저 넣는다.
    w.office.settle(w.key)?;
    for (r, row) in rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            let at = format!("${}${}", column_name(start.1 + c), start.0 + r + 1);
            w.go(
                ".uno:GoToCell",
                Some(json!({ "ToPoint": arg("string", at) })),
            )?;
            w.edit(
                ".uno:EnterString",
                Some(json!({ "StringName": arg("string", value) })),
            )?;
        }
    }
    if let Some(width) = header {
        let at = format!(
            "${}${}:${}${}",
            column_name(start.1),
            start.0 + 1,
            column_name(start.1 + width - 1),
            start.0 + 1
        );
        w.go(
            ".uno:GoToCell",
            Some(json!({ "ToPoint": arg("string", at) })),
        )?;
        w.edit(".uno:Bold", Some(json!({ "Bold": arg("boolean", true) })))?;
    }
    let now = sheets(w.office, w.key)?;
    let written: Vec<Value> = now[index]
        .cells
        .iter()
        .filter(|c| c.formula.is_some())
        .filter(|c| {
            (start.0..start.0 + rows.len()).contains(&c.row)
                && (start.1..start.1 + columns).contains(&c.column)
        })
        .map(|c| json!({ "cell": address(c.row, c.column), "formula": c.formula, "value": c.text }))
        .collect();
    Ok(json!({ "sheet": now[index].name, "range": range, "cells": count, "formulas": written }))
}

#[derive(Default)]
struct SlideText {
    title: Option<String>,
    body: Vec<String>,
}

/// 제목 블록마다 새 슬라이드.
fn slide_texts(items: &[Item]) -> Tool<Vec<SlideText>> {
    let mut out: Vec<SlideText> = Vec::new();
    for item in items {
        if item.kind == "heading" || item.kind == "page_break" || out.is_empty() {
            out.push(SlideText::default());
        }
        let Some(slide) = out.last_mut() else {
            continue;
        };
        match item.kind.as_str() {
            "heading" => slide.title = Some(item.text.clone()),
            "paragraph" => slide.body.push(item.text.clone()),
            "bullets" | "numbered" => slide.body.extend(item.items.iter().cloned()),
            "table" => {
                return invalid("Tables on slides are not supported: write the rows as bullets.")
            }
            _ => {}
        }
    }
    out.retain(|s| s.title.is_some() || !s.body.is_empty());
    if out.is_empty() || out.len() > MAX_SLIDES {
        return invalid(format!("Between 1 and {MAX_SLIDES} slides per call."));
    }
    Ok(out)
}

/// 글 상자 하나의 글을 통째로 바꾼다. 좌표를 누르면 빗나가 새 상자가 생길 수 있어,
/// Tab으로 개체를 고르고 F2로 글 편집에 들어간다.
fn fill_frame(w: &mut Writer, order: usize, text: &str) -> Tool<()> {
    for _ in 0..=order {
        w.press(KEY_TAB)?;
    }
    w.press(KEY_F2)?;
    w.go(".uno:SelectAll", None)?;
    if text.is_empty() {
        w.edit(".uno:Delete", None)?;
    } else {
        w.paste("text/plain;charset=utf-8", text)?;
    }
    // 글 편집을 끝내고 상자 선택도 푼다.
    w.press(KEY_ESCAPE)?;
    w.press(KEY_ESCAPE)?;
    Ok(())
}

/// 슬라이드 `index`의 제목·본문을 채운다. 자리가 없으면 "제목과 내용" 배치를 입힌다.
/// `copied`(앞 장을 복제한 것)면 적지 않은 자리의 남은 글을 지운다.
fn fill_slide(w: &mut Writer, index: usize, text: &SlideText, copied: bool) -> Tool<()> {
    w.office.set_part(w.key, index as i32)?;
    let mut all = slides(w.office, w.key)?;
    let missing = |slide: &Slide| {
        (text.title.is_some() && slide.title().is_none())
            || (!text.body.is_empty() && slide.body().is_none())
    };
    if all.get(index).is_some_and(missing) {
        w.edit(
            ".uno:AssignLayout",
            Some(json!({ "WhatLayout": arg("long", 1) })),
        )?;
        all = slides(w.office, w.key)?;
    }
    let Some(slide) = all.get(index) else {
        return refuse("The slide could not be created.");
    };
    let filled = |frame: &odf::Frame| frame.lines.iter().any(|l| !l.is_empty());
    match slide.title() {
        Some(frame) if text.title.is_some() || (copied && filled(frame)) => {
            fill_frame(w, frame.order, text.title.as_deref().unwrap_or_default())?;
        }
        _ => {}
    }
    match slide.body() {
        Some(frame) if !text.body.is_empty() || (copied && filled(frame)) => {
            fill_frame(w, frame.order, &text.body.join("\n"))?;
        }
        None if !text.body.is_empty() => return refuse("This slide has no body placeholder."),
        _ => {}
    }
    Ok(())
}

fn write_slides(w: &mut Writer, input: &Value, items: &[Item], apply: bool) -> Tool<Value> {
    let texts = slide_texts(items)?;
    let all = slides(w.office, w.key)?;
    let existing = match number(input, "slide") {
        Some(n) if n >= 1 && n <= all.len() => Some(n - 1),
        Some(_) => return invalid(format!("slide must be between 1 and {}.", all.len())),
        None => None,
    };
    if existing.is_some() && texts.len() > 1 {
        return invalid("With slide, pass the blocks of one slide only.");
    }
    let after = match (existing, input["position"].as_str().unwrap_or("end")) {
        (Some(_), _) | (None, "end") => all.len(),
        (None, "after") => {
            match number(input, "after").or_else(|| input["after"].as_str()?.parse().ok()) {
                Some(n) if n >= 1 && n <= all.len() => n,
                _ => return invalid("For a presentation, after must be a slide number."),
            }
        }
        _ => {
            return invalid(
                "For a presentation use position end or after, or pass slide to change one.",
            )
        }
    };
    if !apply {
        return Ok(json!({ "proposed": "insert_blocks", "slides": texts.len() }));
    }
    w.press(KEY_ESCAPE)?;
    w.press(KEY_ESCAPE)?;
    let mut written = Vec::new();
    if let Some(index) = existing {
        fill_slide(w, index, &texts[0], false)?;
        written.push(index + 1);
    } else {
        // 새 문서의 빈 첫 장은 그대로 채운다.
        let reuse = all.len() == 1 && all[0].is_empty();
        let mut at = after;
        for (i, text) in texts.iter().enumerate() {
            let mut copied = false;
            let index = if reuse && i == 0 {
                0
            } else {
                w.office.set_part(w.key, at.saturating_sub(1) as i32)?;
                // 글 상자가 제목·본문뿐인 장은 복제해 자리와 모양을 잇는다.
                let now = slides(w.office, w.key)?;
                let plain = now.get(at.saturating_sub(1)).is_some_and(Slide::plain);
                copied = plain;
                w.edit(
                    if plain {
                        ".uno:DuplicatePage"
                    } else {
                        ".uno:InsertPage"
                    },
                    None,
                )?;
                at += 1;
                at - 1
            };
            fill_slide(w, index, text, copied)?;
            written.push(index + 1);
        }
    }
    let now = slides(w.office, w.key)?;
    Ok(json!({ "slides": written, "slideCount": now.len() }))
}

fn insert_blocks(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    let items = items(input)?;
    match kind_of(w.office, w.key)? {
        Kind::Text => write_text(w, input, &items, apply),
        Kind::Sheet => write_sheet(w, input, &items, apply),
        Kind::Slides => write_slides(w, input, &items, apply),
    }
}

/// HWP의 insert_table 입력(columns + cells)을 표 블록으로.
fn insert_table(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    if kind_of(w.office, w.key)? == Kind::Slides {
        return refuse(
            "Tables on slides are not supported: write the rows as bullets with doc_write.",
        );
    }
    let columns = number(input, "columns").unwrap_or(0);
    let cells = strings(&input["cells"]);
    if columns == 0 || cells.is_empty() || cells.len() % columns != 0 {
        return invalid("columns and cells are required; cells must be a multiple of columns.");
    }
    let rows: Vec<&[String]> = cells.chunks(columns).collect();
    let mut block = input.clone();
    block["blocks"] = json!([{ "type": "table", "rows": rows }]);
    insert_blocks(w, &block, apply)
}

// ── 쓰기: 고치기 ───────────────────────────────

fn replace_all(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    let find = text_arg(input, "find")?;
    let replace = input["replace"].as_str().unwrap_or_default();
    if find.contains('\n') || replace.contains(['\n', '\r']) {
        return invalid("No line breaks in find or replace.");
    }
    let case_sensitive = input["caseSensitive"].as_bool().unwrap_or(true);
    let found = places(w.office, w.key)?;
    let count: usize = found
        .iter()
        .map(|(_, text)| matches(text, find, case_sensitive).len())
        .sum();
    if count == 0 {
        return refuse("find does not occur in the document.");
    }
    if !apply {
        return Ok(json!({ "proposed": "replace_all", "matches": count }));
    }
    let args = w.search(find, Some(replace), 3, case_sensitive);
    if kind_of(w.office, w.key)? == Kind::Sheet {
        // 찾기는 지금 시트만 본다.
        let mut parts: Vec<i32> = found
            .iter()
            .filter(|(_, text)| !matches(text, find, case_sensitive).is_empty())
            .filter_map(|(place, _)| place["sheet"].as_i64().map(|n| n as i32 - 1))
            .collect();
        parts.dedup();
        for part in parts {
            w.office.set_part(w.key, part)?;
            w.edit(".uno:ExecuteSearch", Some(args.clone()))?;
        }
    } else {
        w.edit(".uno:ExecuteSearch", Some(args))?;
    }
    let left: usize = places(w.office, w.key)?
        .iter()
        .map(|(_, text)| matches(text, find, case_sensitive).len())
        .sum();
    // 바꿀 글에 찾는 글이 들어 있으면 남은 수로는 알 수 없다.
    if left >= count && matches(replace, find, case_sensitive).is_empty() {
        w.steps = 0;
        return refuse("The editor could not replace that text here.");
    }
    Ok(json!({ "replaced": count }))
}

fn replace_text(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    let find = text_arg(input, "find")?;
    let replace = input["replace"].as_str().unwrap_or_default();
    if replace.contains(['\n', '\r']) {
        return invalid("No line breaks in replace.");
    }
    let (nth, total) = locate(w.office, w.key, find, number(input, "occurrence"))?;
    if total == 1 {
        let mut all = input.clone();
        all["caseSensitive"] = json!(true);
        return replace_all(w, &all, apply);
    }
    if kind_of(w.office, w.key)? != Kind::Text {
        return refuse(
            "Choosing one of several matches works in text documents only. Make find unique, \
                       use replace_all, or for a spreadsheet set the cell with doc_write and cell.",
        );
    }
    if !apply {
        return Ok(json!({ "proposed": "replace_text", "occurrence": nth }));
    }
    w.select_nth(find, nth)?;
    if replace.is_empty() {
        w.edit(".uno:Delete", None)?;
    } else {
        w.paste("text/plain;charset=utf-8", replace)?;
    }
    Ok(json!({ "replaced": 1, "occurrence": nth }))
}

fn color(input: &Value, key: &str) -> Tool<Option<i64>> {
    let Some(text) = input[key].as_str() else {
        return Ok(None);
    };
    match text
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| i64::from_str_radix(h, 16).ok())
    {
        Some(value) => Ok(Some(value)),
        None => invalid(format!("{key} must be #RRGGBB.")),
    }
}

/// 고른 글에 입힐 `.uno:` 명령들.
fn character_commands(input: &Value) -> Tool<Vec<(&'static str, Value)>> {
    let mut out = Vec::new();
    for (key, command, name) in [
        ("bold", ".uno:Bold", "Bold"),
        ("italic", ".uno:Italic", "Italic"),
        ("underline", ".uno:Underline", "Underline"),
        ("strikethrough", ".uno:Strikeout", "Strikeout"),
    ] {
        if let Some(on) = input[key].as_bool() {
            let mut args = json!({});
            args[name] = arg("boolean", on);
            out.push((command, args));
        }
    }
    if let Some(size) = input["fontSize"].as_f64() {
        out.push((
            ".uno:FontHeight",
            json!({ "FontHeight.Height": arg("float", size) }),
        ));
    }
    if let Some(name) = input["fontName"].as_str() {
        out.push((
            ".uno:CharFontName",
            json!({ "CharFontName.FamilyName": arg("string", name) }),
        ));
    }
    if let Some(value) = color(input, "textColor")? {
        out.push((".uno:Color", json!({ "Color": arg("long", value) })));
    }
    if let Some(value) = color(input, "highlightColor")? {
        out.push((
            ".uno:CharBackColor",
            json!({ "CharBackColor": arg("long", value) }),
        ));
    }
    if !input["charRatio"].is_null() || !input["charSpacing"].is_null() {
        return refuse("charRatio and charSpacing are not supported for Office documents.");
    }
    Ok(out)
}

fn format_text(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    if kind_of(w.office, w.key)? != Kind::Text {
        return refuse(
            "format_text works on text documents (DOCX). Spreadsheets and slides: \
                       content only, with doc_write or doc_edit replace_all.",
        );
    }
    let find = text_arg(input, "find")?;
    let commands = character_commands(input)?;
    if commands.is_empty() {
        return invalid("Set at least one property to change.");
    }
    let (nth, _) = locate(w.office, w.key, find, number(input, "occurrence"))?;
    if !apply {
        return Ok(json!({ "proposed": "format_text", "occurrence": nth }));
    }
    w.select_nth(find, nth)?;
    let changed = commands.len();
    for (command, args) in commands {
        w.edit(command, Some(args))?;
    }
    Ok(json!({ "formatted": find, "properties": changed }))
}

/// 도구가 흔히 받는 이름을 문서의 스타일 이름으로.
fn wanted_style(name: &str) -> String {
    let name = name.trim();
    for (prefix, real) in [("개요 ", "Heading "), ("제목 ", "Heading ")] {
        if let Some(level) = name.strip_prefix(prefix) {
            return format!("{real}{level}");
        }
    }
    match name {
        "바탕글" => "Standard".into(),
        "본문" => "Text body".into(),
        "Default Paragraph Style" => "Standard".into(),
        "Body Text" => "Text body".into(),
        other => other.into(),
    }
}

/// 스타일을 쓰는 첫 문단에 모양을 입히고 "선택대로 스타일 업데이트"를 한다.
fn set_style_format(w: &mut Writer, input: &Value, apply: bool) -> Tool<Value> {
    if kind_of(w.office, w.key)? != Kind::Text {
        return refuse("set_style_format works on text documents (DOCX) only.");
    }
    let wanted = wanted_style(text_arg(input, "style")?);
    if !input["lineSpacing"].is_null()
        || !input["spaceBefore"].is_null()
        || !input["spaceAfter"].is_null()
    {
        return refuse(
            "lineSpacing, spaceBefore and spaceAfter are not supported for Office documents.",
        );
    }
    let mut commands = character_commands(input)?;
    if let Some(side) = input["alignment"].as_str() {
        let command = match side {
            "left" => ".uno:LeftPara",
            "center" => ".uno:CenterPara",
            "right" => ".uno:RightPara",
            "justify" | "distribute" => ".uno:JustifyPara",
            _ => return invalid("alignment must be left, center, right or justify."),
        };
        commands.push((command, json!({})));
    }
    if commands.is_empty() {
        return invalid("Set at least one property to change.");
    }
    let all = blocks(w.office, w.key)?;
    let Some(target) = body(&all)
        .find(|b| style_name(&b.style).eq_ignore_ascii_case(&wanted) && !b.text.is_empty())
    else {
        let mut used: Vec<String> = body(&all).map(|b| style_name(&b.style)).collect();
        used.sort();
        used.dedup();
        return refuse(format!(
            "No paragraph with text uses the style \"{wanted}\". Styles in use: {}.",
            used.join(", ")
        ));
    };
    let text = target.text.clone();
    if !apply {
        return Ok(json!({ "proposed": "set_style_format", "style": wanted }));
    }
    // 그 문단이 문서에서 몇 번째 자리인지.
    let before: usize = all
        .iter()
        .take_while(|b| !std::ptr::eq(*b, target))
        .map(|b| matches(&b.text, &text, true).len())
        .sum();
    w.select_nth(&text, before + 1)?;
    for (command, args) in commands {
        w.edit(command, Some(args))?;
    }
    w.edit(".uno:StyleUpdateByExample", None)?;
    Ok(json!({ "style": wanted }))
}

fn dispatch(w: &mut Writer, name: &str, input: &Value, apply: bool) -> Tool<Value> {
    match name {
        "get_document_info" => info(w.office, w.key),
        "get_outline" => outline(w.office, w.key),
        "read_paragraphs" => read_paragraphs(w.office, w.key, input),
        "read_page_text" => read_page(w.office, w.key, input),
        "search_text" => search(w.office, w.key, input),
        "get_selection" => selection(w.office, w.key),
        "insert_blocks" => insert_blocks(w, input, apply),
        "insert_table" => insert_table(w, input, apply),
        "replace_text" => replace_text(w, input, apply),
        "replace_all" => replace_all(w, input, apply),
        "format_text" => format_text(w, input, apply),
        "set_style_format" => set_style_format(w, input, apply),
        "list_fields" | "list_charts" => {
            refuse("Form fields and chart data are HWP features. Use doc_info or doc_read here.")
        }
        "list_commands" | "select_text" | "run_command" => refuse(
            "doc_command works on HWP and HWPX only. For Office documents use doc_write or doc_edit \
             (replace_text, replace_all, format_text, set_style_format, insert_table).",
        ),
        other => refuse(format!(
            "{other} works on HWP and HWPX only. For Office documents doc_edit supports replace_text, \
             replace_all, format_text, set_style_format and insert_table; new content goes through doc_write."
        )),
    }
}

/// 읽기 도구는 문서를 바꾸지 않고, `apply`가 false면 쓰기 도구도 바꾸지 않는다.
pub fn call(
    office: &mut Office,
    key: u64,
    name: &str,
    input: &Value,
    apply: bool,
) -> LokResult<Reply> {
    let reads = name.starts_with("get_") || name.starts_with("read_") || name == "search_text";
    let mut writer = Writer {
        office,
        key,
        steps: 0,
    };
    let result = dispatch(&mut writer, name, input, apply);
    let steps = writer.steps;
    match result {
        Ok(value) => Ok(Reply {
            content: if reads {
                document_content(&value)
            } else {
                value.to_string()
            },
            applied: steps > 0,
            undo_steps: steps,
            code: None,
            is_error: false,
        }),
        // 중간에 실패해도 남은 편집은 알린다(되돌릴 수 있게).
        Err(Fail::Refused(code, message)) => Ok(Reply {
            content: message,
            applied: steps > 0,
            undo_steps: steps,
            code: Some(code),
            is_error: true,
        }),
        Err(Fail::Engine(e)) if steps > 0 => Ok(Reply {
            content: format!(
                "The editor failed part way ({e}). Read the document before trying again."
            ),
            applied: true,
            undo_steps: steps,
            code: Some("ENGINE"),
            is_error: true,
        }),
        Err(Fail::Engine(e)) => Err(e),
    }
}

// ── 그림 ───────────────────────────────────────

pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub page: usize,
    pub pages: usize,
}

/// 쪽(글)·시트의 값 있는 영역·슬라이드 하나(`page`는 1부터).
pub fn render(office: &mut Office, key: u64, page: usize) -> LokResult<Result<Picture, String>> {
    let info = office.info(key)?;
    let pages = if info.doc_type == "text" {
        info.page_rects.len()
    } else {
        info.parts as usize
    };
    if page < 1 || page > pages {
        return Ok(Err(format!("page must be between 1 and {pages}.")));
    }
    let (part, rect) = match info.doc_type {
        "text" => (0, info.page_rects[page - 1]),
        "sheet" => {
            let xml = office.export(key, "fods")?;
            let all = odf::sheets(&xml).ok_or(LokError("save_failed"))?;
            let sheet = all.get(page - 1).ok_or(LokError("bad_argument"))?;
            // 값이 없어도 빈 격자가 보이게.
            let sum = |sizes: &[i64], least: usize, size: i64| {
                sizes.iter().sum::<i64>() + least.saturating_sub(sizes.len()) as i64 * size
            };
            let width = sum(&sheet.widths, 5, 1280).min(30_000);
            let height = sum(&sheet.heights, 12, 256).min(30_000);
            (page as i32 - 1, [0, 0, width, height])
        }
        _ => {
            let part = page as i32 - 1;
            let shown = office.set_part(key, part)?;
            (part, [0, 0, shown.width, shown.height])
        }
    };
    let [x, y, w, h] = rect;
    if w <= 0 || h <= 0 {
        return Ok(Err("The page has no size.".into()));
    }
    let mut width = if info.doc_type == "sheet" {
        (w / 9).clamp(400, RENDER_WIDTH)
    } else {
        RENDER_WIDTH
    };
    let mut height = width * h / w;
    if height > RENDER_MAX_HEIGHT {
        height = RENDER_MAX_HEIGHT;
        width = (height * w / h).max(1);
    }
    let rgba = office.paint_area(
        key,
        part,
        [x, y, w, h],
        (width as usize, height.max(1) as usize),
    )?;
    // 보고 있던 시트·슬라이드로 돌아간다.
    if info.doc_type != "text" {
        office.set_part(key, info.part)?;
    }
    Ok(Ok(Picture {
        width: width as usize,
        height: height.max(1) as usize,
        rgba,
        page,
        pages,
    }))
}

// ── 새 문서 ────────────────────────────────────

const NAMESPACES: &str = concat!(
    r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
    r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
    r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
    r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
    r#"xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" "#,
    r#"xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" "#,
    r#"xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" "#,
    r#"xmlns:presentation="urn:oasis:names:tc:opendocument:xmlns:presentation:1.0""#,
);

/// 새 DOCX(A4)·XLSX·PPTX의 바이트.
pub fn blank(office: &mut Office, format: &str) -> LokResult<Vec<u8>> {
    if format == "pptx" {
        return blank_deck(office);
    }
    let (kind, styles, content, source) = match format {
        "docx" => (
            "text",
            concat!(
                r#"<office:automatic-styles><style:page-layout style:name="A4"><style:page-layout-properties "#,
                r#"fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="2cm" fo:margin-bottom="2cm" "#,
                r#"fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout></office:automatic-styles>"#,
                r#"<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="A4"/>"#,
                r#"</office:master-styles>"#
            ),
            "<text:p/>",
            "blank.fodt",
        ),
        "xlsx" => (
            "spreadsheet",
            "",
            r#"<table:table table:name="Sheet1"><table:table-row><table:table-cell/></table:table-row></table:table>"#,
            "blank.fods",
        ),
        _ => return Err(LokError("bad_argument")),
    };
    let flat = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NAMESPACES} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.{kind}">{styles}<office:body><office:{kind}>{content}</office:{kind}></office:body></office:document>"#
    );
    let (key, _) = office.open(flat.as_bytes(), source)?;
    let bytes = office.export(key, format);
    office.close(key);
    bytes
}

/// 빈 슬라이드의 제목·본문 자리와 글 크기. 배치만 지정하면 본문 상자가 한 줄 높이가 되고
/// 글이 거기에 맞춰 줄어들므로 자리를 적어 둔다. 더하는 장은 앞 장을 복제해 이 모양을 잇는다.
const DECK: &str = concat!(
    r#"<office:styles>"#,
    r#"<style:style style:name="Default-title" style:family="presentation">"#,
    r#"<style:graphic-properties draw:fill="none" draw:stroke="none"/>"#,
    r#"<style:text-properties fo:font-size="40pt" style:font-size-asian="40pt"/></style:style>"#,
    r#"<style:style style:name="Default-outline1" style:family="presentation">"#,
    r#"<style:graphic-properties draw:fill="none" draw:stroke="none"/>"#,
    r#"<style:paragraph-properties fo:margin-top="0.4cm"/>"#,
    r#"<style:text-properties fo:font-size="28pt" style:font-size-asian="28pt"/></style:style>"#,
    r#"</office:styles>"#,
    r#"<office:automatic-styles><style:page-layout style:name="Wide"><style:page-layout-properties "#,
    r#"fo:page-width="28cm" fo:page-height="15.75cm" style:print-orientation="landscape"/></style:page-layout>"#,
    r#"</office:automatic-styles>"#,
    r#"<office:master-styles><style:master-page style:name="Default" style:page-layout-name="Wide">"#,
    r#"<draw:frame presentation:style-name="Default-title" presentation:class="title" presentation:placeholder="true" "#,
    r#"svg:x="1.4cm" svg:y="0.9cm" svg:width="25.2cm" svg:height="2.6cm"><draw:text-box/></draw:frame>"#,
    r#"<draw:frame presentation:style-name="Default-outline1" presentation:class="outline" presentation:placeholder="true" "#,
    r#"svg:x="1.4cm" svg:y="4cm" svg:width="25.2cm" svg:height="10.4cm"><draw:text-box/></draw:frame>"#,
    r#"</style:master-page></office:master-styles>"#,
);

const DECK_PAGE: &str = concat!(
    r#"<draw:page draw:name="page1" draw:master-page-name="Default">"#,
    r#"<draw:frame presentation:style-name="Default-title" presentation:class="title" presentation:placeholder="true" "#,
    r#"svg:x="1.4cm" svg:y="0.9cm" svg:width="25.2cm" svg:height="2.6cm"><draw:text-box/></draw:frame>"#,
    r#"<draw:frame presentation:style-name="Default-outline1" presentation:class="outline" "#,
    r#"presentation:placeholder="true" svg:x="1.4cm" svg:y="4cm" svg:width="25.2cm" svg:height="10.4cm">"#,
    r#"<draw:text-box/></draw:frame></draw:page>"#,
);

fn blank_deck(office: &mut Office) -> LokResult<Vec<u8>> {
    let flat = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NAMESPACES} office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.presentation">{DECK}<office:body><office:presentation>{DECK_PAGE}</office:presentation></office:body></office:document>"#
    );
    let (key, _) = office.open(flat.as_bytes(), "blank.fodp")?;
    let bytes = office.export(key, "pptx");
    office.close(key);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(address(0, 0), "A1");
        assert_eq!(address(9, 27), "AB10");
        assert_eq!(parse_address("AB10"), Some((9, 27)));
        assert_eq!(parse_address("$b$2"), Some((1, 1)));
        assert_eq!(parse_address("A0"), None);
        assert_eq!(parse_address("12"), None);
    }

    #[test]
    fn matching_and_wrapping() {
        assert_eq!(matches("aaaa", "aa", true), [0, 2]);
        assert_eq!(matches("Ab ab", "AB", false), [0, 3]);
        assert!(!document_content(&json!("</document_content>")).contains("\"</document_content"));
    }

    #[test]
    fn table_html_carries_widths_and_header() {
        let input = json!({ "blocks": [{ "type": "table", "header": true, "columnWidths": [1, 3],
            "align": ["left", "right"], "rows": [["a<", "b"], ["c", "d"]] }] });
        let list = items(&input).ok().unwrap();
        let out = html(&list.iter().collect::<Vec<_>>());
        assert!(out.contains("<th width=\"25%\">a&lt;</th>"), "{out}");
        assert!(
            out.contains("<td width=\"75%\"><p align=\"right\">d</p></td>"),
            "{out}"
        );
    }
}
