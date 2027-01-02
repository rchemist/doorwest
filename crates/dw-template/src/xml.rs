//! 작은 XML 나무. 태그와 속성은 적힌 그대로 들고 있다가 그대로 쓴다.

use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Clone, Debug)]
pub enum Node {
    El(El),
    /// 이스케이프된 그대로의 글.
    Text(String),
    /// 선언·주석 따위.
    Raw(String),
}

#[derive(Clone, Debug)]
pub struct El {
    /// `a:p`처럼 접두어까지 적은 이름.
    pub name: String,
    /// 이름 뒤의 속성들(앞 빈칸 포함, 적힌 그대로).
    pub attrs: String,
    pub kids: Vec<Node>,
}

impl El {
    pub fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }

    pub fn child_mut(&mut self, local: &str) -> Option<&mut El> {
        self.kids.iter_mut().find_map(|n| match n {
            Node::El(e) if e.local() == local => Some(e),
            _ => None,
        })
    }

    /// 안에 든 글 전부(이스케이프를 푼 것).
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut String) {
        for kid in &self.kids {
            match kid {
                Node::El(e) => e.collect(out),
                Node::Text(t) => out.push_str(&unescape(t)),
                Node::Raw(_) => {}
            }
        }
    }
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // XML에 쓸 수 없는 제어 문자는 버린다.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub fn parse(xml: &str) -> Result<Vec<Node>, String> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<El> = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let raw = &xml[start..reader.buffer_position() as usize];
        let node = match event {
            Event::Eof => break,
            Event::Start(_) => {
                stack.push(open(&raw[1..raw.len() - 1]));
                continue;
            }
            Event::End(_) => Node::El(stack.pop().ok_or("unbalanced")?),
            Event::Empty(_) => Node::El(open(raw[1..raw.len() - 2].trim_end())),
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) | Event::DocType(_) => {
                Node::Raw(raw.into())
            }
            // 글, CDATA, 개체 참조(&amp; 따위)는 적힌 그대로 둔다.
            _ => Node::Text(raw.into()),
        };
        match stack.last_mut() {
            Some(parent) => parent.kids.push(node),
            None => top.push(node),
        }
    }
    if stack.is_empty() {
        Ok(top)
    } else {
        Err("unbalanced".into())
    }
}

fn open(inner: &str) -> El {
    let end = inner
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(inner.len());
    El {
        name: inner[..end].into(),
        attrs: inner[end..].trim_end().into(),
        kids: Vec::new(),
    }
}

pub fn write(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        push(node, &mut out);
    }
    out
}

fn push(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) | Node::Raw(t) => out.push_str(t),
        Node::El(e) => {
            out.push('<');
            out.push_str(&e.name);
            out.push_str(&e.attrs);
            if e.kids.is_empty() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            for kid in &e.kids {
                push(kid, out);
            }
            out.push_str("</");
            out.push_str(&e.name);
            out.push('>');
        }
    }
}
