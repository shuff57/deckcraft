//! Tiny generic XML tree used by the OMML reader. Infallible: malformed input yields whatever
//! was parsed up to the error.

use crate::{MAX_DEPTH, MAX_NODES};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

#[derive(Debug, Clone)]
pub enum XNode {
    El(XEl),
    Text(String),
}

#[derive(Debug, Clone, Default)]
pub struct XEl {
    /// Qualified name as written (`m:f`).
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XNode>,
    /// `xmlns` declarations in scope from ancestors (not including this element's own).
    pub inherited_ns: Vec<(String, String)>,
}

impl XEl {
    pub fn prefix(&self) -> &str {
        self.name.split_once(':').map(|(p, _)| p).unwrap_or("")
    }
    pub fn local(&self) -> &str {
        self.name.split_once(':').map(|(_, l)| l).unwrap_or(&self.name)
    }
    pub fn attr_local(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k.rsplit(':').next() == Some(local)).map(|(_, v)| v.as_str())
    }
    pub fn els(&self) -> impl Iterator<Item = &XEl> {
        self.children.iter().filter_map(|c| match c {
            XNode::El(e) => Some(e),
            XNode::Text(_) => None,
        })
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for c in &self.children {
            match c {
                XNode::Text(t) => s.push_str(t),
                XNode::El(e) => s.push_str(&e.text()),
            }
        }
        s
    }
}

pub fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// Serialise an element (with inherited namespace declarations it does not declare itself).
pub fn write_el(e: &XEl, with_inherited: bool, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH + 16 {
        return;
    }
    out.push('<');
    out.push_str(&e.name);
    if with_inherited {
        for (k, v) in &e.inherited_ns {
            if !e.attrs.iter().any(|(ak, _)| ak == k) {
                out.push(' ');
                out.push_str(k);
                out.push_str("=\"");
                escape(v, out);
                out.push('"');
            }
        }
    }
    for (k, v) in &e.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        escape(v, out);
        out.push('"');
    }
    if e.children.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for c in &e.children {
        match c {
            XNode::Text(t) => escape(t, out),
            XNode::El(ch) => write_el(ch, false, out, depth + 1),
        }
    }
    out.push_str("</");
    out.push_str(&e.name);
    out.push('>');
}

fn start_el(b: &BytesStart, reader: &Reader<&[u8]>, inherited: Vec<(String, String)>) -> XEl {
    let name = String::from_utf8_lossy(b.name().as_ref()).into_owned();
    let mut attrs = vec![];
    for a in b.attributes().with_checks(false).flatten() {
        let k = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let v =
            a.decode_and_unescape_value(reader.decoder()).map(|c| c.into_owned()).unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned());
        attrs.push((k, v));
    }
    XEl { name, attrs, children: vec![], inherited_ns: inherited }
}

fn push_text(p: &mut XEl, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(XNode::Text(t)) = p.children.last_mut() {
        t.push_str(s);
    } else {
        p.children.push(XNode::Text(s.to_string()));
    }
}

fn scope_of(stack: &[XEl]) -> Vec<(String, String)> {
    let mut ns: Vec<(String, String)> = vec![];
    for e in stack {
        for (k, v) in e.inherited_ns.iter().chain(e.attrs.iter().filter(|(k, _)| k == "xmlns" || k.starts_with("xmlns:"))) {
            if k == "xmlns" || k.starts_with("xmlns:") {
                ns.retain(|(ek, _)| ek != k);
                ns.push((k.clone(), v.clone()));
            }
        }
    }
    ns
}

/// Parse into a forest of top-level elements.
pub fn parse(xml: &str) -> Vec<XEl> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<XEl> = vec![];
    let mut roots: Vec<XEl> = vec![];
    let mut overflow = 0usize;
    let mut nodes = 0usize;
    let close = |stack: &mut Vec<XEl>, roots: &mut Vec<XEl>| {
        if let Some(el) = stack.pop() {
            match stack.last_mut() {
                Some(p) => p.children.push(XNode::El(el)),
                None => roots.push(el),
            }
        }
    };
    while let Ok(ev) = reader.read_event() {
        if matches!(ev, Event::Start(_) | Event::Empty(_)) {
            nodes += 1;
            if nodes > MAX_NODES {
                break;
            }
        }
        match ev {
            Event::Start(b) => {
                if overflow > 0 || stack.len() >= MAX_DEPTH {
                    overflow += 1;
                } else {
                    let inh = scope_of(&stack);
                    let el = start_el(&b, &reader, inh);
                    stack.push(el);
                }
            }
            Event::Empty(b) => {
                if overflow == 0 && stack.len() < MAX_DEPTH {
                    let inh = scope_of(&stack);
                    let el = start_el(&b, &reader, inh);
                    match stack.last_mut() {
                        Some(p) => p.children.push(XNode::El(el)),
                        None => roots.push(el),
                    }
                }
            }
            Event::End(_) => {
                if overflow > 0 {
                    overflow -= 1;
                } else {
                    close(&mut stack, &mut roots);
                }
            }
            Event::Text(t) => {
                if overflow == 0
                    && let Some(p) = stack.last_mut()
                {
                    let s = t.decode().map(|c| c.into_owned()).unwrap_or_default();
                    push_text(p, &s);
                }
            }
            Event::CData(t) => {
                if overflow == 0
                    && let Some(p) = stack.last_mut()
                {
                    push_text(p, &String::from_utf8_lossy(&t));
                }
            }
            Event::GeneralRef(r) => {
                if overflow == 0
                    && let Some(p) = stack.last_mut()
                {
                    let s = if r.is_char_ref() {
                        r.resolve_char_ref().ok().flatten().map(String::from).unwrap_or_default()
                    } else {
                        match r.decode().map(|c| c.into_owned()).unwrap_or_default().as_str() {
                            "amp" => "&".into(),
                            "lt" => "<".into(),
                            "gt" => ">".into(),
                            "quot" => "\"".into(),
                            "apos" => "'".into(),
                            _ => String::new(),
                        }
                    };
                    push_text(p, &s);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut roots);
    }
    roots
}
