//! 차트 채우기: 그려지는 값(chartN.xml)과 "데이터 편집"이 여는 통합 문서를 함께 바꾼다.

use std::io::{Cursor, Read, Write};

use serde_json::{json, Value};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::xml::{self, escape, El, Node};

pub struct Data {
    categories: Vec<String>,
    series: Vec<(String, Vec<f64>)>,
}

/// 쌓는 계열끼리 가장 큰 값의 차이 한도(배).
const MAX_SPREAD: f64 = 200.0;
/// 항목·계열 이름의 글자 수 한도.
const MAX_LABEL: usize = 10;

impl Data {
    /// `{"categories": ["1분기", …], "series": [{"name": "온라인", "values": [2.1, …]}, …]}`
    pub fn read(value: &Value, series: usize, min: usize, max: usize) -> Result<Data, Vec<String>> {
        let mut bad = Vec::new();
        let label = |v: &Value, what: &str, bad: &mut Vec<String>| {
            let text = v.as_str().unwrap_or_default().trim().to_string();
            let n = text.chars().count();
            if n == 0 || n > MAX_LABEL {
                bad.push(format!("{what}: needs 1 to {MAX_LABEL} characters"));
            }
            text
        };
        let list = |key: &str| value[key].as_array().cloned().unwrap_or_default();
        let categories: Vec<String> = list("categories")
            .iter()
            .map(|v| label(v, "category", &mut bad))
            .collect();
        if categories.len() < min || categories.len() > max {
            bad.push(format!(
                "categories: {} items, needs {min} to {max}",
                categories.len()
            ));
        }
        let given = list("series");
        if given.len() != series {
            bad.push(format!(
                "series: {} given, needs exactly {series}",
                given.len()
            ));
        }
        let mut rows = Vec::new();
        for one in &given {
            let name = label(&one["name"], "series name", &mut bad);
            let raw = one["values"].as_array().cloned().unwrap_or_default();
            let values: Vec<f64> = raw
                .iter()
                .filter_map(Value::as_f64)
                .filter(|n| *n >= 0.0)
                .collect();
            if raw.len() != categories.len() || values.len() != raw.len() {
                bad.push(format!(
                    "series {name}: needs {} numbers of 0 or more",
                    categories.len()
                ));
            }
            rows.push((name, values));
        }
        // 계열은 한 막대에 쌓인다. 크기가 이만큼 다르면 단위가 다른 값(상자 수와 인원)이다.
        let peaks = || {
            rows.iter()
                .map(|(_, v)| v.iter().copied().fold(0.0, f64::max))
        };
        let largest = peaks().fold(0.0, f64::max);
        let smallest = peaks().filter(|n| *n > 0.0).fold(f64::INFINITY, f64::min);
        if smallest.is_finite() && largest > smallest * MAX_SPREAD {
            bad.push(
                "series: they are stacked into one bar, so they must be parts of one total in the same unit; \
                 split a single measure into the starting amount and the increase"
                    .into(),
            );
        }
        if bad.is_empty() {
            Ok(Data {
                categories,
                series: rows,
            })
        } else {
            Err(bad)
        }
    }

    pub fn blank(series: usize, items: usize) -> Value {
        let categories: Vec<String> = (1..=items).map(|i| format!("[항목 {i}]")).collect();
        let rows: Vec<Value> = (1..=series)
            .map(|i| json!({ "name": format!("[계열 {i}]"), "values": vec![1; items] }))
            .collect();
        json!({ "categories": categories, "series": rows })
    }

    /// 모든 값을 적을 수 있는 가장 짧은 표시 형식.
    fn format(&self) -> &'static str {
        let all = || self.series.iter().flat_map(|(_, v)| v);
        if all().all(|n| n.fract() == 0.0) {
            "#,##0"
        } else {
            "#,##0.0"
        }
    }

    pub fn fill_chart(&self, text: &str) -> Result<String, String> {
        let mut nodes = xml::parse(text)?;
        let mut at = 0;
        self.walk(&mut nodes, &mut at);
        if at == self.series.len() {
            Ok(xml::write(&nodes))
        } else {
            Err(format!("chart has {at} series, not {}", self.series.len()))
        }
    }

    fn walk(&self, nodes: &mut Vec<Node>, at: &mut usize) {
        // 견본 값에 맞춘 축의 끝은 새 값에 맞지 않는다. 지우면 여는 앱이 정한다.
        nodes.retain(|n| !matches!(n, Node::El(e) if e.name == "c:max"));
        for node in nodes {
            let Node::El(el) = node else { continue };
            if el.name == "c:ser" {
                if let Some((name, values)) = self.series.get(*at) {
                    self.fill_series(el, *at, name, values);
                }
                *at += 1;
            } else if el.name == "c:numFmt" {
                el.attrs = format!(" formatCode=\"{}\" sourceLinked=\"0\"", self.format());
            }
            self.walk(&mut el.kids, at);
        }
    }

    fn fill_series(&self, ser: &mut El, index: usize, name: &str, values: &[f64]) {
        let column = (b'B' + index as u8) as char;
        let last = self.categories.len() + 1;
        let points = |list: Vec<String>| {
            let pts: String = list
                .iter()
                .enumerate()
                .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
                .collect();
            format!("<c:ptCount val=\"{}\"/>{pts}", list.len())
        };
        let text = |reference: String, list: Vec<String>| {
            format!(
                "<c:strRef><c:f>{reference}</c:f><c:strCache>{}</c:strCache></c:strRef>",
                points(list)
            )
        };
        let parts = [
            ("tx", text(format!("Sheet1!${column}$1"), vec![escape(name)])),
            ("cat", text(format!("Sheet1!$A$2:$A${last}"), self.categories.iter().map(|c| escape(c)).collect())),
            (
                "val",
                format!(
                    "<c:numRef><c:f>Sheet1!${column}$2:${column}${last}</c:f><c:numCache><c:formatCode>{}</c:formatCode>{}</c:numCache></c:numRef>",
                    self.format(),
                    points(values.iter().map(f64::to_string).collect())
                ),
            ),
        ];
        for (part, body) in parts {
            if let Some(el) = ser.child_mut(part) {
                el.kids = xml::parse(&body).unwrap_or_default();
            }
        }
    }

    pub fn fill_book(&self, book: &[u8]) -> Result<Vec<u8>, String> {
        let cell = |at: String, v: &str| {
            format!(
                "<c r=\"{at}\" t=\"inlineStr\"><is><t>{}</t></is></c>",
                escape(v)
            )
        };
        let column = |i: usize| (b'B' + i as u8) as char;
        let head: String = self
            .series
            .iter()
            .enumerate()
            .map(|(i, (n, _))| cell(format!("{}1", column(i)), n))
            .collect();
        let rows: String = self
            .categories
            .iter()
            .enumerate()
            .map(|(r, c)| {
                let n = r + 2;
                let numbers: String = self
                    .series
                    .iter()
                    .enumerate()
                    .map(|(i, (_, v))| format!("<c r=\"{}{n}\"><v>{}</v></c>", column(i), v[r]))
                    .collect();
                format!("<row r=\"{n}\">{}{numbers}</row>", cell(format!("A{n}"), c))
            })
            .collect();
        let sheet = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\">{head}</row>{rows}</sheetData></worksheet>"
        );
        let fail = |e: &dyn std::fmt::Display| e.to_string();
        let mut zip = ZipArchive::new(Cursor::new(book)).map_err(|e| fail(&e))?;
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| fail(&e))?;
            let name = entry.name().map_err(|e| fail(&e))?.into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| fail(&e))?;
            if name == "xl/worksheets/sheet1.xml" {
                bytes = sheet.clone().into_bytes();
            }
            out.start_file(name, SimpleFileOptions::default())
                .map_err(|e| fail(&e))?;
            out.write_all(&bytes).map_err(|e| fail(&e))?;
        }
        Ok(out.finish().map_err(|e| fail(&e))?.into_inner())
    }
}
