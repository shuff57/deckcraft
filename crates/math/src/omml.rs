//! OMML (ECMA-376 Part 1, §22.1) reader and writer.

use crate::xml::{self, XEl};
use crate::{Math, Node, Seq};

pub const OMML_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

fn is_math(e: &XEl) -> bool {
    matches!(e.prefix(), "m" | "")
}

fn child<'a>(e: &'a XEl, local: &str) -> Option<&'a XEl> {
    e.els().find(|c| is_math(c) && c.local() == local)
}

fn push_text(out: &mut Seq, s: &str) {
    if s.is_empty() {
        return;
    }
    if let Some(Node::Text(t)) = out.last_mut() {
        t.push_str(s);
    } else {
        out.push(Node::Text(s.to_string()));
    }
}

fn seq_of(e: &XEl, local: &str) -> Seq {
    child(e, local).map(convert_children).unwrap_or_default()
}

fn opt_seq(e: &XEl, local: &str) -> Option<Seq> {
    child(e, local).map(convert_children)
}

fn val_of(e: &XEl, props: &str, local: &str) -> Option<String> {
    child(e, props).and_then(|p| child(p, local)).map(|c| c.attr_local("val").unwrap_or("").to_string())
}

fn flag(e: &XEl, props: &str, local: &str) -> bool {
    match child(e, props).and_then(|p| child(p, local)) {
        Some(c) => !matches!(c.attr_local("val"), Some("0") | Some("false") | Some("off")),
        None => false,
    }
}

fn convert_children(e: &XEl) -> Seq {
    let mut out = Seq::new();
    for c in e.els() {
        convert_el(c, &mut out);
    }
    out
}

fn convert_el(e: &XEl, out: &mut Seq) {
    if !is_math(e) {
        out.push(raw(e));
        return;
    }
    match e.local() {
        "oMath" | "oMathPara" => {
            for c in e.els() {
                convert_el(c, out);
            }
        }
        "r" => {
            let mut s = String::new();
            let mut other = false;
            for c in e.els() {
                if is_math(c) && c.local() == "t" {
                    s.push_str(&c.text());
                } else if !(is_math(c) && c.local() == "rPr") && c.prefix() != "w" && c.prefix() != "a" && !(is_math(c) && c.local() == "ctrlPr") {
                    other = true;
                }
            }
            if other && s.is_empty() {
                out.push(raw(e));
            } else {
                push_text(out, &s);
            }
        }
        "f" => out.push(Node::Frac { num: seq_of(e, "num"), den: seq_of(e, "den") }),
        "rad" => {
            let hide = flag(e, "radPr", "degHide");
            let deg = if hide { None } else { opt_seq(e, "deg") };
            out.push(Node::Rad { deg, body: seq_of(e, "e") });
        }
        "sSup" => out.push(Node::Script { base: seq_of(e, "e"), sub: None, sup: Some(seq_of(e, "sup")) }),
        "sSub" => out.push(Node::Script { base: seq_of(e, "e"), sub: Some(seq_of(e, "sub")), sup: None }),
        "sSubSup" => out.push(Node::Script { base: seq_of(e, "e"), sub: Some(seq_of(e, "sub")), sup: Some(seq_of(e, "sup")) }),
        "nary" => {
            let op = val_of(e, "naryPr", "chr").and_then(|s| s.chars().next()).unwrap_or('\u{222B}');
            let sub = if flag(e, "naryPr", "subHide") { None } else { opt_seq(e, "sub") };
            let sup = if flag(e, "naryPr", "supHide") { None } else { opt_seq(e, "sup") };
            out.push(Node::Nary { op, sub, sup, body: seq_of(e, "e") });
        }
        "d" => {
            let open = val_of(e, "dPr", "begChr").unwrap_or_else(|| "(".into());
            let close = val_of(e, "dPr", "endChr").unwrap_or_else(|| ")".into());
            let sep = val_of(e, "dPr", "sepChr").unwrap_or_else(|| "|".into());
            let items: Vec<Seq> = e.els().filter(|c| is_math(c) && c.local() == "e").map(convert_children).collect();
            out.push(Node::Delim { open, close, sep, items });
        }
        "m" => {
            let rows = e
                .els()
                .filter(|r| is_math(r) && r.local() == "mr")
                .map(|r| r.els().filter(|c| is_math(c) && c.local() == "e").map(convert_children).collect::<Vec<_>>())
                .collect();
            out.push(Node::Matrix { rows });
        }
        "func" => {
            let name = child(e, "fName").map(|n| n.text()).unwrap_or_default();
            out.push(Node::Func { name: name.trim().to_string(), body: seq_of(e, "e") });
        }
        "acc" => {
            let ch = val_of(e, "accPr", "chr").and_then(|s| s.chars().next()).unwrap_or('\u{0302}');
            out.push(Node::Accent { ch, body: seq_of(e, "e") });
        }
        // Run/paragraph properties and the like carry no content.
        "rPr" | "ctrlPr" => {}
        _ => out.push(raw(e)),
    }
}

fn raw(e: &XEl) -> Node {
    let mut s = String::new();
    xml::write_el(e, true, &mut s, 0);
    Node::Raw(s)
}

/// Top level: wrapper elements that are not OMML (for example `a14:m`) are looked through.
fn convert_top(e: &XEl, out: &mut Seq, depth: usize) {
    if is_math(e) || depth > crate::MAX_DEPTH {
        convert_el(e, out);
    } else {
        for c in e.els() {
            convert_top(c, out, depth + 1);
        }
    }
}

/// Parse OMML (an `m:oMath`, `m:oMathPara`, or a bare fragment). Never fails: unknown elements
/// become [`Node::Raw`] and malformed input yields what could be read.
pub fn from_omml(xml_src: &str) -> Math {
    let roots = xml::parse(xml_src);
    let mut body = Seq::new();
    for r in &roots {
        convert_top(r, &mut body, 0);
    }
    Math { body }
}

// ---- writer -------------------------------------------------------------------------------

fn val(out: &mut String, tag: &str, v: &str) {
    out.push_str("<m:");
    out.push_str(tag);
    out.push_str(" m:val=\"");
    xml::escape(v, out);
    out.push_str("\"/>");
}

fn run(out: &mut String, text: &str, plain: bool) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r>");
    if plain {
        out.push_str("<m:rPr><m:sty m:val=\"p\"/></m:rPr>");
    }
    out.push_str("<m:t xml:space=\"preserve\">");
    xml::escape(text, out);
    out.push_str("</m:t></m:r>");
}

fn wrap(out: &mut String, tag: &str, s: &[Node], depth: usize) {
    out.push_str("<m:");
    out.push_str(tag);
    out.push('>');
    write_seq(out, s, depth);
    out.push_str("</m:");
    out.push_str(tag);
    out.push('>');
}

fn write_seq(out: &mut String, s: &[Node], depth: usize) {
    if depth > crate::MAX_DEPTH {
        return;
    }
    for n in s {
        write_node(out, n, depth + 1);
    }
}

fn write_node(out: &mut String, n: &Node, depth: usize) {
    match n {
        Node::Text(t) => run(out, t, false),
        Node::Frac { num, den } => {
            out.push_str("<m:f>");
            wrap(out, "num", num, depth);
            wrap(out, "den", den, depth);
            out.push_str("</m:f>");
        }
        Node::Rad { deg, body } => {
            out.push_str("<m:rad><m:radPr>");
            if deg.is_none() {
                val(out, "degHide", "1");
            }
            out.push_str("</m:radPr>");
            wrap(out, "deg", deg.as_deref().unwrap_or(&[]), depth);
            wrap(out, "e", body, depth);
            out.push_str("</m:rad>");
        }
        Node::Script { base, sub, sup } => match (sub, sup) {
            (None, None) => write_seq(out, base, depth),
            (None, Some(p)) => {
                out.push_str("<m:sSup>");
                wrap(out, "e", base, depth);
                wrap(out, "sup", p, depth);
                out.push_str("</m:sSup>");
            }
            (Some(b), None) => {
                out.push_str("<m:sSub>");
                wrap(out, "e", base, depth);
                wrap(out, "sub", b, depth);
                out.push_str("</m:sSub>");
            }
            (Some(b), Some(p)) => {
                out.push_str("<m:sSubSup>");
                wrap(out, "e", base, depth);
                wrap(out, "sub", b, depth);
                wrap(out, "sup", p, depth);
                out.push_str("</m:sSubSup>");
            }
        },
        Node::Nary { op, sub, sup, body } => {
            out.push_str("<m:nary><m:naryPr>");
            val(out, "chr", &op.to_string());
            if sub.is_none() {
                val(out, "subHide", "1");
            }
            if sup.is_none() {
                val(out, "supHide", "1");
            }
            out.push_str("</m:naryPr>");
            wrap(out, "sub", sub.as_deref().unwrap_or(&[]), depth);
            wrap(out, "sup", sup.as_deref().unwrap_or(&[]), depth);
            wrap(out, "e", body, depth);
            out.push_str("</m:nary>");
        }
        Node::Delim { open, close, sep, items } => {
            out.push_str("<m:d><m:dPr>");
            val(out, "begChr", open);
            val(out, "sepChr", sep);
            val(out, "endChr", close);
            out.push_str("</m:dPr>");
            if items.is_empty() {
                out.push_str("<m:e/>");
            }
            for it in items {
                wrap(out, "e", it, depth);
            }
            out.push_str("</m:d>");
        }
        Node::Matrix { rows } => {
            out.push_str("<m:m>");
            for r in rows {
                out.push_str("<m:mr>");
                for c in r {
                    wrap(out, "e", c, depth);
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
        }
        Node::Func { name, body } => {
            out.push_str("<m:func><m:fName>");
            run(out, name, true);
            out.push_str("</m:fName>");
            wrap(out, "e", body, depth);
            out.push_str("</m:func>");
        }
        Node::Accent { ch, body } => {
            out.push_str("<m:acc><m:accPr>");
            val(out, "chr", &ch.to_string());
            out.push_str("</m:accPr>");
            wrap(out, "e", body, depth);
            out.push_str("</m:acc>");
        }
        Node::Raw(s) => out.push_str(s),
    }
}

/// Serialise to a standalone `<m:oMath xmlns:m="...">` element.
pub fn to_omml(m: &Math) -> String {
    let mut out = String::new();
    out.push_str("<m:oMath xmlns:m=\"");
    out.push_str(OMML_NS);
    out.push_str("\">");
    write_seq(&mut out, &m.body, 0);
    out.push_str("</m:oMath>");
    out
}
