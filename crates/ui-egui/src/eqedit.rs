//! The equation editor's model: the tree being edited, its fill-in slots, template insertion and
//! slot navigation. No egui here, so all of it is unit-tested.
//!
//! A *slot* is a text leaf (`Node::Text`) anywhere in the tree, numbered in reading order. Empty
//! leaves are the blanks of an inserted template; the editor shows one field per slot.

use deckcraft_math::{MAX_DEPTH, Math, Node, Seq};

/// One fill-in position of the equation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// Where it sits ("numerator", "radicand", "row 2, col 1"...).
    pub label: String,
    pub text: String,
}

/// The child sequences of a node, with a name for each.
fn kids(n: &mut Node) -> Vec<(String, &mut Seq)> {
    fn push<'a>(v: &mut Vec<(String, &'a mut Seq)>, l: &str, s: &'a mut Seq) {
        v.push((l.to_string(), s));
    }
    let mut v: Vec<(String, &mut Seq)> = vec![];
    match n {
        Node::Frac { num, den } => {
            push(&mut v, "numerator", num);
            push(&mut v, "denominator", den);
        }
        Node::Rad { deg, body } => {
            if let Some(d) = deg {
                push(&mut v, "degree", d);
            }
            push(&mut v, "radicand", body);
        }
        Node::Script { base, sub, sup } => {
            push(&mut v, "base", base);
            if let Some(s) = sub {
                push(&mut v, "subscript", s);
            }
            if let Some(s) = sup {
                push(&mut v, "superscript", s);
            }
        }
        Node::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                push(&mut v, "lower limit", s);
            }
            if let Some(s) = sup {
                push(&mut v, "upper limit", s);
            }
            push(&mut v, "operand", body);
        }
        Node::Delim { items, .. } => {
            let single = items.len() == 1;
            for (i, s) in items.iter_mut().enumerate() {
                v.push((if single { String::new() } else { format!("item {}", i + 1) }, s));
            }
        }
        Node::Matrix { rows } => {
            for (r, row) in rows.iter_mut().enumerate() {
                for (c, s) in row.iter_mut().enumerate() {
                    v.push((format!("row {}, col {}", r + 1, c + 1), s));
                }
            }
        }
        Node::Func { name, body } => v.push((format!("{name} of"), body)),
        Node::Accent { body, .. } | Node::Bar { body, .. } | Node::GroupChr { body, .. } | Node::Boxed { body, .. } => push(&mut v, "base", body),
        Node::Limit { base, lim, .. } => {
            push(&mut v, "base", base);
            push(&mut v, "limit", lim);
        }
        Node::EqArr { rows } => {
            for (i, s) in rows.iter_mut().enumerate() {
                v.push((format!("line {}", i + 1), s));
            }
        }
        Node::PreScript { sub, sup, base } => {
            push(&mut v, "pre-subscript", sub);
            push(&mut v, "pre-superscript", sup);
            push(&mut v, "base", base);
        }
        Node::Props { node, .. } => return kids(node),
        Node::Text(_) | Node::Styled { .. } | Node::Raw(_) => {}
    }
    v
}

/// The text of a leaf node (a text run, even one wrapped in unmodelled OMML properties).
fn leaf_text(n: &Node) -> Option<&String> {
    match n.bare() {
        Node::Text(t) => Some(t),
        _ => None,
    }
}

/// What a non-leaf node is called when a slot is described relative to it.
fn kind_name(n: &Node) -> &'static str {
    match n.bare() {
        Node::Frac { .. } => "fraction",
        Node::Rad { .. } => "root",
        Node::Script { .. } | Node::PreScript { .. } => "script",
        Node::Nary { .. } => "operator",
        Node::Delim { .. } => "brackets",
        Node::Matrix { .. } => "matrix",
        Node::Func { .. } => "function",
        _ => "structure",
    }
}

/// Visit the text leaves of `seq` in reading order. `f(label, seq, index_in_seq)` returns true to
/// stop; it may edit `seq` (the walk stops right after, so the change is safe).
fn visit(seq: &mut Seq, label: &str, depth: usize, f: &mut dyn FnMut(&str, &mut Seq, usize) -> bool) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let mut i = 0;
    while i < seq.len() {
        if seq.get(i).is_some_and(|n| leaf_text(n).is_some()) {
            // A blank that follows a structure is named after it ("after fraction").
            let after = i.checked_sub(1).and_then(|p| seq.get(p)).filter(|n| leaf_text(n).is_none()).map(kind_name);
            let name = match after {
                Some(k) => format!("{label} after {k}"),
                None => label.to_string(),
            };
            if f(&name, seq, i) {
                return true;
            }
        } else if let Some(node) = seq.get_mut(i) {
            for (l, child) in kids(node) {
                let path = if l.is_empty() {
                    label.to_string()
                } else if label == "expression" {
                    l
                } else {
                    format!("{label} \u{203A} {l}")
                };
                if visit(child, &path, depth + 1, f) {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn walk(m: &mut Math, f: &mut dyn FnMut(&str, &mut Seq, usize) -> bool) {
    visit(&mut m.body, "expression", 0, f);
}

/// Every slot of the equation, in reading order.
pub fn slots(m: &mut Math) -> Vec<Slot> {
    let mut out = vec![];
    walk(m, &mut |label, seq, i| {
        if let Some(t) = seq.get(i).and_then(leaf_text) {
            out.push(Slot { label: label.to_string(), text: t.clone() });
        }
        false
    });
    // Equal labels get a running number so each field maps back to one place in the equation.
    let labels: Vec<String> = out.iter().map(|s| s.label.clone()).collect();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for s in &mut out {
        if labels.iter().filter(|l| **l == s.label).count() > 1 {
            let k = seen.entry(s.label.clone()).or_insert(0);
            *k += 1;
            s.label = format!("{} ({})", s.label, k);
        }
    }
    out
}

/// Give every empty child sequence of the tree one blank slot (`Node::Text("")`), so a parsed
/// `b^` or `a/` shows the field still to fill.
fn normalize(seq: &mut Seq, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    if seq.is_empty() && depth > 0 {
        seq.push(Node::Text(String::new()));
    }
    for node in seq.iter_mut() {
        if leaf_text(node).is_none() {
            for (_, child) in kids(node) {
                normalize(child, depth + 1);
            }
        }
    }
}

/// Replace the leaf of slot `n` by the structure typed into it. Text that holds a structure
/// trigger (`^`, `_`, `/`, `sqrt`) is parsed as linear text: `b^2` becomes b with an exponent
/// 2, `a/` a fraction with an empty denominator. Returns the slot that should get the keyboard
/// next, or `None` when the text is plain and was just stored.
pub fn set_slot_parsed(m: &mut Math, n: usize, text: &str) -> Option<usize> {
    let structural = text.contains(['^', '_', '/']) || text.contains("sqrt");
    let parsed = if structural { deckcraft_math::from_linear(text) } else { Math::default() };
    let mut nodes = parsed.body;
    if !structural || nodes.iter().all(|x| leaf_text(x).is_some()) {
        set_slot(m, n, text);
        return None;
    }
    normalize(&mut nodes, 0);
    let trailing = nodes.last().is_some_and(|x| leaf_text(x).is_none());
    if trailing {
        nodes.push(Node::Text(String::new()));
    }
    let before = slots(m).len();
    let mut k = 0;
    walk(m, &mut |_, seq, i| {
        if k != n {
            k += 1;
            return false;
        }
        seq.splice(i..=i, std::mem::take(&mut nodes));
        true
    });
    let after = slots(m);
    let added = after.len().saturating_sub(before);
    // Last slot of the typed structure; the trailing blank is only reached with Right / Tab.
    let end = (n + added).saturating_sub(usize::from(trailing));
    let target = after.iter().enumerate().skip(n).take(end + 1 - n).find(|(_, s)| s.text.is_empty()).map(|(i, _)| i).unwrap_or(end);
    Some(target)
}

/// The tree for the live preview: every blank that is the only content of its place shows as a
/// small empty box, so you can see where structure is still missing.
pub fn with_placeholders(m: &Math) -> Math {
    fn fill(seq: &mut Seq, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        if depth > 0 && seq.len() == 1 && seq.first().and_then(leaf_text).is_some_and(|t| t.is_empty()) {
            *seq = vec![Node::Text("\u{25A1}".into())];
            return;
        }
        for node in seq.iter_mut() {
            if leaf_text(node).is_none() {
                for (_, child) in kids(node) {
                    fill(child, depth + 1);
                }
            }
        }
    }
    let mut out = m.clone();
    fill(&mut out.body, 0);
    out
}

/// The preview tree with the active slot drawn inside a frame, so you can see where the next
/// keystroke lands. An empty active slot shows as a framed empty box.
pub fn with_active(m: &Math, active: Option<usize>) -> Math {
    let mut out = m.clone();
    if let Some(n) = active {
        let mut k = 0;
        walk(&mut out, &mut |_, seq, i| {
            if k == n {
                if let Some(slot) = seq.get_mut(i) {
                    let t = leaf_text(slot).cloned().unwrap_or_default();
                    let t = if t.is_empty() { "\u{25A1}".to_string() } else { t };
                    *slot = Node::Boxed { border: true, body: vec![Node::Text(t)] };
                }
                return true;
            }
            k += 1;
            false
        });
    }
    with_placeholders(&out)
}

/// Typing `-` gives the real minus sign, the same as the linear field does.
fn typographic(text: &str) -> String {
    text.replace('-', "\u{2212}")
}

/// Replace the text of slot `n`. False when there is no such slot.
pub fn set_slot(m: &mut Math, n: usize, text: &str) -> bool {
    let text = &typographic(text);
    let mut k = 0;
    let mut done = false;
    walk(m, &mut |_, seq, i| {
        if k == n {
            if let Some(slot) = seq.get_mut(i) {
                *slot = Node::Text(text.to_string());
                done = true;
            }
            return true;
        }
        k += 1;
        false
    });
    done
}

/// Append `text` to slot `n` (or to the last slot when `n` is `None` or out of range; a tree
/// with no slot gets a new one). Returns the slot that was edited.
pub fn append(m: &mut Math, n: Option<usize>, text: &str) -> usize {
    let all = slots(m);
    let Some(last) = all.len().checked_sub(1) else {
        m.body.push(Node::Text(text.to_string()));
        return 0;
    };
    let target = n.filter(|k| *k <= last).unwrap_or(last);
    let cur = all.get(target).map(|s| s.text.clone()).unwrap_or_default();
    set_slot(m, target, &format!("{cur}{text}"));
    target
}

/// Put a template's structure at slot `focus` (the last slot when `None`): the slot's text stays
/// in front, the template follows, and an empty slot after it keeps typing possible. Returns the
/// slot to focus next, the first blank of the template.
pub fn insert_template(m: &mut Math, focus: Option<usize>, t: &Math) -> usize {
    let n = slots(m).len();
    let Some(target) = focus.filter(|k| *k < n).or(n.checked_sub(1)) else {
        m.body.extend(t.body.iter().cloned());
        m.body.push(Node::Text(String::new()));
        return first_blank(m, 0);
    };
    let mut k = 0;
    walk(m, &mut |_, seq, i| {
        if k != target {
            k += 1;
            return false;
        }
        let kept = seq.get(i).and_then(leaf_text).filter(|s| !s.is_empty()).cloned();
        let mut new: Vec<Node> = vec![];
        let mut tpl: Vec<Node> = t.body.clone();
        // A script or accent wraps the last thing typed: "b" then Superscript is b with an
        // exponent, not "b" followed by an empty base.
        let wraps = kept.is_some()
            && tpl.len() == 1
            && tpl.first().is_some_and(|n| matches!(n, Node::Script { .. } | Node::Accent { .. } | Node::Bar { .. } | Node::GroupChr { .. }));
        match kept {
            Some(text) if wraps => {
                let (head, token) = split_last_token(&text);
                if !head.is_empty() {
                    new.push(Node::Text(head));
                }
                if let Some(n) = tpl.first_mut() {
                    match n {
                        Node::Script { base: b, .. } => *b = vec![Node::Text(token)],
                        Node::Accent { body: b, .. } | Node::Bar { body: b, .. } | Node::GroupChr { body: b, .. } => *b = vec![Node::Text(token)],
                        _ => {}
                    }
                }
            }
            Some(text) => new.push(Node::Text(text)),
            None => {}
        }
        new.extend(tpl);
        new.push(Node::Text(String::new()));
        seq.splice(i..=i, new);
        true
    });
    first_blank(m, target)
}

/// Split typed text into what stays in front and the last operand: a trailing number, else the
/// last character.
fn split_last_token(text: &str) -> (String, String) {
    let chars: Vec<char> = text.chars().collect();
    let numeric = |c: char| c.is_ascii_digit() || c == '.';
    let mut start = chars.len().saturating_sub(1);
    if chars.last().is_some_and(|c| numeric(*c)) {
        while start > 0 && chars.get(start - 1).is_some_and(|c| numeric(*c)) {
            start -= 1;
        }
    }
    (chars.iter().take(start).collect(), chars.iter().skip(start).collect())
}

/// The first empty slot at or after `from` (else the last slot, else 0).
fn first_blank(m: &mut Math, from: usize) -> usize {
    let all = slots(m);
    all.iter().enumerate().skip(from).find(|(_, s)| s.text.is_empty()).map(|(i, _)| i).unwrap_or(all.len().saturating_sub(1))
}

/// Tab / Shift-Tab: the slot after (or before) `cur`, wrapping. From no slot, forward goes to the
/// first and backward to the last.
pub fn next_slot(cur: Option<usize>, count: usize, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (cur, back) {
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(c), false) => (c + 1) % count,
        (Some(c), true) => c.checked_sub(1).unwrap_or(count - 1),
    })
}

/// A fresh, empty equation: one blank slot.
pub fn blank() -> Math {
    Math::new(vec![Node::Text(String::new())])
}

/// Palette symbols: Greek letters and operators, as (shown, inserted).
pub const GREEK_LOWER: &str = "αβγδεζηθικλμνξοπρστυφχψω";
pub const GREEK_UPPER: &str = "ΓΔΘΛΞΠΣΦΨΩ";
pub const OPERATORS: &str = "±∓×÷·∘∗≠≈≡≅∼∝≤≥≪≫≺≻∞∂∇∅∈∉⊂⊃⊆⊇∪∩∧∨¬∀∃→←↔⇒⇔↦∴∵…⋯°′″";

#[cfg(test)]
mod tests {
    use super::*;
    use deckcraft_math::{from_linear, template, to_linear};

    fn t(id: &str) -> Math {
        template(id).map(|t| t.math).unwrap_or_default()
    }

    #[test]
    fn fraction_template_has_two_labelled_blank_slots() {
        let mut m = blank();
        let focus = insert_template(&mut m, None, &t("frac"));
        let s = slots(&mut m);
        assert_eq!(s.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["numerator", "denominator", "expression after fraction"]);
        assert_eq!(focus, 0, "focus lands in the numerator");
        assert!(s.iter().all(|x| x.text.is_empty()));
    }

    #[test]
    fn typing_into_slots_builds_the_equation() {
        let mut m = blank();
        insert_template(&mut m, None, &t("frac"));
        assert!(set_slot(&mut m, 0, "a"));
        assert!(set_slot(&mut m, 1, "b"));
        assert_eq!(to_linear(&m).replace(' ', ""), "a/b");
        assert!(!set_slot(&mut m, 9, "x"));
    }

    #[test]
    fn nested_template_goes_into_the_focused_slot_and_keeps_its_text() {
        let mut m = blank();
        insert_template(&mut m, None, &t("frac"));
        set_slot(&mut m, 0, "x");
        // Put a square root in the denominator.
        let f = insert_template(&mut m, Some(1), &t("sqrt"));
        let s = slots(&mut m);
        assert!(s.get(f).is_some_and(|x| x.label.ends_with("radicand")), "{s:?}");
        set_slot(&mut m, f, "y");
        let lin = to_linear(&m);
        assert!(lin.contains('x') && lin.contains('y') && lin.contains('√'), "{lin}");
        // Text already in a slot stays in front of the inserted structure.
        let mut m = from_linear("2");
        insert_template(&mut m, Some(0), &t("sqrt"));
        let s = slots(&mut m);
        assert_eq!(s.first().map(|x| x.text.as_str()), Some("2"));
    }

    #[test]
    fn append_edits_the_focused_or_last_slot() {
        let mut m = blank();
        assert_eq!(append(&mut m, None, "α"), 0);
        assert_eq!(append(&mut m, Some(0), "+β"), 0);
        assert_eq!(slots(&mut m)[0].text, "α+β");
        let mut empty = Math::new(vec![]);
        assert_eq!(append(&mut empty, None, "π"), 0);
        assert_eq!(slots(&mut empty).len(), 1);
    }

    #[test]
    fn tab_navigation_wraps_both_ways() {
        assert_eq!(next_slot(None, 3, false), Some(0));
        assert_eq!(next_slot(None, 3, true), Some(2));
        assert_eq!(next_slot(Some(2), 3, false), Some(0));
        assert_eq!(next_slot(Some(0), 3, true), Some(2));
        assert_eq!(next_slot(Some(1), 3, false), Some(2));
        assert_eq!(next_slot(Some(0), 0, false), None);
    }

    #[test]
    fn every_template_inserts_and_fills() {
        for tpl in deckcraft_math::templates() {
            let mut m = blank();
            let f = insert_template(&mut m, None, &tpl.math);
            let n = slots(&mut m).len();
            assert!(f < n, "{}: focus {f} of {n}", tpl.id);
            for k in 0..n {
                assert!(set_slot(&mut m, k, "x"), "{}", tpl.id);
            }
            assert!(!to_linear(&m).trim().is_empty(), "{}", tpl.id);
        }
    }

    #[test]
    fn matrix_slots_are_named_by_row_and_column() {
        let mut m = t("matrix2");
        let s = slots(&mut m);
        assert_eq!(s.len(), 4);
        assert_eq!(s[1].label, "row 1, col 2");
        assert_eq!(s[2].label, "row 2, col 1");
    }

    #[test]
    fn deeply_nested_tree_is_walked_with_a_bound() {
        let mut node = Node::Text("x".into());
        for _ in 0..(MAX_DEPTH * 3) {
            node = Node::Bar { top: true, body: vec![node] };
        }
        let mut m = Math::new(vec![node]);
        // Slots beyond the depth bound are simply not offered; no panic, no overflow.
        assert!(slots(&mut m).len() <= 1);
    }

    #[test]
    fn superscript_wraps_the_text_before_it() {
        let mut m = from_linear("2b");
        let f = insert_template(&mut m, Some(0), &t("sup"));
        let s = slots(&mut m);
        assert_eq!(s.iter().map(|x| x.text.as_str()).collect::<Vec<_>>(), ["2", "b", "", ""]);
        assert_eq!(s.get(f).map(|x| x.label.as_str()), Some("superscript"));
        // A trailing number stays together.
        let mut m = from_linear("x12");
        insert_template(&mut m, Some(0), &t("sub"));
        assert_eq!(slots(&mut m).iter().map(|x| x.text.as_str()).take(2).collect::<Vec<_>>(), ["x", "12"]);
    }

    #[test]
    fn typing_a_caret_in_a_slot_builds_the_script() {
        let mut m = blank();
        assert_eq!(set_slot_parsed(&mut m, 0, "b"), None);
        let f = set_slot_parsed(&mut m, 0, "b^");
        let s = slots(&mut m);
        assert_eq!(f.and_then(|f| s.get(f)).map(|x| x.label.as_str()), Some("superscript"), "{s:?}");
        let f = set_slot_parsed(&mut m, f.unwrap_or(0), "2").or(f);
        assert_eq!(to_linear(&m).replace(' ', ""), "b^2");
        assert!(f.is_some());
    }

    #[test]
    fn typing_slash_and_sqrt_in_a_slot() {
        let mut m = blank();
        let f = set_slot_parsed(&mut m, 0, "a/");
        let s = slots(&mut m);
        assert_eq!(f.and_then(|f| s.get(f)).map(|x| x.label.as_str()), Some("denominator"));
        let mut m = blank();
        let f = set_slot_parsed(&mut m, 0, "-b+sqrt");
        let s = slots(&mut m);
        assert_eq!(f.and_then(|f| s.get(f)).map(|x| x.label.as_str()), Some("radicand"));
        assert!(to_linear(&m).contains('√'));
    }

    #[test]
    fn equal_labels_are_numbered_and_blanks_after_a_structure_are_named() {
        let mut m = blank();
        insert_template(&mut m, None, &t("frac"));
        insert_template(&mut m, Some(0), &t("frac"));
        let s = slots(&mut m);
        let mut l: Vec<&str> = s.iter().map(|x| x.label.as_str()).collect();
        let n = l.len();
        l.sort();
        l.dedup();
        assert_eq!(l.len(), n, "{s:?}");
        assert!(s.iter().any(|x| x.label.contains("after fraction")));
    }

    #[test]
    fn active_slot_is_framed_and_hyphen_becomes_minus() {
        let mut m = blank();
        insert_template(&mut m, None, &t("frac"));
        set_slot(&mut m, 0, "a-b");
        assert!(to_linear(&m).contains('\u{2212}') && !to_linear(&m).contains('-'));
        let p = with_active(&m, Some(1));
        let mut q = p.clone();
        assert!(format!("{:?}", q.body).contains("Boxed"));
        // The active frame never changes the editing tree, and no focus means no frame.
        assert!(!format!("{:?}", with_active(&m, None).body).contains("Boxed"));
        assert_eq!(slots(&mut m).len(), slots(&mut q).len());
    }

    #[test]
    fn preview_shows_empty_boxes_inside_structures_only() {
        let mut m = blank();
        insert_template(&mut m, None, &t("frac"));
        let p = with_placeholders(&m);
        assert_eq!(to_linear(&p).matches('\u{25A1}').count(), 2, "{}", to_linear(&p));
        // The editing tree itself is untouched.
        assert!(slots(&mut m).iter().all(|x| x.text.is_empty()));
    }
}
