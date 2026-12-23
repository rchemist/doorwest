//! Editing: editable spots, `set_text`, `replace_all`, `save`, `commit`.
//!
//! Edits are byte-range patches on the original part bytes (ranges come from the parse). Nothing
//! the engine does not model is ever re-serialized, so unknown elements, extension lists and
//! alternate content survive by construction. Untouched package entries are copied compressed.

use std::collections::BTreeSet;

use crate::deck::Deck;
use crate::err;
use crate::error::{Error, Result};
use crate::model::shape::{FrameContent, Shape, Span, Xfrm};
use crate::model::text::{Paragraph, RunKind, TextBody};
use crate::xml;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotKind {
    /// A paragraph of a top-level text shape.
    Shape,
    /// A paragraph of a shape directly inside a top-level group.
    GroupChild,
    /// A whole table cell (one line per paragraph).
    Cell,
}

/// One thing the user can edit.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    /// Opaque id: `<slide part>#<cNvPr id>/p<n>` or `.../c<row>,<col>`.
    pub id: String,
    pub kind: SpotKind,
    pub slide: usize,
    pub shape_id: u32,
    pub shape_name: String,
    pub text: String,
    /// Field or math inside: `set_text` refuses.
    pub locked: bool,
    /// Own transform of the shape or frame as written (group-relative for `GroupChild`).
    pub xfrm: Option<Xfrm>,
    /// Table cell position.
    pub cell: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceResult {
    pub count: usize,
    pub changed_slides: Vec<usize>,
}

struct Edit {
    span: Span,
    text: String,
}

enum Target {
    Para(usize),
    Cell(usize, usize),
}

fn parse_id(id: &str) -> Result<(&str, u32, Target)> {
    let bad = || Error::new(format!("edit: bad spot id {id}"));
    let (part, rest) = id.split_once('#').ok_or_else(bad)?;
    let (sid, tgt) = rest.split_once('/').ok_or_else(bad)?;
    let shape_id = sid.parse::<u32>().map_err(|_| bad())?;
    let target = if let Some(n) = tgt.strip_prefix('p') {
        Target::Para(n.parse().map_err(|_| bad())?)
    } else if let Some(rc) = tgt.strip_prefix('c') {
        let (r, c) = rc.split_once(',').ok_or_else(bad)?;
        Target::Cell(r.parse().map_err(|_| bad())?, c.parse().map_err(|_| bad())?)
    } else {
        return Err(bad());
    };
    Ok((part, shape_id, target))
}

/// Element name (`a:t`) written at `start` (`<`) in `src`.
fn qname_at(src: &[u8], start: usize) -> &str {
    let rest = &src[start + 1..];
    let end = rest
        .iter()
        .position(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/'))
        .unwrap_or(rest.len());
    std::str::from_utf8(&rest[..end]).unwrap_or("")
}

fn prefix_of(qname: &str) -> &str {
    qname.split_once(':').map(|(p, _)| p).unwrap_or("")
}

fn tag(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.to_string()
    } else {
        format!("{prefix}:{local}")
    }
}

fn slice(src: &[u8], s: Span) -> &[u8] {
    &src[s.start..s.end]
}

fn apply_edits(src: &[u8], mut edits: Vec<Edit>) -> Result<Vec<u8>> {
    edits.sort_by_key(|e| std::cmp::Reverse(e.span.start));
    let mut out = src.to_vec();
    let mut limit = usize::MAX;
    for e in &edits {
        if e.span.end > limit || e.span.start > e.span.end || e.span.end > src.len() {
            return err!("edit: overlapping or out-of-range patch");
        }
        out.splice(e.span.start..e.span.end, e.text.bytes());
        limit = e.span.start;
    }
    Ok(out)
}

/// `<a:rPr .../>` for new runs: the first text run's, else the paragraph's `endParaRPr` renamed.
fn run_props_xml(src: &[u8], p: &Paragraph, pfx: &str) -> String {
    if let Some(s) = p
        .runs
        .iter()
        .find(|r| r.kind == RunKind::Text)
        .and_then(|r| r.props_span)
    {
        return String::from_utf8_lossy(slice(src, s)).into_owned();
    }
    if let Some(s) = p.end_props_span {
        let raw = String::from_utf8_lossy(slice(src, s)).into_owned();
        let from = tag(pfx, "endParaRPr");
        let to = tag(pfx, "rPr");
        let mut out = raw.replacen(&from, &to, 1);
        if let Some(i) = out.rfind(&from) {
            out.replace_range(i..i + from.len(), &to);
        }
        return out;
    }
    String::new()
}

fn runs_xml(text: &str, rpr: &str, pfx: &str) -> String {
    let (r, t, br) = (tag(pfx, "r"), tag(pfx, "t"), tag(pfx, "br"));
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            if rpr.is_empty() {
                out.push_str(&format!("<{br}/>"));
            } else {
                out.push_str(&format!("<{br}>{rpr}</{br}>"));
            }
        }
        if !line.is_empty() {
            out.push_str(&format!(
                "<{r}>{rpr}<{t}>{}</{t}></{r}>",
                xml::escape_text(line)
            ));
        }
    }
    out
}

/// Patches that give paragraph `p` the new `text`.
fn para_edits(src: &[u8], p: &Paragraph, text: &str) -> Result<Vec<Edit>> {
    if p.locked {
        return err!("edit: paragraph is locked (field or formula)");
    }
    let pfx = prefix_of(qname_at(src, p.span.start)).to_string();
    let has_br = p.runs.iter().any(|r| r.kind == RunKind::Break);
    let first = p.runs.iter().find(|r| r.kind == RunKind::Text);
    let simple =
        !has_br && !text.contains('\n') && first.map(|r| r.t_span.is_some()).unwrap_or(false);
    if simple {
        // Keep the run structure: all text goes into the first run, the other runs become empty.
        let mut edits = Vec::new();
        let mut done = false;
        for r in p.runs.iter().filter(|r| r.kind == RunKind::Text) {
            let Some(ts) = r.t_span else { continue };
            let name = qname_at(src, ts.start).to_string();
            let body = if done {
                String::new()
            } else {
                xml::escape_text(text)
            };
            let current = if done { "" } else { text };
            if r.text != current {
                edits.push(Edit {
                    span: ts,
                    text: format!("<{name}>{body}</{name}>"),
                });
            }
            done = true;
        }
        return Ok(edits);
    }
    // Rebuild: one run (or several lines joined by breaks) with the first run's formatting.
    let rpr = run_props_xml(src, p, &pfx);
    let new = runs_xml(text, &rpr, &pfx);
    let content_runs: Vec<_> = p.runs.iter().collect();
    if let (Some(a), Some(b)) = (content_runs.first(), content_runs.last()) {
        return Ok(vec![Edit {
            span: Span {
                start: a.span.start,
                end: b.span.end,
            },
            text: new,
        }]);
    }
    let self_closing = p.span.end >= 2 && &src[p.span.end - 2..p.span.end] == b"/>";
    if self_closing {
        let pp = tag(&pfx, "p");
        let props = p
            .props_span
            .map(|s| String::from_utf8_lossy(slice(src, s)).into_owned())
            .unwrap_or_default();
        return Ok(vec![Edit {
            span: p.span,
            text: format!("<{pp}>{props}{new}</{pp}>"),
        }]);
    }
    let at = p.end_props_span.map(|s| s.start).unwrap_or(p.inner.end);
    Ok(vec![Edit {
        span: Span { start: at, end: at },
        text: new,
    }])
}

/// Patches that give a table cell the new multi-line `text` (one paragraph per line).
fn cell_edits(src: &[u8], body: &TextBody, text: &str) -> Result<Vec<Edit>> {
    if body.paragraphs.iter().any(|p| p.locked) {
        return err!("edit: cell is locked (field or formula)");
    }
    let (Some(first), Some(last)) = (body.paragraphs.first(), body.paragraphs.last()) else {
        return err!("edit: cell has no paragraph to copy formatting from");
    };
    let pfx = prefix_of(qname_at(src, first.span.start)).to_string();
    let pp = tag(&pfx, "p");
    let props = first
        .props_span
        .map(|s| String::from_utf8_lossy(slice(src, s)).into_owned())
        .unwrap_or_default();
    let rpr = run_props_xml(src, first, &pfx);
    let end = first
        .end_props_span
        .map(|s| String::from_utf8_lossy(slice(src, s)).into_owned())
        .unwrap_or_default();
    let mut out = String::new();
    for line in text.split('\n') {
        out.push_str(&format!(
            "<{pp}>{props}{}{end}</{pp}>",
            runs_xml(line, &rpr, &pfx)
        ));
    }
    Ok(vec![Edit {
        span: Span {
            start: first.span.start,
            end: last.span.end,
        },
        text: out,
    }])
}

// ── walking editable text ────────────────────────────────────────────────

struct Unit<'a> {
    shape_id: u32,
    shape_name: &'a str,
    kind: SpotKind,
    body: &'a TextBody,
    cell: Option<(usize, usize)>,
    xfrm: Option<Xfrm>,
}

/// Text containers of a shape list. `deep` also enters nested groups and every group child.
fn collect<'a>(shapes: &'a [Shape], kind: SpotKind, deep: bool, out: &mut Vec<Unit<'a>>) {
    for s in shapes {
        match s {
            Shape::Sp(sp) => {
                if sp.base.alt {
                    continue;
                }
                if let Some(t) = &sp.text {
                    out.push(Unit {
                        shape_id: sp.base.id,
                        shape_name: &sp.base.name,
                        kind,
                        body: t,
                        cell: None,
                        xfrm: sp.base.props.xfrm,
                    });
                }
            }
            Shape::Group(g) => {
                if g.base.alt {
                    continue;
                }
                if kind == SpotKind::Shape || deep {
                    collect(&g.children, SpotKind::GroupChild, deep, out);
                }
            }
            Shape::Frame(f) => {
                if f.base.alt || (kind != SpotKind::Shape && !deep) {
                    continue;
                }
                if let FrameContent::Table(t) = &f.content {
                    for (ri, row) in t.rows.iter().enumerate() {
                        for (ci, c) in row.cells.iter().enumerate() {
                            if c.h_merge || c.v_merge {
                                continue;
                            }
                            if let Some(body) = &c.text {
                                out.push(Unit {
                                    shape_id: f.base.id,
                                    shape_name: &f.base.name,
                                    kind: SpotKind::Cell,
                                    body,
                                    cell: Some((ri, ci)),
                                    xfrm: f.xfrm,
                                });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn cell_text(body: &TextBody) -> String {
    body.paragraphs
        .iter()
        .map(|p| p.text())
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_shape(shapes: &[Shape], id: u32) -> Option<&Shape> {
    for s in shapes {
        if s.base().map(|b| b.id) == Some(id) {
            return Some(s);
        }
        if let Shape::Group(g) = s {
            if let Some(x) = find_shape(&g.children, id) {
                return Some(x);
            }
        }
    }
    None
}

// ── case-insensitive replace on text ─────────────────────────────────────────

fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// Replace every non-overlapping `find` in `s`; returns the new text and the count.
fn replace_text(s: &str, find: &str, repl: &str, match_case: bool) -> (String, usize) {
    let hay: Vec<char> = s.chars().collect();
    let needle: Vec<char> = find.chars().collect();
    if needle.is_empty() {
        return (s.to_string(), 0);
    }
    let eq = |a: char, b: char| {
        if match_case {
            a == b
        } else {
            fold(a) == fold(b)
        }
    };
    let mut out = String::new();
    let (mut i, mut n) = (0, 0);
    while i < hay.len() {
        if i + needle.len() <= hay.len() && (0..needle.len()).all(|k| eq(hay[i + k], needle[k])) {
            out.push_str(repl);
            i += needle.len();
            n += 1;
        } else {
            out.push(hay[i]);
            i += 1;
        }
    }
    (out, n)
}

impl Deck {
    /// Everything editable on a slide.
    pub fn spots(&self, slide: usize) -> Result<Vec<Spot>> {
        let s = self.slide(slide)?;
        let mut units = Vec::new();
        collect(&s.common.shapes, SpotKind::Shape, false, &mut units);
        let mut out = Vec::new();
        for u in &units {
            if let Some((r, c)) = u.cell {
                out.push(Spot {
                    id: format!("{}#{}/c{r},{c}", s.path, u.shape_id),
                    kind: u.kind,
                    slide,
                    shape_id: u.shape_id,
                    shape_name: u.shape_name.to_string(),
                    text: cell_text(u.body),
                    locked: u.body.paragraphs.iter().any(|p| p.locked),
                    xfrm: u.xfrm,
                    cell: u.cell,
                });
            } else {
                for (n, p) in u.body.paragraphs.iter().enumerate() {
                    out.push(Spot {
                        id: format!("{}#{}/p{n}", s.path, u.shape_id),
                        kind: u.kind,
                        slide,
                        shape_id: u.shape_id,
                        shape_name: u.shape_name.to_string(),
                        text: p.text(),
                        locked: p.locked,
                        xfrm: u.xfrm,
                        cell: None,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Plain text of every paragraph on a slide (all shapes, groups and table cells), in order.
    pub fn slide_text(&self, slide: usize) -> Result<Vec<String>> {
        let s = self.slide(slide)?;
        let mut units = Vec::new();
        collect(&s.common.shapes, SpotKind::Shape, true, &mut units);
        let mut out = Vec::new();
        for u in &units {
            for p in &u.body.paragraphs {
                out.push(p.text());
            }
        }
        // Covered table cells are skipped by `collect`; they hold no visible text.
        Ok(out)
    }

    /// Distinct characters used by the document's text (for font subset preloading), sorted.
    pub fn charset(&self) -> Result<String> {
        let mut set = BTreeSet::new();
        for i in 0..self.slide_count() {
            for line in self.slide_text(i)? {
                set.extend(line.chars().filter(|c| !c.is_control()));
            }
        }
        Ok(set.into_iter().collect())
    }

    /// Set the text of one spot. Returns the slide index to redraw.
    pub fn set_text(&mut self, id: &str, text: &str) -> Result<usize> {
        let (part, shape_id, target) = parse_id(id)?;
        let part = part.to_string();
        let idx = self
            .slide_index(&part)
            .ok_or_else(|| Error::new(format!("edit: unknown slide part {part}")))?;
        let src = self.part(&part)?;
        let slide = self.slide(idx)?;
        let shape = find_shape(&slide.common.shapes, shape_id)
            .ok_or_else(|| Error::new(format!("edit: no shape {shape_id}")))?;
        let edits = match (shape, target) {
            (Shape::Sp(sp), Target::Para(n)) => {
                let body = sp
                    .text
                    .as_ref()
                    .ok_or_else(|| Error::new("edit: shape has no text"))?;
                let p = body
                    .paragraphs
                    .get(n)
                    .ok_or_else(|| Error::new("edit: no such paragraph"))?;
                para_edits(&src, p, text)?
            }
            (Shape::Frame(f), Target::Cell(r, c)) => {
                let FrameContent::Table(t) = &f.content else {
                    return err!("edit: frame is not a table");
                };
                let cell = t
                    .rows
                    .get(r)
                    .and_then(|row| row.cells.get(c))
                    .ok_or_else(|| Error::new("edit: no such cell"))?;
                if cell.h_merge || cell.v_merge {
                    return err!("edit: merge continuation cells are not editable");
                }
                let body = cell
                    .text
                    .as_ref()
                    .ok_or_else(|| Error::new("edit: cell has no text body"))?;
                cell_edits(&src, body, text)?
            }
            _ => return err!("edit: spot id does not match the shape kind"),
        };
        self.patch_part(&part, &src, edits)?;
        Ok(idx)
    }

    /// Replace `find` with `repl` in every unlocked paragraph of every slide.
    pub fn replace_all(
        &mut self,
        find: &str,
        repl: &str,
        match_case: bool,
    ) -> Result<ReplaceResult> {
        let mut total = 0;
        let mut changed = Vec::new();
        if find.is_empty() {
            return Ok(ReplaceResult {
                count: 0,
                changed_slides: changed,
            });
        }
        for i in 0..self.slide_count() {
            let slide = self.slide(i)?;
            let src = self.part(&slide.path)?;
            let mut units = Vec::new();
            collect(&slide.common.shapes, SpotKind::Shape, true, &mut units);
            let mut edits: Vec<Edit> = Vec::new();
            let mut n_slide = 0;
            for u in &units {
                for p in &u.body.paragraphs {
                    if p.locked {
                        continue;
                    }
                    let full = p.text();
                    let (new_full, n) = replace_text(&full, find, repl, match_case);
                    if n == 0 {
                        continue;
                    }
                    n_slide += n;
                    // Prefer editing inside each run so formatting is untouched; fall back to a rebuild.
                    let mut run_edits = Vec::new();
                    let mut joined = String::new();
                    let mut ok = true;
                    for r in &p.runs {
                        match r.kind {
                            RunKind::Break => joined.push('\n'),
                            RunKind::Text => {
                                let (t, k) = replace_text(&r.text, find, repl, match_case);
                                joined.push_str(&t);
                                if k > 0 {
                                    match r.t_span {
                                        Some(ts) => {
                                            let name = qname_at(&src, ts.start);
                                            run_edits.push(Edit {
                                                span: ts,
                                                text: format!(
                                                    "<{name}>{}</{name}>",
                                                    xml::escape_text(&t)
                                                ),
                                            });
                                        }
                                        None => ok = false,
                                    }
                                }
                            }
                            RunKind::Field { .. } => ok = false,
                        }
                    }
                    if ok && joined == new_full {
                        edits.extend(run_edits);
                    } else {
                        edits.extend(para_edits(&src, p, &new_full)?);
                    }
                }
            }
            if n_slide > 0 {
                let path = slide.path.clone();
                self.patch_part(&path, &src, edits)?;
                total += n_slide;
                changed.push(i);
            }
        }
        Ok(ReplaceResult {
            count: total,
            changed_slides: changed,
        })
    }

    fn patch_part(&mut self, part: &str, src: &[u8], edits: Vec<Edit>) -> Result<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let out = apply_edits(src, edits)?;
        xml::parse(&out)
            .map_err(|e| Error::new(format!("edit: result is not well-formed ({e})")))?;
        if self.zip.read(part)? == out {
            self.modified.remove(part);
        } else {
            self.modified.insert(part.to_string(), out);
        }
        self.invalidate(part);
        Ok(())
    }

    /// True when something differs from the package as opened.
    pub fn is_dirty(&self) -> bool {
        !self.modified.is_empty()
    }

    /// Names of the parts that differ from the package.
    pub fn modified_parts(&self) -> Vec<String> {
        self.modified.keys().cloned().collect()
    }

    /// The package with edits applied. With no edits these are the original bytes.
    pub fn save(&self) -> Result<Vec<u8>> {
        self.zip.write(&self.modified)
    }

    /// Make the current state the new original (call after the saved bytes were persisted).
    pub fn commit(&mut self) -> Result<()> {
        let bytes = self.save()?;
        self.reset_after_commit(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_text_case_insensitive_and_korean() {
        assert_eq!(
            replace_text("Hello hello", "HELLO", "x", false),
            ("x x".to_string(), 2)
        );
        assert_eq!(
            replace_text("Hello hello", "HELLO", "x", true),
            ("Hello hello".to_string(), 0)
        );
        assert_eq!(
            replace_text("안녕 안녕하세요", "안녕", "hi", false),
            ("hi hi하세요".to_string(), 2)
        );
        assert_eq!(replace_text("aaa", "", "x", false).1, 0);
    }

    #[test]
    fn apply_edits_backwards() {
        let out = apply_edits(
            b"0123456789",
            vec![
                Edit {
                    span: Span { start: 2, end: 4 },
                    text: "AB".into(),
                },
                Edit {
                    span: Span { start: 6, end: 6 },
                    text: "--".into(),
                },
            ],
        )
        .unwrap();
        assert_eq!(out, b"01AB45--6789");
        assert!(apply_edits(
            b"0123",
            vec![
                Edit {
                    span: Span { start: 1, end: 3 },
                    text: "".into()
                },
                Edit {
                    span: Span { start: 2, end: 4 },
                    text: "".into()
                }
            ]
        )
        .is_err());
    }

    #[test]
    fn spot_ids_round_trip() {
        let (p, id, t) = parse_id("ppt/slides/slide1.xml#4/c1,2").unwrap();
        assert_eq!((p, id), ("ppt/slides/slide1.xml", 4));
        assert!(matches!(t, Target::Cell(1, 2)));
        assert!(parse_id("nope").is_err());
    }
}
