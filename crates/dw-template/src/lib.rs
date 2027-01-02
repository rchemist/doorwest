//! 도어웨스트 템플릿 채우기.
//!
//! 템플릿은 칸 이름을 적어 둔 DOCX·PPTX다. 내용은 이름과 값으로 받고 모양은 템플릿이 정한다.
//!
//! | 템플릿에 적힌 것 | 값 |
//! |---|---|
//! | `{{title}}` | 글 한 줄. `*강조*`는 바로 뒤 조각 `{{title!}}`의 글자 모양으로 쓴다 |
//! | `{{todo[]}}` | 글 여러 개. 그 문단을 되풀이한다 |
//! | `{{items.0}}`, `{{items.1}}` … | 표의 줄 여러 개. 그 줄을 되풀이한다 |
//! | 차트(`part`) | 항목 이름과 계열의 값 |
//!
//! 칸마다 글자 수와 줄 수의 한도가 있고, 하나라도 넘으면 아무것도 쓰지 않고 모두 알린다.

mod chart;
mod xml;

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use xml::{El, Node};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Slot {
    pub name: String,
    /// 사람과 AI가 읽는 설명.
    pub label: String,
    #[serde(flatten)]
    pub kind: Kind,
    /// 비워도 되는 칸. 비우면 글이 없는 칸으로 남는다.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// 견본에 적힌 값. 미리 보기 그림과 같고, 그대로 베껴 온 값은 받지 않는다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// 글 한 줄, `max`자까지.
    Text {
        max: usize,
        /// 칸에 들어가는 너비(글자 크기의 배수). 숫자와 한글은 너비가 달라 글자 수만으로는 넘칠 수 있다.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
    },
    /// 글 여러 개, 각각 `max`자까지.
    Lines {
        max: usize,
        min_items: usize,
        max_items: usize,
    },
    /// 표의 줄 여러 개.
    Rows {
        columns: Vec<Column>,
        min_items: usize,
        max_items: usize,
        /// 템플릿이 그려진 줄 수. 적으면 줄 수가 달라도 표의 높이를 지킨다(PPTX).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        drawn: Option<usize>,
    },
    /// 차트. 계열 수는 템플릿이 정한다.
    Chart {
        part: String,
        series: usize,
        min_items: usize,
        max_items: usize,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Column {
    pub label: String,
    pub max: usize,
}

#[derive(Debug)]
pub enum Error {
    /// 값이 칸에 맞지 않는다. 고칠 것 전부.
    Values(Vec<String>),
    /// 템플릿 파일이 잘못됐다.
    File(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Values(list) => f.write_str(&list.join("\n")),
            Error::File(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

pub type Values = BTreeMap<String, Value>;

/// 강조 표시 `*`를 뺀 글자 수.
fn length(text: &str) -> usize {
    text.chars().filter(|c| *c != '*').count()
}

/// 글의 너비를 글자 크기의 배수로 어림한다(굵은 본고딕 기준).
fn em(text: &str) -> f64 {
    text.chars()
        .map(|c| match c {
            '*' => 0.0,
            ' ' | '.' | ',' | ':' | ';' | '\'' | '(' | ')' | '[' | ']' | '!' | '|' => 0.32,
            '%' | 'A'..='Z' | '@' | '&' => 0.9,
            '\0'..='\u{24f}' => 0.6,
            _ => 0.95,
        })
        .sum()
}

fn check_text(value: &Value, max: usize, what: &str, empty_ok: bool, bad: &mut Vec<String>) {
    let Some(text) = value.as_str() else {
        bad.push(format!("{what}: must be a string"));
        return;
    };
    let n = length(text);
    if n > max {
        bad.push(format!(
            "{what}: {n} characters, at most {max} fit. Shorten it."
        ));
    }
    if text.trim().is_empty() && !empty_ok {
        bad.push(format!("{what}: is empty"));
    }
    if text.contains(['\n', '\r']) {
        bad.push(format!("{what}: has a line break, write one line"));
    }
    if text.contains("{{") {
        bad.push(format!("{what}: must not contain {{{{"));
    }
}

fn items<'a>(
    value: &'a Value,
    min: usize,
    max: usize,
    what: &str,
    bad: &mut Vec<String>,
) -> &'a [Value] {
    let Some(list) = value.as_array() else {
        bad.push(format!("{what}: must be an array"));
        return &[];
    };
    if list.len() < min || list.len() > max {
        bad.push(format!(
            "{what}: {} items, needs {min} to {max}",
            list.len()
        ));
    }
    list
}

/// 값이 칸에 맞는지. 고칠 것을 모두 모아 돌려준다.
pub fn check(slots: &[Slot], values: &Values) -> Vec<String> {
    let mut bad = misfits(slots, values);
    for slot in slots {
        if let (Some(sample), Some(value)) = (&slot.sample, values.get(&slot.name)) {
            if copied(sample, value) {
                bad.push(format!(
                    "{}: repeats the sample of the template. Write the user's content.",
                    slot.name
                ));
            }
        }
    }
    bad
}

/// 견본의 글을 그대로 가져왔는지. "합계"처럼 짧은 말은 같을 수 있다.
fn copied(sample: &Value, value: &Value) -> bool {
    const LONG: usize = 12;
    match (sample, value) {
        (Value::String(a), Value::String(b)) => {
            length(a) >= LONG && a.replace('*', "") == b.replace('*', "")
        }
        (Value::Array(a), Value::Array(b)) => b.iter().any(|v| a.iter().any(|s| copied(s, v))),
        (Value::Object(_), Value::Object(_)) => sample == value,
        _ => false,
    }
}

fn misfits(slots: &[Slot], values: &Values) -> Vec<String> {
    let mut bad = Vec::new();
    for name in values.keys() {
        if !slots.iter().any(|s| &s.name == name) {
            bad.push(format!("{name}: no such slot"));
        }
    }
    for slot in slots {
        let name = &slot.name;
        let Some(value) = values.get(name) else {
            if !slot.optional {
                bad.push(format!("{name}: is missing ({})", slot.label));
            }
            continue;
        };
        match &slot.kind {
            Kind::Text { max, width } => {
                check_text(value, *max, name, slot.optional, &mut bad);
                let text = value.as_str().unwrap_or_default();
                if width.is_some_and(|w| em(text) > w) && length(text) <= *max {
                    bad.push(format!("{name}: too wide for its place. Shorten it."));
                }
            }
            Kind::Lines {
                max,
                min_items,
                max_items,
            } => {
                for (i, v) in items(value, *min_items, *max_items, name, &mut bad)
                    .iter()
                    .enumerate()
                {
                    check_text(v, *max, &format!("{name}[{i}]"), false, &mut bad);
                }
            }
            Kind::Rows {
                columns,
                min_items,
                max_items,
                ..
            } => {
                for (i, row) in items(value, *min_items, *max_items, name, &mut bad)
                    .iter()
                    .enumerate()
                {
                    let cells = row.as_array().map(Vec::as_slice).unwrap_or_default();
                    if cells.len() != columns.len() {
                        bad.push(format!(
                            "{name}[{i}]: must be an array of {} strings",
                            columns.len()
                        ));
                        continue;
                    }
                    for (cell, column) in cells.iter().zip(columns) {
                        check_text(
                            cell,
                            column.max,
                            &format!("{name}[{i}] {}", column.label),
                            true,
                            &mut bad,
                        );
                    }
                }
            }
            Kind::Chart {
                series,
                min_items,
                max_items,
                ..
            } => {
                if let Err(e) = chart::Data::read(value, *series, *min_items, *max_items) {
                    bad.extend(e.into_iter().map(|e| format!("{name}: {e}")));
                }
            }
        }
    }
    bad
}

/// 비워 둔 채 여는 모양: 칸마다 무엇을 적을지 짧게 적어 둔다.
pub fn blank(slots: &[Slot]) -> Values {
    // "3쪽 해설 1"처럼 쪽을 적은 설명은 화면에서는 쪽이 필요 없다.
    let hint = |label: &str, max: usize, width: Option<f64>| {
        let label = match label.split_once("쪽 ") {
            Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => rest,
            _ => label,
        };
        let text = format!("[{label}]");
        let fits = |t: &str| length(t) <= max && width.is_none_or(|w| em(t) <= w);
        Value::from(if fits(&text) {
            text
        } else {
            "○".repeat(max.min(2))
        })
    };
    slots
        .iter()
        .map(|slot| {
            let value = match &slot.kind {
                Kind::Text { max, width } => hint(&slot.label, *max, *width),
                Kind::Lines { max, min_items, .. } => {
                    vec![hint(&slot.label, *max, None); (*min_items).max(1)].into()
                }
                Kind::Rows {
                    columns,
                    min_items,
                    drawn,
                    ..
                } => {
                    let row: Value = columns
                        .iter()
                        .map(|c| hint(&c.label, c.max, None))
                        .collect();
                    vec![row; drawn.unwrap_or(*min_items).max(1)].into()
                }
                Kind::Chart {
                    series, min_items, ..
                } => chart::Data::blank(*series, *min_items),
            };
            (slot.name.clone(), value)
        })
        .collect()
}

/// 템플릿을 채운다. 값이 하나라도 맞지 않으면 아무것도 만들지 않는다.
pub fn fill(template: &[u8], slots: &[Slot], values: &Values) -> Result<Vec<u8>, Error> {
    let bad = misfits(slots, values);
    if !bad.is_empty() {
        return Err(Error::Values(bad));
    }
    let file = |e: &dyn std::fmt::Display| Error::File(e.to_string());
    let mut charts = BTreeMap::new();
    for slot in slots {
        if let (
            Kind::Chart {
                part,
                series,
                min_items,
                max_items,
            },
            Some(value),
        ) = (&slot.kind, values.get(&slot.name))
        {
            let data =
                chart::Data::read(value, *series, *min_items, *max_items).map_err(Error::Values)?;
            charts.insert(part.clone(), data);
        }
    }
    let drawn = slots
        .iter()
        .filter_map(|s| match s.kind {
            Kind::Rows { drawn: Some(n), .. } => Some((s.name.clone(), n)),
            _ => None,
        })
        .collect();
    let mut zip = ZipArchive::new(Cursor::new(template)).map_err(|e| file(&e))?;
    let mut parts = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| file(&e))?;
        let name = entry.name().map_err(|e| file(&e))?.into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| file(&e))?;
        parts.push((name, bytes));
    }
    // 차트마다 딸린 통합 문서("데이터 편집"이 여는 것)의 자리.
    let mut books = BTreeMap::new();
    for (part, data) in &charts {
        let (dir, name) = part.rsplit_once('/').ok_or_else(|| file(&"chart part"))?;
        let rels = format!("{dir}/_rels/{name}.rels");
        let rels = parts
            .iter()
            .find(|(n, _)| *n == rels)
            .ok_or_else(|| file(&"chart rels"))?;
        let rels = String::from_utf8_lossy(&rels.1);
        let target = rels
            .split("Target=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .find(|t| t.ends_with(".xlsx"))
            .and_then(|t| t.rsplit('/').next())
            .ok_or_else(|| file(&"chart workbook"))?;
        books.insert(format!("/embeddings/{target}"), data);
    }
    let mut out = ZipWriter::new(Cursor::new(Vec::with_capacity(template.len())));
    for (name, bytes) in parts {
        let body = if let Some(data) = charts.get(&name) {
            let text = String::from_utf8(bytes).map_err(|e| file(&e))?;
            data.fill_chart(&text).map_err(|e| file(&e))?.into_bytes()
        } else if let Some((_, data)) = books.iter().find(|(tail, _)| name.ends_with(tail.as_str()))
        {
            data.fill_book(&bytes).map_err(|e| file(&e))?
        } else if name.ends_with(".xml") && bytes.windows(2).any(|w| w == b"{{") {
            let text = String::from_utf8(bytes).map_err(|e| file(&e))?;
            let mut nodes = xml::parse(&text).map_err(|e| file(&e))?;
            let fill = Fill {
                values,
                drawn: &drawn,
            };
            fill.nodes(&mut nodes);
            let text = xml::write(&nodes);
            if let Some(at) = text.find("{{") {
                let left: String = text[at..].chars().take(40).collect();
                return Err(Error::File(format!("{name}: slot not described: {left}")));
            }
            text.into_bytes()
        } else {
            bytes
        };
        out.start_file(name, SimpleFileOptions::default())
            .map_err(|e| file(&e))?;
        out.write_all(&body).map_err(|e| file(&e))?;
    }
    Ok(out.finish().map_err(|e| file(&e))?.into_inner())
}

/// 글에서 `{{` 다음의 이름을 `end`(예: `[]}}`, `.0}}`)까지 찾는다.
fn token<'a>(text: &'a str, end: &str) -> Option<&'a str> {
    let stop = text.find(end)?;
    let start = text[..stop].rfind("{{")? + 2;
    Some(&text[start..stop])
}

struct Fill<'a> {
    values: &'a Values,
    drawn: &'a BTreeMap<String, usize>,
}

impl Fill<'_> {
    fn nodes(&self, nodes: &mut Vec<Node>) {
        let mut i = 0;
        while i < nodes.len() {
            let Node::El(el) = &mut nodes[i] else {
                i += 1;
                continue;
            };
            let row = el.local() == "tr";
            let repeat = match el.local() {
                "tr" => token(&el.text(), ".0}}").map(str::to_string),
                "p" => token(&el.text(), "[]}}").map(str::to_string),
                _ => None,
            };
            if let Some(name) = repeat {
                let list = self
                    .values
                    .get(&name)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if let Some(drawn) = self.drawn.get(&name).filter(|_| row) {
                    scale_height(el, *drawn, list.len());
                }
                let filled: Vec<Node> = list
                    .iter()
                    .map(|item| Node::El(self.repeated(el, &name, item)))
                    .collect();
                let n = filled.len();
                nodes.splice(i..=i, filled);
                i += n;
                continue;
            }
            self.nodes(&mut el.kids);
            if el.local() == "p" {
                fill_runs(el, self.values);
            }
            i += 1;
        }
    }

    /// 되풀이할 줄이나 문단 하나.
    fn repeated(&self, el: &El, name: &str, item: &Value) -> El {
        let mut one = el.clone();
        let values: Values = match item.as_array() {
            Some(cells) => cells
                .iter()
                .enumerate()
                .map(|(k, v)| (format!("{name}.{k}"), v.clone()))
                .collect(),
            None => [(format!("{name}[]"), item.clone())].into(),
        };
        Fill {
            values: &values,
            drawn: self.drawn,
        }
        .nodes(&mut one.kids);
        if one.local() == "p" {
            fill_runs(&mut one, &values);
        }
        one
    }
}

/// `<a:tr h="…">`의 높이를 줄 수에 맞춰 나눈다.
fn scale_height(row: &mut El, drawn: usize, now: usize) {
    let Some(at) = row.attrs.find(" h=\"").map(|i| i + 4) else {
        return;
    };
    let Some(len) = row.attrs[at..].find('"') else {
        return;
    };
    if let (Ok(h), true) = (row.attrs[at..at + len].parse::<usize>(), now > 0) {
        row.attrs
            .replace_range(at..at + len, &(h * drawn / now).to_string());
    }
}

/// 문단의 조각들을 채운다. `{{이름}}` 조각은 값으로, 바로 뒤 `{{이름!}}` 조각은 강조한 부분으로 바뀐다.
fn fill_runs(p: &mut El, values: &Values) {
    let mut out = Vec::with_capacity(p.kids.len());
    let mut kids = std::mem::take(&mut p.kids).into_iter().peekable();
    while let Some(kid) = kids.next() {
        let Node::El(run) = kid else {
            out.push(kid);
            continue;
        };
        let text = run.text();
        let name = token(&text, "}}").map(str::to_string);
        let (Some(name), "r") = (name, run.local()) else {
            out.push(Node::El(run));
            continue;
        };
        let mark = format!("{{{{{name}!}}}}");
        let strong = match kids.peek() {
            Some(Node::El(next)) if next.local() == "r" && next.text() == mark => match kids.next()
            {
                Some(Node::El(next)) => Some(next),
                _ => None,
            },
            _ => None,
        };
        // 비워 둔 칸(optional)은 빈 글이 된다.
        let value = values
            .get(&name)
            .and_then(Value::as_str)
            .unwrap_or_default();
        let whole = text.replace(&format!("{{{{{name}}}}}"), value);
        let whole = fill_rest(whole, values);
        for (k, part) in whole.split('*').enumerate() {
            if part.is_empty() && !(k == 0 && !whole.contains('*')) {
                continue;
            }
            let style = match &strong {
                Some(s) if k % 2 == 1 => s,
                _ => &run,
            };
            let mut one = style.clone();
            set_text(&mut one, part);
            out.push(Node::El(one));
        }
    }
    p.kids = out;
}

/// 한 조각에 칸이 둘 이상이면 나머지도 채운다(강조 표시는 쓰지 않는다).
fn fill_rest(mut text: String, values: &Values) -> String {
    while let Some(name) = token(&text, "}}").map(str::to_string) {
        let Some(value) = values.get(&name).and_then(Value::as_str) else {
            break;
        };
        text = text.replace(&format!("{{{{{name}}}}}"), &value.replace('*', ""));
    }
    text
}

fn set_text(run: &mut El, text: &str) {
    if let Some(t) = run.child_mut("t") {
        t.kids = vec![Node::Text(xml::escape(text))];
        if t.name == "w:t" {
            t.attrs = " xml:space=\"preserve\"".into();
        }
    }
}
