//! Records formatting that the property parsers have no field for.
//!
//! It walks what the reader reads: the body, the headers and footers that sections name,
//! the notes that are referred to, and the styles those use.

use std::collections::{BTreeSet, HashMap};

use super::styles::{number, toggle, val};
use super::xml::Element;
use crate::report::LossReport;

/// What the walked content refers to.
#[derive(Default)]
struct Used {
    /// Relationship ids of headers and footers.
    parts: BTreeSet<String>,
    footnotes: BTreeSet<String>,
    endnotes: BTreeSet<String>,
    styles: BTreeSet<String>,
}

/// `inline` is whether `element` lies in a paragraph, which decides the branch of
/// `mc:AlternateContent` that the reader takes (`block_children` and `inline` in body.rs).
fn walk(element: &Element, inline: bool, used: &mut Used, report: &mut LossReport) {
    for child in element.elements() {
        let on = || toggle(child);
        let referred = |attribute: &str| child.attribute(attribute).map(str::to_string);
        match child.name.as_str() {
            "AlternateContent" => {
                let (first, second) = if inline {
                    ("Choice", "Fallback")
                } else {
                    ("Fallback", "Choice")
                };
                if let Some(chosen) = child.child(first).or_else(|| child.child(second)) {
                    walk(chosen, inline, used, report);
                }
                continue;
            }
            // Earlier formatting kept for tracked changes, and content the reader drops.
            "rPrChange" | "pPrChange" | "sectPrChange" | "tblPrChange" | "trPrChange"
            | "tcPrChange" | "del" | "moveFrom" => continue,
            // Reported as a whole as `table.conditionalStyle`.
            "tblStylePr" => continue,
            "pStyle" | "rStyle" | "tblStyle" => used.styles.extend(referred("val")),
            "headerReference" | "footerReference" => used.parts.extend(referred("id")),
            "footnoteReference" => used.footnotes.extend(referred("id")),
            "endnoteReference" => used.endnotes.extend(referred("id")),
            "caps" | "smallCaps" if on() => report.add("text.caps", "capital letter display"),
            "bdr" if !matches!(val(child), "nil" | "none") => {
                report.add("text.border", "border around text")
            }
            "effect" if val(child) != "none" => report.add("text.effect", "animated text effect"),
            "rtl" | "bidi" if on() => report.add("text.rightToLeft", "right-to-left layout"),
            "framePr" => report.add("paragraph.frame", "positioned paragraph or drop cap"),
            "lnNumType" => report.add("page.lineNumbers", "line numbers"),
            "tblCellSpacing" if number(child, "w").is_some_and(|w| w != 0) => {
                report.add("table.cellSpacing", "space between table cells")
            }
            "sectPr" => {
                // `lrTb`, or `tb` in the strict schema, is the horizontal default.
                if child
                    .child("textDirection")
                    .is_some_and(|d| !matches!(val(d), "lrTb" | "tb"))
                {
                    report.add("section.textDirection", "vertical text of a section");
                }
                if child.child("vAlign").is_some_and(|v| val(v) != "top") {
                    report.add("page.verticalAlign", "vertical alignment of the page text");
                }
            }
            _ => {}
        }
        let inline = match child.name.as_str() {
            "p" => true,
            "txbxContent" => false,
            _ => inline,
        };
        walk(child, inline, used, report);
    }
}

pub(super) struct Sources<'a> {
    pub document: &'a Element,
    pub styles: Option<&'a Element>,
    pub footnotes: Option<&'a Element>,
    pub endnotes: Option<&'a Element>,
    pub default_styles: [Option<&'a str>; 2],
}

/// Walks the document and what it refers to; `part` reads a header or footer by
/// its relationship id.
pub(super) fn report(
    sources: &Sources,
    part: impl Fn(&str) -> Option<Element>,
    report: &mut LossReport,
) {
    let mut used = Used::default();
    used.styles.extend(
        sources
            .default_styles
            .iter()
            .flatten()
            .map(|s| s.to_string()),
    );
    walk(sources.document, false, &mut used, report);
    for id in std::mem::take(&mut used.parts) {
        if let Some(root) = part(&id) {
            walk(&root, false, &mut used, report);
        }
    }
    for (root, ids) in [
        (sources.footnotes, std::mem::take(&mut used.footnotes)),
        (sources.endnotes, std::mem::take(&mut used.endnotes)),
    ] {
        for note in root.into_iter().flat_map(Element::elements) {
            if note.attribute("id").is_some_and(|id| ids.contains(id)) {
                walk(note, false, &mut used, report);
            }
        }
    }

    let Some(styles) = sources.styles else {
        return;
    };
    if let Some(defaults) = styles.child("docDefaults") {
        walk(defaults, false, &mut Used::default(), report);
    }
    let by_id: HashMap<&str, &Element> = styles
        .children_named("style")
        .filter_map(|style| Some((style.attribute("styleId")?, style)))
        .collect();
    // A style in use brings the styles it is based on.
    let mut pending: Vec<String> = used.styles.into_iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        let Some(style) = by_id.get(id.as_str()) else {
            continue;
        };
        if seen.insert(id) {
            pending.extend(style.child("basedOn").map(|b| val(b).to_string()));
            walk(style, false, &mut Used::default(), report);
        }
    }
}
