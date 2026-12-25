//! A small element tree; DOCX parts are read whole.

use crate::DocxError;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

/// Nesting beyond this is rejected, so that walking the tree cannot overflow the stack.
const MAX_DEPTH: usize = 200;
/// Elements and text nodes accepted in one part.
const MAX_NODES: usize = 4_000_000;

#[derive(Debug, Default, Clone)]
pub(crate) struct Element {
    /// Local name, without the namespace prefix.
    pub name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

#[derive(Debug, Clone)]
enum Node {
    Element(Element),
    Text(String),
}

fn local(name: &[u8]) -> String {
    let name = name.rsplit(|&b| b == b':').next().unwrap_or(name);
    String::from_utf8_lossy(name).into_owned()
}

impl Element {
    /// Attribute by local name (`w:val` is `val`).
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|element| element.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.elements().filter(move |element| element.name == name)
    }

    /// First descendant with this name, depth first.
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(|element| {
            if element.name == name {
                Some(element)
            } else {
                element.find(name)
            }
        })
    }

    /// Text directly inside this element.
    pub fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|node| match node {
                Node::Text(text) => Some(text.as_str()),
                Node::Element(_) => None,
            })
            .collect()
    }
}

fn start(event: &BytesStart) -> Element {
    let attributes = event
        .attributes()
        .flatten()
        .filter_map(|attribute| {
            let key = attribute.key.as_ref();
            let raw = attribute.value.into_owned();
            let value = quick_xml::escape::unescape(&raw)
                .map(|v| v.into_owned())
                .unwrap_or(raw.clone());
            Some((local(key.as_ref()), value))
        })
        .collect();
    Element {
        name: local(event.name().as_ref().as_ref()),
        attributes,
        children: Vec::new(),
    }
}

/// Parses one part and returns its root element.
pub(crate) fn parse(bytes: &[u8]) -> Result<Element, DocxError> {
    let text = std::str::from_utf8(bytes).map_err(|_| DocxError("part is not UTF-8".into()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader::from_str(text);
    let mut stack = vec![Element::default()];
    let mut nodes = 0usize;
    loop {
        nodes += 1;
        if nodes > MAX_NODES {
            return Err(DocxError("part has too many elements".into()));
        }
        let event = reader
            .read_event()
            .map_err(|e| DocxError(format!("XML: {e}")))?;
        match event {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return Err(DocxError("XML nested too deeply".into()));
                }
                stack.push(start(&e));
            }
            Event::Empty(e) => {
                let element = start(&e);
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(element));
                }
            }
            Event::End(_) => {
                if stack.len() < 2 {
                    return Err(DocxError("unbalanced XML".into()));
                }
                let element = stack.pop().unwrap_or_default();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(element));
                }
            }
            Event::Text(e) => {
                let value = e.as_ref().to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Text(value));
                }
            }
            Event::CData(e) => {
                let value = e.as_ref().to_string();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Text(value));
                }
            }
            Event::GeneralRef(e) => {
                let name = e.as_ref().to_string();
                let entity = format!("&{name};");
                let value = quick_xml::escape::unescape(&entity)
                    .map(|v| v.into_owned())
                    .unwrap_or(entity);
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Text(value));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let root = stack.swap_remove(0);
    root.children
        .into_iter()
        .find_map(|node| match node {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
        .ok_or_else(|| DocxError("empty part".into()))
}
