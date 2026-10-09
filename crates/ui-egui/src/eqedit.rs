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
            for (i, s) in items.iter_mut().enumerate() {
                v.push((format!("item {}", i + 1), s));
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

/// Visit the text leaves of `seq` in reading order. `f(label, seq, index_in_seq)` returns true to
/// stop; it may edit `seq` (the walk stops right after, so the change is safe).
fn visit(seq: &mut Seq, label: &str, depth: usize, f: &mut dyn FnMut(&str, &mut Seq, usize) -> bool) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let mut i = 0;
    while i < seq.len() {
        if seq.get(i).is_some_and(|n| leaf_text(n).is_some()) {
            if f(label, seq, i) {
                return true;
            }
        } else if let Some(node) = seq.get_mut(i) {
            for (l, child) in kids(node) {
                if visit(child, &l, depth + 1, f) {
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
    out
}

/// Replace the text of slot `n`. False when there is no such slot.
pub fn set_slot(m: &mut Math, n: usize, text: &str) -> bool {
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
        let kept = seq.get(i).and_then(leaf_text).filter(|s| !s.is_empty()).map(|s| Node::Text(s.clone()));
        let mut new: Vec<Node> = kept.into_iter().collect();
        new.extend(t.body.iter().cloned());
        new.push(Node::Text(String::new()));
        seq.splice(i..=i, new);
        true
    });
    first_blank(m, target)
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
        assert_eq!(s.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(), ["numerator", "denominator", "expression"]);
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
        assert_eq!(s.get(f).map(|x| x.label.as_str()), Some("radicand"));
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
}
