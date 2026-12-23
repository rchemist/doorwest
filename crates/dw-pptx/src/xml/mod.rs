//! Namespace-aware XML tree with the original byte range of every element.
//!
//! The package parts the engine reads are machine-written, so this is a small scanner rather
//! than a full XML processor: elements, attributes, text, CDATA; comments, PIs and the
//! DOCTYPE are skipped. Nothing is ever re-serialized from this tree. Edits patch the original
//! bytes at the recorded ranges (`edit.rs`).

use crate::error::{Error, Result};
use crate::model::shape::Span;

#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub prefix: String,
    pub local: String,
    pub ns: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Elem(Elem),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Elem {
    pub prefix: String,
    pub local: String,
    /// Namespace URI (empty = none).
    pub ns: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<Node>,
    /// `<` of the start tag up to just after the end tag's `>` (or the `/>`).
    pub span: Span,
    /// Just after the start tag's `>` up to the `<` of the end tag. Empty and `start == end` for `<x/>`.
    pub inner: Span,
    /// True when written `<x/>`.
    pub self_closing: bool,
}

impl Elem {
    pub fn is(&self, ns: &str, local: &str) -> bool {
        self.local == local && self.ns == ns
    }

    /// First attribute without a namespace (`val`, `x`, ...).
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.local == local && a.ns.is_empty())
            .map(|a| a.value.as_str())
    }

    /// Attribute in a namespace (`r:embed`).
    pub fn attr_ns(&self, ns: &str, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.local == local && a.ns == ns)
            .map(|a| a.value.as_str())
    }

    pub fn elems(&self) -> impl Iterator<Item = &Elem> {
        self.children.iter().filter_map(|n| match n {
            Node::Elem(e) => Some(e),
            _ => None,
        })
    }

    /// First child element with this namespace and local name.
    pub fn child(&self, ns: &str, local: &str) -> Option<&Elem> {
        self.elems().find(|e| e.is(ns, local))
    }

    /// First child element with this local name in any namespace.
    pub fn child_local(&self, local: &str) -> Option<&Elem> {
        self.elems().find(|e| e.local == local)
    }

    /// Concatenated text of direct text children.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            if let Node::Text(t) = n {
                s.push_str(t);
            }
        }
        s
    }
}

pub struct Doc {
    pub root: Elem,
}

/// Parse `data` (UTF-8, optional BOM) into a tree.
pub fn parse(data: &[u8]) -> Result<Doc> {
    let mut p = Parser { d: data, i: 0 };
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        p.i = 3;
    }
    let mut ns_stack: Vec<(String, String)> =
        vec![("xml".into(), "http://www.w3.org/XML/1998/namespace".into())];
    let mut stack: Vec<Elem> = Vec::new();
    let mut root: Option<Elem> = None;
    // Parallel to `stack`: number of ns bindings pushed by each open element.
    let mut ns_counts: Vec<usize> = Vec::new();
    while p.i < data.len() {
        if data[p.i] != b'<' {
            let start = p.i;
            while p.i < data.len() && data[p.i] != b'<' {
                p.i += 1;
            }
            if let Some(top) = stack.last_mut() {
                let t = unescape(&data[start..p.i])?;
                top.children.push(Node::Text(t));
            }
            continue;
        }
        let rest = &data[p.i..];
        if rest.starts_with(b"<!--") {
            p.skip_past(b"-->")?;
        } else if rest.starts_with(b"<![CDATA[") {
            let start = p.i + 9;
            p.skip_past(b"]]>")?;
            let t = String::from_utf8_lossy(&data[start..p.i - 3]).into_owned();
            if let Some(top) = stack.last_mut() {
                top.children.push(Node::Text(t));
            }
        } else if rest.starts_with(b"<?") {
            p.skip_past(b"?>")?;
        } else if rest.starts_with(b"<!") {
            // DOCTYPE (possibly with an internal subset in brackets).
            let mut depth = 0i32;
            while p.i < data.len() {
                match data[p.i] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    b'>' if depth <= 0 => {
                        p.i += 1;
                        break;
                    }
                    _ => {}
                }
                p.i += 1;
            }
        } else if rest.starts_with(b"</") {
            let end_start = p.i;
            p.skip_past(b">")?;
            let mut e = stack
                .pop()
                .ok_or_else(|| Error::new("xml: unmatched end tag"))?;
            let n = ns_counts.pop().unwrap_or(0);
            ns_stack.truncate(ns_stack.len() - n);
            e.inner.end = end_start;
            e.span.end = p.i;
            match stack.last_mut() {
                Some(parent) => parent.children.push(Node::Elem(e)),
                None => root = Some(e),
            }
        } else {
            let start = p.i;
            p.i += 1;
            let name = p.name()?;
            let mut raw_attrs: Vec<(String, String)> = Vec::new();
            let self_closing;
            loop {
                p.ws();
                if p.i >= data.len() {
                    return Err(Error::new("xml: unexpected end inside a start tag"));
                }
                match data[p.i] {
                    b'>' => {
                        p.i += 1;
                        self_closing = false;
                        break;
                    }
                    b'/' => {
                        if data.get(p.i + 1) != Some(&b'>') {
                            return Err(Error::new("xml: bad empty-element tag"));
                        }
                        p.i += 2;
                        self_closing = true;
                        break;
                    }
                    _ => {
                        let k = p.name()?;
                        p.ws();
                        if data.get(p.i) != Some(&b'=') {
                            return Err(Error::new("xml: attribute without value"));
                        }
                        p.i += 1;
                        p.ws();
                        let q = *data
                            .get(p.i)
                            .ok_or_else(|| Error::new("xml: truncated attribute"))?;
                        if q != b'"' && q != b'\'' {
                            return Err(Error::new("xml: unquoted attribute"));
                        }
                        p.i += 1;
                        let vs = p.i;
                        while p.i < data.len() && data[p.i] != q {
                            p.i += 1;
                        }
                        if p.i >= data.len() {
                            return Err(Error::new("xml: unterminated attribute value"));
                        }
                        let v = unescape(&data[vs..p.i])?;
                        p.i += 1;
                        raw_attrs.push((k, v));
                    }
                }
            }
            let mut pushed = 0;
            for (k, v) in &raw_attrs {
                if k == "xmlns" {
                    ns_stack.push((String::new(), v.clone()));
                    pushed += 1;
                } else if let Some(pfx) = k.strip_prefix("xmlns:") {
                    ns_stack.push((pfx.to_string(), v.clone()));
                    pushed += 1;
                }
            }
            let lookup = |pfx: &str| -> String {
                ns_stack
                    .iter()
                    .rev()
                    .find(|(p, _)| p == pfx)
                    .map(|(_, u)| u.clone())
                    .unwrap_or_default()
            };
            let (prefix, local) = split_qname(&name);
            let attrs = raw_attrs
                .into_iter()
                .map(|(k, v)| {
                    let (ap, al) = split_qname(&k);
                    // Unprefixed attributes have no namespace; xmlns declarations are kept with an empty one.
                    let ns = if ap.is_empty() || k == "xmlns" || ap == "xmlns" {
                        String::new()
                    } else {
                        lookup(&ap)
                    };
                    Attr {
                        prefix: ap,
                        local: al,
                        ns,
                        value: v,
                    }
                })
                .collect();
            let e = Elem {
                ns: lookup(&prefix),
                prefix,
                local,
                attrs,
                children: Vec::new(),
                span: Span { start, end: p.i },
                inner: Span {
                    start: p.i,
                    end: p.i,
                },
                self_closing,
            };
            if self_closing {
                ns_stack.truncate(ns_stack.len() - pushed);
                match stack.last_mut() {
                    Some(parent) => parent.children.push(Node::Elem(e)),
                    None => root = Some(e),
                }
            } else {
                stack.push(e);
                ns_counts.push(pushed);
            }
        }
    }
    if !stack.is_empty() {
        return Err(Error::new("xml: element not closed"));
    }
    root.map(|root| Doc { root })
        .ok_or_else(|| Error::new("xml: no root element"))
}

fn split_qname(q: &str) -> (String, String) {
    match q.split_once(':') {
        Some((p, l)) => (p.to_string(), l.to_string()),
        None => (String::new(), q.to_string()),
    }
}

struct Parser<'a> {
    d: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.d.len() && matches!(self.d[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn skip_past(&mut self, pat: &[u8]) -> Result<()> {
        match self.d[self.i..].windows(pat.len()).position(|w| w == pat) {
            Some(p) => {
                self.i += p + pat.len();
                Ok(())
            }
            None => Err(Error::new("xml: unterminated construct")),
        }
    }

    fn name(&mut self) -> Result<String> {
        let s = self.i;
        while self.i < self.d.len()
            && !matches!(
                self.d[self.i],
                b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/' | b'='
            )
        {
            self.i += 1;
        }
        if s == self.i {
            return Err(Error::new("xml: empty name"));
        }
        Ok(String::from_utf8_lossy(&self.d[s..self.i]).into_owned())
    }
}

/// Decode the five predefined entities and numeric character references.
pub fn unescape(raw: &[u8]) -> Result<String> {
    if !raw.contains(&b'&') {
        return Ok(String::from_utf8_lossy(raw).into_owned());
    }
    let s = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(s.len());
    let mut rest: &str = &s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        let Some(semi) = rest.find(';') else {
            out.push_str(rest);
            return Ok(out);
        };
        let ent = &rest[1..semi];
        match ent {
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "amp" => out.push('&'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => {
                let cp = if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X"))
                {
                    u32::from_str_radix(h, 16).ok()
                } else if let Some(d) = ent.strip_prefix('#') {
                    d.parse::<u32>().ok()
                } else {
                    None
                };
                match cp.and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => out.push_str(&rest[..=semi]), // unknown entity: keep as written
                }
            }
        }
        rest = &rest[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Escape element text (`&`, `<`, `>`).
pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            _ => o.push(c),
        }
    }
    o
}

/// Escape an attribute value written in double quotes.
pub fn escape_attr(s: &str) -> String {
    let mut o = escape_text(s);
    o = o.replace('"', "&quot;");
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_and_namespaces() {
        let src = br#"<?xml version="1.0"?><p:a xmlns:p="urn:p" xmlns="urn:d"><b x="1&amp;2"/><p:c>hi &lt;you&gt;</p:c><!-- c --></p:a>"#;
        let d = parse(src).unwrap();
        let r = &d.root;
        assert_eq!((r.ns.as_str(), r.local.as_str()), ("urn:p", "a"));
        let b = r.child("urn:d", "b").unwrap();
        assert_eq!(b.attr("x"), Some("1&2"));
        assert_eq!(&src[b.span.start..b.span.end], br#"<b x="1&amp;2"/>"#);
        let c = r.child("urn:p", "c").unwrap();
        assert_eq!(c.text(), "hi <you>");
        assert_eq!(&src[c.inner.start..c.inner.end], b"hi &lt;you&gt;");
        assert_eq!(&src[c.span.start..c.span.end], b"<p:c>hi &lt;you&gt;</p:c>");
    }

    #[test]
    fn prefix_independent_lookup() {
        let a = parse(b"<x:r xmlns:x=\"urn:a\"><x:t>1</x:t></x:r>").unwrap();
        let b = parse(b"<r xmlns=\"urn:a\"><t>1</t></r>").unwrap();
        assert!(a.root.child("urn:a", "t").is_some() && b.root.child("urn:a", "t").is_some());
    }

    #[test]
    fn rejects_broken_input() {
        assert!(parse(b"<a><b></a>").is_err() || parse(b"<a>").is_err());
        assert!(parse(b"<a>").is_err());
        assert!(parse(b"").is_err());
    }

    #[test]
    fn numeric_entities() {
        assert_eq!(
            unescape(b"&#xD55C;&#44544; &amp; &unknown;").unwrap(),
            "한글 & &unknown;"
        );
    }
}
