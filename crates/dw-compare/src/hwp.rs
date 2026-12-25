//! HWP and HWPX, parsed by rhwp. Every place that holds text is walked, including text boxes,
//! notes, headers and master pages.

use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::{Caption, DrawingObjAttr, ShapeObject};

use crate::units::{self, clean, Collector, Unit};
use crate::{package, Area, Error, ErrorCode, Place, Version};

/// Nesting of tables, boxes and notes followed.
const MAX_DEPTH: usize = 32;
/// Documents with more body paragraphs are not laid out for page numbers.
const MAX_PAGED_PARAGRAPHS: usize = 3000;

/// Returns whether the two files hold the same content.
pub fn compare(
    old: &[u8],
    new: &[u8],
    password: Option<&str>,
    pages: bool,
    out: &mut Collector,
) -> Result<bool, Error> {
    let a = parse(old, password).map_err(|e| e.of(Version::Old))?;
    let b = parse(new, password).map_err(|e| e.of(Version::New))?;
    units::compare(&walk(&a), &walk(&b), out);
    let same = if package::is_zip(old) && package::is_zip(new) {
        package::Package::open(old)?.same_content(&package::Package::open(new)?)
    } else if package::is_cfb(old) && package::is_cfb(new) {
        match (package::cfb_streams(old), package::cfb_streams(new)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    } else {
        false
    };
    let paragraphs: usize = b.sections.iter().map(|s| s.paragraphs.len()).sum();
    if pages && !out.is_empty() && paragraphs <= MAX_PAGED_PARAGRAPHS {
        add_pages(new, password, out);
    }
    Ok(same)
}

fn parse(data: &[u8], password: Option<&str>) -> Result<Document, Error> {
    if package::is_zip(data) {
        // Applies the unpacking limits before rhwp reads the package.
        let package = package::Package::open(data)?;
        if !package.parts.keys().any(|n| n.starts_with("Contents/")) {
            return Err(Error::new(ErrorCode::WrongKind, "not an HWPX package"));
        }
    }
    use rhwp::parser::ParseError;
    // The password is only tried on a file that asks for one.
    let parsed = match (rhwp::parser::parse_document(data), password) {
        (Err(ParseError::EncryptedDocument), Some(password)) => {
            rhwp::parser::parse_document_with_password(data, password.as_bytes())
        }
        (parsed, _) => parsed,
    };
    let document = parsed.map_err(|e| {
        let code = match e {
            ParseError::EncryptedDocument | ParseError::CryptoError(_) => ErrorCode::Encrypted,
            _ => ErrorCode::Broken,
        };
        Error::new(code, e.to_string())
    })?;
    if document.sections.is_empty() {
        return Err(Error::new(ErrorCode::Broken, "no sections"));
    }
    Ok(document)
}

/// A failure here only costs the page numbers.
fn add_pages(data: &[u8], password: Option<&str>, out: &mut Collector) {
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        use rhwp::document_core::DocumentCore;
        let core = DocumentCore::from_bytes(data)
            .ok()
            .or_else(|| DocumentCore::from_bytes_with_password(data, password?.as_bytes()).ok())?;
        let mut pages = std::collections::HashMap::new();
        let mut result = Vec::new();
        for change in out.changes_mut().iter() {
            // Removed text has no position in the newer version.
            let place = &change.place;
            let at = (change.new.is_some() && place.area == Area::Body)
                .then_some(())
                .and_then(|()| Some((place.section? - 1, place.paragraph? - 1)));
            result.push(at.and_then(|at| {
                *pages.entry(at).or_insert_with(|| {
                    let json = core.get_page_of_position_native(at.0, at.1).ok()?;
                    let value: serde_json::Value = serde_json::from_str(&json).ok()?;
                    Some(value.get("page")?.as_u64()? as usize + 1)
                })
            }));
        }
        Some(result)
    }));
    if let Ok(Some(pages)) = found {
        for (change, page) in out.changes_mut().iter_mut().zip(pages) {
            change.place.page = page;
        }
    }
}

struct Walker {
    units: Vec<Unit>,
    tables: usize,
}

fn walk(document: &Document) -> Vec<Unit> {
    let mut walker = Walker {
        units: Vec::new(),
        tables: 0,
    };
    for (s, section) in document.sections.iter().enumerate() {
        let base = Place {
            section: Some(s + 1),
            ..Default::default()
        };
        for page in &section.section_def.master_pages {
            walker.story(&page.paragraphs, Area::MasterPage, &base, 0);
        }
        for (p, paragraph) in section.paragraphs.iter().enumerate() {
            let place = Place {
                paragraph: Some(p + 1),
                ..base.clone()
            };
            walker.paragraph(paragraph, &place, 0);
        }
    }
    walker.units
}

impl Walker {
    fn push(&mut self, text: &str, place: Place) {
        let text = clean(text);
        // An empty paragraph is spacing, not text; an empty cell still holds its position.
        if !text.is_empty() || place.table.is_some() {
            self.units.push(Unit { text, place });
        }
    }

    fn paragraph(&mut self, paragraph: &Paragraph, place: &Place, depth: usize) {
        self.push(&paragraph.text, place.clone());
        self.controls(paragraph, place, depth);
    }

    /// The paragraphs of a header, note or box. Page and section stay those of the anchor.
    fn story(&mut self, paragraphs: &[Paragraph], area: Area, anchor: &Place, depth: usize) {
        for (p, paragraph) in paragraphs.iter().enumerate() {
            let place = Place {
                area,
                section: anchor.section,
                paragraph: Some(p + 1),
                ..Default::default()
            };
            self.paragraph(paragraph, &place, depth);
        }
    }

    fn controls(&mut self, paragraph: &Paragraph, place: &Place, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        let depth = depth + 1;
        for control in &paragraph.controls {
            match control {
                Control::Table(table) => {
                    self.tables += 1;
                    let number = self.tables;
                    self.caption(table.caption.as_ref(), place, depth);
                    for cell in &table.cells {
                        let at = Place {
                            table: Some(number),
                            row: Some(cell.row as usize + 1),
                            column: Some(cell.col as usize + 1),
                            ..place.clone()
                        };
                        let text: Vec<&str> =
                            cell.paragraphs.iter().map(|p| p.text.as_str()).collect();
                        self.push(&text.join("\n"), at.clone());
                        for inner in &cell.paragraphs {
                            self.controls(inner, &at, depth);
                        }
                    }
                }
                Control::Header(h) => self.story(&h.paragraphs, Area::Header, place, depth),
                Control::Footer(f) => self.story(&f.paragraphs, Area::Footer, place, depth),
                Control::Footnote(f) => self.story(&f.paragraphs, Area::Footnote, place, depth),
                Control::Endnote(e) => self.story(&e.paragraphs, Area::Endnote, place, depth),
                Control::HiddenComment(c) => self.story(&c.paragraphs, Area::Comment, place, depth),
                Control::Field(f) => self.story(&f.memo_paragraphs, Area::Comment, place, depth),
                Control::Shape(shape) => self.shape(shape, place, depth),
                Control::Picture(p) => self.caption(p.caption.as_ref(), place, depth),
                Control::Equation(e) => self.push(&e.script, in_area(place, Area::Equation)),
                Control::Ruby(r) => self.push(&r.ruby_text, in_area(place, Area::Body)),
                Control::Form(f) => {
                    self.push(&f.caption, in_area(place, Area::TextBox));
                    self.push(&f.text, in_area(place, Area::TextBox));
                }
                _ => {}
            }
        }
    }

    fn shape(&mut self, shape: &ShapeObject, place: &Place, depth: usize) {
        let drawing: &DrawingObjAttr = match shape {
            ShapeObject::Line(s) => &s.drawing,
            ShapeObject::Rectangle(s) => &s.drawing,
            ShapeObject::Ellipse(s) => &s.drawing,
            ShapeObject::Arc(s) => &s.drawing,
            ShapeObject::Polygon(s) => &s.drawing,
            ShapeObject::Curve(s) => &s.drawing,
            ShapeObject::Chart(s) => {
                self.caption(s.caption.as_ref(), place, depth);
                &s.drawing
            }
            ShapeObject::Ole(s) => {
                self.caption(s.caption.as_ref(), place, depth);
                &s.drawing
            }
            ShapeObject::Picture(p) => return self.caption(p.caption.as_ref(), place, depth),
            ShapeObject::Group(group) => {
                self.caption(group.caption.as_ref(), place, depth);
                if depth < MAX_DEPTH {
                    for child in &group.children {
                        self.shape(child, place, depth + 1);
                    }
                }
                return;
            }
        };
        if let Some(text_box) = &drawing.text_box {
            self.story(&text_box.paragraphs, Area::TextBox, place, depth);
        }
        self.caption(drawing.caption.as_ref(), place, depth);
    }

    fn caption(&mut self, caption: Option<&Caption>, place: &Place, depth: usize) {
        if let Some(caption) = caption {
            self.story(&caption.paragraphs, Area::Caption, place, depth);
        }
    }
}

fn in_area(place: &Place, area: Area) -> Place {
    Place {
        area,
        section: place.section,
        paragraph: place.paragraph,
        ..Default::default()
    }
}
