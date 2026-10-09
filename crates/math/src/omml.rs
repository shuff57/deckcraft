//! OMML (ECMA-376 Part 1, §22.1) reader and writer.

use crate::xml::{self, XEl};
use crate::{Math, Node, Seq, Style};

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

fn push_styled(out: &mut Seq, s: &str, style: Option<Style>) {
    let Some(style) = style else { return push_text(out, s) };
    if s.is_empty() {
        return;
    }
    if let Some(Node::Styled { text, style: st }) = out.last_mut()
        && *st == style
    {
        text.push_str(s);
        return;
    }
    out.push(Node::Styled { text: s.to_string(), style });
}

fn run_style(e: &XEl) -> Option<Style> {
    let pr = child(e, "rPr")?;
    if let Some(n) = child(pr, "nor")
        && !matches!(n.attr_local("val"), Some("0") | Some("false") | Some("off"))
    {
        return Some(Style::Normal);
    }
    match child(pr, "sty")?.attr_local("val") {
        Some("p") => Some(Style::Plain),
        Some("b") => Some(Style::Bold),
        Some("bi") => Some(Style::BoldItalic),
        _ => None,
    }
}

/// The text of a sequence made only of text runs, if it is one.
fn plain_text(s: &Seq) -> Option<String> {
    let mut out = String::new();
    for n in s {
        match n {
            Node::Text(t) | Node::Styled { text: t, .. } => out.push_str(t),
            _ => return None,
        }
    }
    Some(out)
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
        // Paragraph properties are lifted into `Math::{para, jc}` by `convert_top`.
        "oMathParaPr" => {}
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
                push_styled(out, &s, run_style(e));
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
            let name = seq_of(e, "fName");
            match plain_text(&name) {
                Some(n) => out.push(Node::Func { name: n.trim().to_string(), body: seq_of(e, "e") }),
                // A structured name (Word writes `lim` as a limLow here): keep it, then the body.
                None => {
                    out.extend(name);
                    out.extend(seq_of(e, "e"));
                }
            }
        }
        "acc" => {
            let ch = val_of(e, "accPr", "chr").and_then(|s| s.chars().next()).unwrap_or('\u{0302}');
            out.push(Node::Accent { ch, body: seq_of(e, "e") });
        }
        "limLow" | "limUpp" => out.push(Node::Limit { lower: e.local() == "limLow", base: seq_of(e, "e"), lim: seq_of(e, "lim") }),
        "eqArr" => out.push(Node::EqArr { rows: e.els().filter(|c| is_math(c) && c.local() == "e").map(convert_children).collect() }),
        "sPre" => out.push(Node::PreScript { sub: seq_of(e, "sub"), sup: seq_of(e, "sup"), base: seq_of(e, "e") }),
        "bar" => out.push(Node::Bar { top: val_of(e, "barPr", "pos").as_deref() == Some("top"), body: seq_of(e, "e") }),
        "groupChr" => {
            let ch = val_of(e, "groupChrPr", "chr").and_then(|s| s.chars().next()).unwrap_or('\u{23DF}');
            let top = val_of(e, "groupChrPr", "pos").as_deref() == Some("top");
            out.push(Node::GroupChr { ch, top, body: seq_of(e, "e") });
        }
        "box" => out.push(Node::Boxed { border: false, body: seq_of(e, "e") }),
        "borderBox" => out.push(Node::Boxed { border: true, body: seq_of(e, "e") }),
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
fn convert_top(e: &XEl, m: &mut Math, depth: usize) {
    if is_math(e) && e.local() == "oMathPara" {
        m.para = true;
        if let Some(jc) = val_of(e, "oMathParaPr", "jc") {
            m.jc = Some(jc);
        }
        for c in e.els() {
            convert_el(c, &mut m.body);
        }
    } else if is_math(e) || depth > crate::MAX_DEPTH {
        convert_el(e, &mut m.body);
    } else {
        for c in e.els() {
            convert_top(c, m, depth + 1);
        }
    }
}

/// Parse OMML (an `m:oMath`, `m:oMathPara`, or a bare fragment). Never fails: unknown elements
/// become [`Node::Raw`] and malformed input yields what could be read.
pub fn from_omml(xml_src: &str) -> Math {
    let roots = xml::parse(xml_src);
    let mut m = Math::default();
    for r in &roots {
        convert_top(r, &mut m, 0);
    }
    m
}

// ---- writer -------------------------------------------------------------------------------

fn val(out: &mut String, tag: &str, v: &str) {
    out.push_str("<m:");
    out.push_str(tag);
    out.push_str(" m:val=\"");
    xml::escape(v, out);
    out.push_str("\"/>");
}

fn run(out: &mut String, text: &str, style: Option<Style>) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r>");
    match style {
        Some(Style::Plain) => out.push_str("<m:rPr><m:sty m:val=\"p\"/></m:rPr>"),
        Some(Style::Bold) => out.push_str("<m:rPr><m:sty m:val=\"b\"/></m:rPr>"),
        Some(Style::BoldItalic) => out.push_str("<m:rPr><m:sty m:val=\"bi\"/></m:rPr>"),
        Some(Style::Normal) => out.push_str("<m:rPr><m:nor/></m:rPr>"),
        None => {}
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
        Node::Text(t) => run(out, t, None),
        Node::Styled { text, style } => run(out, text, Some(*style)),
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
            val(out, "limLoc", if matches!(op, '\u{222B}'..='\u{2233}') { "subSup" } else { "undOvr" });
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
            if items.len() > 1 {
                val(out, "sepChr", sep);
            }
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
            run(out, name, Some(Style::Plain));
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
        Node::Limit { lower, base, lim } => {
            let tag = if *lower { "limLow" } else { "limUpp" };
            out.push_str("<m:");
            out.push_str(tag);
            out.push('>');
            wrap(out, "e", base, depth);
            wrap(out, "lim", lim, depth);
            out.push_str("</m:");
            out.push_str(tag);
            out.push('>');
        }
        Node::EqArr { rows } => {
            out.push_str("<m:eqArr>");
            if rows.is_empty() {
                out.push_str("<m:e/>");
            }
            for r in rows {
                wrap(out, "e", r, depth);
            }
            out.push_str("</m:eqArr>");
        }
        Node::PreScript { sub, sup, base } => {
            out.push_str("<m:sPre>");
            wrap(out, "sub", sub, depth);
            wrap(out, "sup", sup, depth);
            wrap(out, "e", base, depth);
            out.push_str("</m:sPre>");
        }
        Node::Bar { top, body } => {
            out.push_str("<m:bar><m:barPr>");
            val(out, "pos", if *top { "top" } else { "bot" });
            out.push_str("</m:barPr>");
            wrap(out, "e", body, depth);
            out.push_str("</m:bar>");
        }
        Node::GroupChr { ch, top, body } => {
            out.push_str("<m:groupChr><m:groupChrPr>");
            val(out, "chr", &ch.to_string());
            val(out, "pos", if *top { "top" } else { "bot" });
            out.push_str("</m:groupChrPr>");
            wrap(out, "e", body, depth);
            out.push_str("</m:groupChr>");
        }
        Node::Boxed { border, body } => {
            let tag = if *border { "borderBox" } else { "box" };
            out.push_str("<m:");
            out.push_str(tag);
            out.push('>');
            wrap(out, "e", body, depth);
            out.push_str("</m:");
            out.push_str(tag);
            out.push('>');
        }
        Node::Raw(s) => out.push_str(s),
    }
}

/// Serialise to a standalone element carrying `xmlns:m`: `m:oMath`, or `m:oMathPara` (with its
/// `m:oMathParaPr` as a sibling before the `m:oMath`, as the schema requires) for display math.
pub fn to_omml(m: &Math) -> String {
    let mut out = String::new();
    if m.para {
        out.push_str("<m:oMathPara xmlns:m=\"");
        out.push_str(OMML_NS);
        out.push_str("\">");
        if let Some(jc) = &m.jc {
            out.push_str("<m:oMathParaPr>");
            val(&mut out, "jc", jc);
            out.push_str("</m:oMathParaPr>");
        }
        out.push_str("<m:oMath>");
    } else {
        out.push_str("<m:oMath xmlns:m=\"");
        out.push_str(OMML_NS);
        out.push_str("\">");
    }
    write_seq(&mut out, &m.body, 0);
    out.push_str("</m:oMath>");
    if m.para {
        out.push_str("</m:oMathPara>");
    }
    out
}
