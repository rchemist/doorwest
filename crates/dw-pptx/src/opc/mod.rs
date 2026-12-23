//! Open Packaging Conventions: part names, relationships, content types.
use std::collections::BTreeMap;

use crate::error::Result;
use crate::xml;

pub const NS_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub const NS_CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
pub const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";

#[derive(Clone, Debug, PartialEq)]
pub struct Relationship {
    pub id: String,
    /// Full relationship type URI.
    pub kind: String,
    /// `Target` as written.
    pub target: String,
    pub external: bool,
}

impl Relationship {
    /// Last path segment of the type URI (`slide`, `image`, `slideLayout`, ...).
    pub fn kind_name(&self) -> &str {
        self.kind.rsplit('/').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rels {
    pub list: Vec<Relationship>,
}

impl Rels {
    pub fn parse(data: &[u8]) -> Result<Rels> {
        let doc = xml::parse(data)?;
        let mut list = Vec::new();
        for e in doc.root.elems().filter(|e| e.is(NS_REL, "Relationship")) {
            list.push(Relationship {
                id: e.attr("Id").unwrap_or("").to_string(),
                kind: e.attr("Type").unwrap_or("").to_string(),
                target: e.attr("Target").unwrap_or("").to_string(),
                external: e.attr("TargetMode") == Some("External"),
            });
        }
        Ok(Rels { list })
    }

    pub fn by_id(&self, id: &str) -> Option<&Relationship> {
        self.list.iter().find(|r| r.id == id)
    }

    /// First relationship whose type ends in `/<name>`.
    pub fn first_of(&self, name: &str) -> Option<&Relationship> {
        self.list.iter().find(|r| r.kind_name() == name)
    }
}

/// Part name of the relationships part for `part` (`ppt/slides/slide1.xml` → `ppt/slides/_rels/slide1.xml.rels`).
pub fn rels_name(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Resolve a relationship target against the part that owns it. Result has no leading slash.
pub fn resolve(source_part: &str, target: &str) -> String {
    let base: Vec<&str> = if let Some(abs) = target.strip_prefix('/') {
        let _ = abs;
        vec![]
    } else {
        let mut v: Vec<&str> = source_part.split('/').collect();
        v.pop();
        v
    };
    let mut out: Vec<&str> = base;
    let t = target.trim_start_matches('/');
    let t = t.split('#').next().unwrap_or(t);
    for seg in t.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

/// `[Content_Types].xml`: default extensions and per-part overrides.
#[derive(Clone, Debug, Default)]
pub struct ContentTypes {
    pub defaults: BTreeMap<String, String>,
    pub overrides: BTreeMap<String, String>,
}

impl ContentTypes {
    pub fn parse(data: &[u8]) -> Result<ContentTypes> {
        let doc = xml::parse(data)?;
        let mut ct = ContentTypes::default();
        for e in doc.root.elems() {
            if e.is(NS_CT, "Default") {
                ct.defaults.insert(
                    e.attr("Extension").unwrap_or("").to_ascii_lowercase(),
                    e.attr("ContentType").unwrap_or("").to_string(),
                );
            } else if e.is(NS_CT, "Override") {
                ct.overrides.insert(
                    e.attr("PartName")
                        .unwrap_or("")
                        .trim_start_matches('/')
                        .to_string(),
                    e.attr("ContentType").unwrap_or("").to_string(),
                );
            }
        }
        Ok(ct)
    }

    pub fn of(&self, part: &str) -> Option<&str> {
        if let Some(c) = self.overrides.get(part) {
            return Some(c);
        }
        let ext = part.rsplit('.').next()?.to_ascii_lowercase();
        self.defaults.get(&ext).map(|s| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_targets() {
        assert_eq!(
            resolve("ppt/presentation.xml", "slides/slide1.xml"),
            "ppt/slides/slide1.xml"
        );
        assert_eq!(
            resolve("ppt/slides/slide1.xml", "../slideLayouts/slideLayout1.xml"),
            "ppt/slideLayouts/slideLayout1.xml"
        );
        assert_eq!(
            resolve("ppt/slides/slide1.xml", "/ppt/media/a.png"),
            "ppt/media/a.png"
        );
        assert_eq!(
            rels_name("ppt/slides/slide1.xml"),
            "ppt/slides/_rels/slide1.xml.rels"
        );
        assert_eq!(rels_name("x.xml"), "_rels/x.xml.rels");
    }

    #[test]
    fn parses_rels_and_content_types() {
        let r = Rels::parse(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/><Relationship Id="rId2" Type="x/hyperlink" Target="http://a" TargetMode="External"/></Relationships>"#).unwrap();
        assert_eq!(r.by_id("rId1").unwrap().kind_name(), "slide");
        assert!(r.by_id("rId2").unwrap().external);
        let c = ContentTypes::parse(br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="PNG" ContentType="image/png"/><Override PartName="/ppt/presentation.xml" ContentType="app/pres"/></Types>"#).unwrap();
        assert_eq!(c.of("ppt/media/a.png"), Some("image/png"));
        assert_eq!(c.of("ppt/presentation.xml"), Some("app/pres"));
    }
}
