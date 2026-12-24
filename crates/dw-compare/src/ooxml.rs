//! OOXML packages: DOCX and PPTX become paragraph and cell sequences; XLSX has its own grid
//! comparison.

use std::collections::{HashMap, HashSet};

use crate::package::{self, Package};
use crate::units::{self, clean, Collector, Unit};
use crate::xml::{self, Element};
use crate::{xlsx, Area, Error, ErrorCode, Kind, Place, Version};

/// Returns whether the two files hold the same content.
pub fn compare(old: &[u8], new: &[u8], kind: Kind, out: &mut Collector) -> Result<bool, Error> {
    let a = open(old).map_err(|e| e.of(Version::Old))?;
    let b = open(new).map_err(|e| e.of(Version::New))?;
    match kind {
        Kind::Xlsx => {
            let x = xlsx::read(&a).map_err(|e| e.of(Version::Old))?;
            let y = xlsx::read(&b).map_err(|e| e.of(Version::New))?;
            xlsx::compare(&x, &y, out);
        }
        _ => {
            let read = if kind == Kind::Docx { docx } else { pptx };
            let x = read(&a).map_err(|e| e.of(Version::Old))?;
            let y = read(&b).map_err(|e| e.of(Version::New))?;
            units::compare(&x, &y, out);
        }
    }
    Ok(a.same_content(&b))
}

fn open(data: &[u8]) -> Result<Package, Error> {
    // A password-protected OOXML file is a compound file around the encrypted package.
    if package::is_cfb(data) {
        return Err(Error::new(ErrorCode::Encrypted, "compound file"));
    }
    if !package::is_zip(data) {
        return Err(Error::broken("not a ZIP package"));
    }
    Package::open(data)
}

pub fn part(package: &Package, name: &str) -> Result<Option<Element>, Error> {
    package.bytes(name).map(xml::parse).transpose()
}

pub fn required(package: &Package, name: &str) -> Result<Element, Error> {
    part(package, name)?.ok_or_else(|| Error::new(ErrorCode::WrongKind, format!("no {name}")))
}

/// Relationships of `name`: id to (type's last segment, package path).
pub fn relations(
    package: &Package,
    name: &str,
) -> Result<HashMap<String, (String, String)>, Error> {
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
    let mut out = HashMap::new();
    let Some(root) = part(package, &format!("{folder}/_rels/{file}.rels"))? else {
        return Ok(out);
    };
    for item in root.named("Relationship") {
        let (Some(id), Some(target)) = (item.attr("Id"), item.attr("Target")) else {
            continue;
        };
        if item.attr("TargetMode") == Some("External") {
            continue;
        }
        let joined = match target.strip_prefix('/') {
            Some(absolute) => absolute.to_string(),
            None => format!("{folder}/{target}"),
        };
        let mut path: Vec<&str> = Vec::new();
        for segment in joined.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    path.pop();
                }
                other => path.push(other),
            }
        }
        let kind = item.attr("Type").unwrap_or_default();
        let kind = kind.rsplit('/').next().unwrap_or_default();
        out.insert(id.to_string(), (kind.to_string(), path.join("/")));
    }
    Ok(out)
}

fn number(value: Option<&str>) -> Option<usize> {
    value.and_then(|v| v.parse().ok())
}

/// Walks the block content of a WordprocessingML or DrawingML tree.
struct Walker {
    units: Vec<Unit>,
    tables: usize,
    /// The place new units are based on.
    base: Place,
    paragraph: usize,
}

impl Walker {
    fn new() -> Self {
        Self {
            units: Vec::new(),
            tables: 0,
            base: Place::default(),
            paragraph: 0,
        }
    }

    fn start(&mut self, base: Place) {
        self.base = base;
        self.paragraph = 0;
    }

    fn push(&mut self, text: &str, place: Place) {
        let text = clean(text);
        if !text.is_empty() || place.table.is_some() {
            self.units.push(Unit { text, place });
        }
    }

    /// Paragraphs and tables below `element`, in order.
    fn blocks(&mut self, element: &Element) {
        for child in &element.children {
            match child.name.as_str() {
                "p" => {
                    self.paragraph += 1;
                    let place = Place {
                        paragraph: Some(self.paragraph),
                        ..self.base.clone()
                    };
                    let mut text = String::new();
                    let mut boxes = Vec::new();
                    inline(child, &mut text, &mut boxes);
                    self.push(&text, place);
                    self.boxes(&boxes);
                    // A section ends with the paragraph that carries its properties.
                    if child
                        .child("pPr")
                        .is_some_and(|p| p.child("sectPr").is_some())
                    {
                        if let Some(section) = &mut self.base.section {
                            *section += 1;
                            self.paragraph = 0;
                        }
                    }
                }
                "tbl" => self.table(child),
                // The fallback repeats the choice for older readers.
                "Fallback" | "del" | "moveFrom" => {}
                "txBody" => self.blocks(child),
                _ => self.blocks(child),
            }
        }
    }

    fn boxes(&mut self, boxes: &[&Element]) {
        for content in boxes {
            let (base, paragraph) = (self.base.clone(), self.paragraph);
            self.start(Place {
                area: Area::TextBox,
                section: base.section,
                slide: base.slide,
                ..Default::default()
            });
            self.blocks(content);
            (self.base, self.paragraph) = (base, paragraph);
        }
    }

    fn table(&mut self, table: &Element) {
        self.tables += 1;
        let number_of_table = self.tables;
        let mut rows = Vec::new();
        table.all("tr", &mut rows);
        for (r, row) in rows.iter().enumerate() {
            let mut cells = Vec::new();
            row.all("tc", &mut cells);
            let mut column = row
                .child("trPr")
                .and_then(|p| number(p.child("gridBefore")?.attr("val")))
                .unwrap_or(0)
                .min(1000);
            for cell in cells {
                let properties = cell.child("tcPr");
                // DOCX writes a spanned cell once; DrawingML also writes the covered ones.
                let span = properties
                    .and_then(|p| number(p.child("gridSpan")?.attr("val")))
                    .unwrap_or(1)
                    .clamp(1, 1000);
                let continues = properties
                    .and_then(|p| p.child("vMerge"))
                    .is_some_and(|m| m.attr("val") != Some("restart"));
                let covered = cell.attr("hMerge").is_some() || cell.attr("vMerge").is_some();
                let at = Place {
                    table: Some(number_of_table),
                    row: Some(r + 1),
                    column: Some(column + 1),
                    ..self.base.clone()
                };
                column += span;
                if covered {
                    continue;
                }
                let mut lines = Vec::new();
                let mut boxes = Vec::new();
                let mut nested = Vec::new();
                cell_content(cell, &mut lines, &mut boxes, &mut nested);
                let text = lines.join("\n");
                if !(continues && text.is_empty()) {
                    self.push(&text, at);
                }
                self.boxes(&boxes);
                for inner in nested {
                    self.table(inner);
                }
            }
        }
    }
}

fn cell_content<'a>(
    element: &'a Element,
    lines: &mut Vec<String>,
    boxes: &mut Vec<&'a Element>,
    tables: &mut Vec<&'a Element>,
) {
    for child in &element.children {
        match child.name.as_str() {
            "p" => {
                let mut text = String::new();
                inline(child, &mut text, boxes);
                lines.push(text);
            }
            "tbl" => tables.push(child),
            "Fallback" | "del" | "moveFrom" | "tcPr" => {}
            _ => cell_content(child, lines, boxes, tables),
        }
    }
}

/// The text of one paragraph. Text boxes anchored in it are collected, not inlined; deleted
/// (tracked) text is not part of the document.
fn inline<'a>(element: &'a Element, text: &mut String, boxes: &mut Vec<&'a Element>) {
    for child in &element.children {
        match child.name.as_str() {
            "t" => text.push_str(&child.text),
            "tab" => text.push('\t'),
            "br" | "cr" => text.push('\n'),
            "noBreakHyphen" => text.push('-'),
            "txbxContent" => boxes.push(child),
            // A slide number follows the slide, not an edit.
            "fld" if child.attr("type") == Some("slidenum") => {}
            "Fallback" | "del" | "moveFrom" | "pPr" | "rPr" => {}
            _ => inline(child, text, boxes),
        }
    }
}

fn docx(package: &Package) -> Result<Vec<Unit>, Error> {
    let document = required(package, "word/document.xml")?;
    let mut walker = Walker::new();
    let mut others: Vec<(String, String)> = relations(package, "word/document.xml")?
        .into_values()
        .collect();
    // `header2` before `header10`.
    others.sort_by_key(|(_, path)| (path.len(), path.clone()));
    let stories = |walker: &mut Walker, wanted: &str, area: Area| -> Result<(), Error> {
        for (_, path) in others.iter().filter(|(kind, _)| kind == wanted) {
            if let Some(root) = part(package, path)? {
                walker.start(Place {
                    area,
                    ..Default::default()
                });
                walker.blocks(&root);
            }
        }
        Ok(())
    };
    stories(&mut walker, "header", Area::Header)?;
    walker.start(Place {
        section: Some(1),
        ..Default::default()
    });
    if let Some(body) = document.child("body") {
        walker.blocks(body);
    }
    stories(&mut walker, "footer", Area::Footer)?;
    stories(&mut walker, "footnotes", Area::Footnote)?;
    stories(&mut walker, "endnotes", Area::Endnote)?;
    stories(&mut walker, "comments", Area::Comment)?;
    Ok(walker.units)
}

fn pptx(package: &Package) -> Result<Vec<Unit>, Error> {
    let presentation = required(package, "ppt/presentation.xml")?;
    let rels = relations(package, "ppt/presentation.xml")?;
    let mut walker = Walker::new();
    // A slide has one entry; a list repeating one large slide would fill the memory.
    let mut seen = HashSet::new();
    let slides = presentation
        .child("sldIdLst")
        .into_iter()
        .flat_map(|list| list.named("sldId"))
        .filter_map(|id| rels.get(id.attr("r:id")?))
        .filter(|(_, path)| seen.insert(path.as_str()));
    for (index, (_, path)) in slides.enumerate() {
        let base = |area| Place {
            area,
            slide: Some(index + 1),
            ..Default::default()
        };
        walker.start(base(Area::Slide));
        walker.blocks(&required(package, path)?);
        let mut linked: Vec<(String, String)> = relations(package, path)?.into_values().collect();
        linked.sort();
        for (kind, target) in linked {
            let area = match kind.as_str() {
                "diagramData" => Area::Slide,
                "notesSlide" => Area::Notes,
                "comments" => Area::Comment,
                _ => continue,
            };
            if let Some(root) = part(package, &target)? {
                walker.start(base(area));
                walker.blocks(&root);
            }
        }
    }
    Ok(walker.units)
}
