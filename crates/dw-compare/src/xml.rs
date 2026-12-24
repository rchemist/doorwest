//! A small element tree with limits on depth and size; namespace prefixes are dropped
//! except for relationship ids.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::{Error, ErrorCode};

const MAX_DEPTH: usize = 200;
const MAX_NODES: usize = 8_000_000;

#[derive(Debug, Default)]
pub struct Element {
    /// Local name.
    pub name: String,
    attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    /// Text directly inside (children of an element with text are not ordered against it).
    pub text: String,
}

impl Element {
    /// Attribute by local name; `r:id` is kept as `r:id`, apart from a plain `id`.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// All descendants with this name, without looking inside a match.
    pub fn all<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for child in &self.children {
            if child.name == name {
                out.push(child);
            } else {
                child.all(name, out);
            }
        }
    }
}

fn start(event: &BytesStart) -> Element {
    let local = |name: &[u8]| {
        let name = name.rsplit(|&b| b == b':').next().unwrap_or(name);
        String::from_utf8_lossy(name).into_owned()
    };
    let attributes = event
        .attributes()
        .flatten()
        .map(|attribute| {
            let key: &[u8] = attribute.key.as_ref().as_ref();
            let key = if key == b"r:id" {
                "r:id".to_string()
            } else {
                local(key)
            };
            let raw = attribute.value.into_owned();
            let value = quick_xml::escape::unescape(&raw)
                .map(|v| v.into_owned())
                .unwrap_or(raw.clone());
            (key, value)
        })
        .collect();
    Element {
        name: local(event.name().as_ref().as_ref()),
        attributes,
        ..Default::default()
    }
}

/// Parses one part and returns its root element.
pub fn parse(bytes: &[u8]) -> Result<Element, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::broken("part is not UTF-8"))?;
    let mut reader = Reader::from_str(text.strip_prefix('\u{feff}').unwrap_or(text));
    let mut stack = vec![Element::default()];
    let mut nodes = 0usize;
    loop {
        nodes += 1;
        if nodes > MAX_NODES {
            return Err(Error::new(ErrorCode::TooLarge, "too many XML nodes"));
        }
        let event = reader
            .read_event()
            .map_err(|e| Error::broken(format!("XML: {e}")))?;
        let value = match event {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return Err(Error::new(ErrorCode::TooLarge, "XML nested too deeply"));
                }
                stack.push(start(&e));
                continue;
            }
            Event::Empty(e) => {
                let element = start(&e);
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                }
                continue;
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err(Error::broken("unbalanced XML"));
                }
                let element = stack.pop().unwrap_or_default();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                }
                continue;
            }
            Event::Text(e) => e.as_ref().to_string(),
            Event::CData(e) => e.as_ref().to_string(),
            Event::GeneralRef(e) => {
                let entity = format!("&{};", e.as_ref());
                quick_xml::escape::unescape(&entity)
                    .map(|v| v.into_owned())
                    .unwrap_or(entity)
            }
            Event::Eof => break,
            _ => continue,
        };
        if let Some(parent) = stack.last_mut() {
            parent.text.push_str(&value);
        }
    }
    if stack.len() != 1 {
        return Err(Error::broken("XML ends inside an element"));
    }
    stack
        .swap_remove(0)
        .children
        .into_iter()
        .next()
        .ok_or_else(|| Error::broken("empty part"))
}
