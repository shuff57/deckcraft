//! Direct editing of a math tree: a caret that lives inside the tree, selection, typing with
//! structure keys (`^` `_` `/` `sqrt`), Greek names, arrow navigation in visual order, Backspace
//! that unwraps empty structures, and template insertion at the caret.
//!
//! The caret is a [`Path`] to a child sequence plus a position counted in *units*: one unit per
//! character of a text node and one per structure (a fraction is a single unit of its parent
//! sequence). Nothing here knows about layout or egui, and no input can make it panic: every
//! access is checked, nesting is capped at [`MAX_DEPTH`], and a stale caret is repaired on use.

use crate::{MAX_DEPTH, Math, Node, Seq};

/// Route from the root sequence to a child sequence: at each step the index of a node in the
/// current sequence and the index of one of that node's child sequences (see [`children`]).
pub type Path = Vec<(usize, usize)>;

/// A position in the tree: inside the sequence at `path`, after `pos` units.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caret {
    pub path: Path,
    pub pos: usize,
}

/// Navigation and deletion keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
}

impl Key {
    /// A key from its name (`left`, `Backspace`, ... any case).
    pub fn parse(name: &str) -> Option<Key> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "home" => Key::Home,
            "end" => Key::End,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            _ => return None,
        })
    }
}

/// The child sequences of a node in reading order. Layout and editing share this order: it is
/// what the second number of a [`Path`] step indexes.
pub fn children(n: &Node) -> Vec<&Seq> {
    use std::iter::once;
    match n {
        Node::Frac { num, den } => vec![num, den],
        Node::Rad { deg, body } => deg.iter().chain(once(body)).collect(),
        Node::Script { base, sub, sup } => once(base).chain(sub.iter()).chain(sup.iter()).collect(),
        Node::Nary { sub, sup, body, .. } => sub.iter().chain(sup.iter()).chain(once(body)).collect(),
        Node::Delim { items, .. } => items.iter().collect(),
        Node::Matrix { rows } => rows.iter().flatten().collect(),
        Node::Func { body, .. } | Node::Accent { body, .. } | Node::Bar { body, .. } | Node::GroupChr { body, .. } | Node::Boxed { body, .. } => {
            vec![body]
        }
        Node::Limit { base, lim, .. } => vec![base, lim],
        Node::EqArr { rows } => rows.iter().collect(),
        Node::PreScript { sub, sup, base } => vec![sub, sup, base],
        Node::Props { node, .. } => children(node),
        Node::Text(_) | Node::Styled { .. } | Node::Raw(_) => vec![],
    }
}

/// Mutable [`children`], same order.
pub fn children_mut(n: &mut Node) -> Vec<&mut Seq> {
    use std::iter::once;
    match n {
        Node::Frac { num, den } => vec![num, den],
        Node::Rad { deg, body } => deg.iter_mut().chain(once(body)).collect(),
        Node::Script { base, sub, sup } => once(base).chain(sub.iter_mut()).chain(sup.iter_mut()).collect(),
        Node::Nary { sub, sup, body, .. } => sub.iter_mut().chain(sup.iter_mut()).chain(once(body)).collect(),
        Node::Delim { items, .. } => items.iter_mut().collect(),
        Node::Matrix { rows } => rows.iter_mut().flatten().collect(),
        Node::Func { body, .. } | Node::Accent { body, .. } | Node::Bar { body, .. } | Node::GroupChr { body, .. } | Node::Boxed { body, .. } => {
            vec![body]
        }
        Node::Limit { base, lim, .. } => vec![base, lim],
        Node::EqArr { rows } => rows.iter_mut().collect(),
        Node::PreScript { sub, sup, base } => vec![sub, sup, base],
        Node::Props { node, .. } => children_mut(node),
        Node::Text(_) | Node::Styled { .. } | Node::Raw(_) => vec![],
    }
}

fn bare_mut(n: &mut Node) -> &mut Node {
    match n {
        Node::Props { node, .. } => bare_mut(node),
        other => other,
    }
}

/// The text a node carries, if it is a text-like leaf.
fn text_of(n: &Node) -> Option<&str> {
    match n.bare() {
        Node::Text(t) => Some(t),
        Node::Styled { text, .. } => Some(text),
        _ => None,
    }
}

fn node_units(n: &Node) -> usize {
    text_of(n).map_or(1, |t| t.chars().count())
}

/// Number of units in a sequence.
pub fn units(seq: &[Node]) -> usize {
    seq.iter().map(node_units).fold(0usize, usize::saturating_add)
}

/// Units before node `idx`.
fn start_of(seq: &[Node], idx: usize) -> usize {
    seq.iter().take(idx).map(node_units).fold(0usize, usize::saturating_add)
}

/// The node holding the unit that starts at `pos`, and the unit's offset inside it.
fn locate(seq: &[Node], pos: usize) -> Option<(usize, usize)> {
    let mut acc = 0usize;
    for (i, n) in seq.iter().enumerate() {
        let u = node_units(n);
        if pos < acc.saturating_add(u) {
            return Some((i, pos - acc));
        }
        acc = acc.saturating_add(u);
    }
    None
}

/// One entry per unit: the character of a text unit, `None` for a structure.
fn unit_chars(seq: &[Node]) -> Vec<Option<char>> {
    let mut out = vec![];
    for n in seq {
        match text_of(n) {
            Some(t) => out.extend(t.chars().map(Some)),
            None => out.push(None),
        }
    }
    out
}

/// The sequence at `path`.
pub fn seq_at<'a>(body: &'a Seq, path: &[(usize, usize)]) -> Option<&'a Seq> {
    if path.len() > MAX_DEPTH {
        return None;
    }
    let mut cur = body;
    for &(i, c) in path {
        cur = children(cur.get(i)?).get(c).copied()?;
    }
    Some(cur)
}

/// The sequence at `path`, mutable.
pub fn seq_at_mut<'a>(body: &'a mut Seq, path: &[(usize, usize)]) -> Option<&'a mut Seq> {
    if path.len() > MAX_DEPTH {
        return None;
    }
    let mut cur = body;
    for &(i, c) in path {
        let n = cur.get_mut(i)?;
        cur = children_mut(n).into_iter().nth(c)?;
    }
    Some(cur)
}

fn split_chars(t: &str, off: usize) -> (String, String) {
    (t.chars().take(off).collect(), t.chars().skip(off).collect())
}

/// Split a text-like node after `off` characters.
fn split_node(n: &Node, off: usize) -> Option<(Node, Node)> {
    match n {
        Node::Text(t) => {
            let (a, b) = split_chars(t, off);
            Some((Node::Text(a), Node::Text(b)))
        }
        Node::Styled { text, style } => {
            let (a, b) = split_chars(text, off);
            Some((Node::Styled { text: a, style: *style }, Node::Styled { text: b, style: *style }))
        }
        Node::Props { extra, node } => {
            let (a, b) = split_node(node, off)?;
            Some((Node::Props { extra: extra.clone(), node: Box::new(a) }, Node::Props { extra: extra.clone(), node: Box::new(b) }))
        }
        _ => None,
    }
}

/// Make unit position `pos` a boundary between nodes (splitting a text node if needed) and
/// return the index of the node that starts there.
fn boundary(seq: &mut Seq, pos: usize) -> usize {
    let mut acc = 0usize;
    let mut i = 0usize;
    while i < seq.len() {
        if acc >= pos {
            return i;
        }
        let u = seq.get(i).map_or(0, node_units);
        if acc.saturating_add(u) <= pos {
            acc = acc.saturating_add(u);
            i += 1;
            continue;
        }
        let off = pos - acc;
        if let Some((a, b)) = seq.get(i).and_then(|n| split_node(n, off)) {
            if let Some(slot) = seq.get_mut(i) {
                *slot = a;
            }
            seq.insert(i + 1, b);
            return i + 1;
        }
        return i + 1;
    }
    seq.len()
}

/// Join neighbouring plain text nodes and drop empty ones.
fn merge(seq: &mut Seq) {
    let old = std::mem::take(seq);
    for n in old {
        match n {
            Node::Text(t) if t.is_empty() => {}
            Node::Text(t) => {
                if let Some(Node::Text(prev)) = seq.last_mut() {
                    prev.push_str(&t);
                } else {
                    seq.push(Node::Text(t));
                }
            }
            other => seq.push(other),
        }
    }
}

/// Remove the blank text slots a template carries, so empty places are empty sequences.
fn strip_blanks(seq: &mut Seq, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    seq.retain(|n| !matches!(n, Node::Text(t) if t.is_empty()));
    for n in seq.iter_mut() {
        for child in children_mut(n) {
            strip_blanks(child, depth + 1);
        }
    }
}

/// Path (relative to `seq`) to the first empty child sequence, depth first.
fn first_empty(seq: &[Node], depth: usize) -> Option<Path> {
    if depth > MAX_DEPTH {
        return None;
    }
    for (i, n) in seq.iter().enumerate() {
        for (c, child) in children(n).into_iter().enumerate() {
            if units(child) == 0 {
                return Some(vec![(i, c)]);
            }
            if let Some(mut rest) = first_empty(child, depth + 1) {
                rest.insert(0, (i, c));
                return Some(rest);
            }
        }
    }
    None
}

/// Where Up / Down goes from child `c` of `node`, if the structure stacks its children.
fn vertical_neighbor(node: &Node, c: usize, up: bool) -> Option<usize> {
    match node.bare() {
        Node::Frac { .. } => match (c, up) {
            (0, false) => Some(1),
            (1, true) => Some(0),
            _ => None,
        },
        Node::Script { sub, sup, .. } => {
            let sub_i = sub.is_some().then_some(1usize);
            let sup_i = sup.is_some().then_some(1 + usize::from(sub.is_some()));
            if up {
                if Some(c) == sup_i {
                    None
                } else if Some(c) == sub_i {
                    sup_i.or(Some(0))
                } else {
                    sup_i
                }
            } else if Some(c) == sub_i {
                None
            } else if Some(c) == sup_i {
                sub_i.or(Some(0))
            } else {
                sub_i
            }
        }
        Node::Nary { sub, sup, .. } => {
            let sub_i = sub.is_some().then_some(0usize);
            let sup_i = sup.is_some().then_some(usize::from(sub.is_some()));
            if up {
                if Some(c) == sup_i { None } else { sup_i }
            } else if Some(c) == sub_i {
                None
            } else {
                sub_i
            }
        }
        Node::Limit { lower, .. } => match (c, up, *lower) {
            (0, false, true) | (0, true, false) => Some(1),
            (1, true, true) | (1, false, false) => Some(0),
            _ => None,
        },
        Node::Matrix { rows } => {
            let mut idx = 0usize;
            let mut at = None;
            for (r, row) in rows.iter().enumerate() {
                if c < idx + row.len() {
                    at = Some((r, c - idx));
                    break;
                }
                idx += row.len();
            }
            let (r, col) = at?;
            let tr = if up { r.checked_sub(1)? } else { r + 1 };
            let target = rows.get(tr)?;
            let tcol = col.min(target.len().checked_sub(1)?);
            let before: usize = rows.iter().take(tr).map(Vec::len).sum();
            Some(before + tcol)
        }
        Node::EqArr { rows } => {
            let t = if up { c.checked_sub(1)? } else { c + 1 };
            (t < rows.len()).then_some(t)
        }
        Node::Rad { deg: Some(_), .. } => match (c, up) {
            (1, true) => Some(0),
            (0, false) => Some(1),
            _ => None,
        },
        Node::PreScript { .. } => match (c, up) {
            (0, true) | (2, true) => Some(1),
            (1, false) | (2, false) => Some(0),
            _ => None,
        },
        _ => None,
    }
}

const GREEK: &[(&str, char)] = &[
    ("alpha", '\u{3B1}'),
    ("beta", '\u{3B2}'),
    ("gamma", '\u{3B3}'),
    ("delta", '\u{3B4}'),
    ("epsilon", '\u{3B5}'),
    ("zeta", '\u{3B6}'),
    ("eta", '\u{3B7}'),
    ("theta", '\u{3B8}'),
    ("iota", '\u{3B9}'),
    ("kappa", '\u{3BA}'),
    ("lambda", '\u{3BB}'),
    ("mu", '\u{3BC}'),
    ("nu", '\u{3BD}'),
    ("xi", '\u{3BE}'),
    ("omicron", '\u{3BF}'),
    ("pi", '\u{3C0}'),
    ("rho", '\u{3C1}'),
    ("sigma", '\u{3C3}'),
    ("tau", '\u{3C4}'),
    ("upsilon", '\u{3C5}'),
    ("phi", '\u{3C6}'),
    ("chi", '\u{3C7}'),
    ("psi", '\u{3C8}'),
    ("omega", '\u{3C9}'),
    ("Gamma", '\u{393}'),
    ("Delta", '\u{394}'),
    ("Theta", '\u{398}'),
    ("Lambda", '\u{39B}'),
    ("Xi", '\u{39E}'),
    ("Pi", '\u{3A0}'),
    ("Sigma", '\u{3A3}'),
    ("Phi", '\u{3A6}'),
    ("Psi", '\u{3A8}'),
    ("Omega", '\u{3A9}'),
    ("infty", '\u{221E}'),
];

/// Most characters one [`Editor::type_str`] call processes.
const MAX_TYPED: usize = 100_000;

/// A math tree being edited with a caret and an optional selection.
#[derive(Debug, Clone)]
pub struct Editor {
    math: Math,
    caret: Caret,
    /// Other end of the selection, a position in the caret's own sequence.
    anchor: Option<usize>,
}

impl Editor {
    /// Edit `math` with the caret at the end of the top row.
    pub fn new(math: Math) -> Editor {
        let mut e = Editor { math, caret: Caret::default(), anchor: None };
        e.caret.pos = units(&e.math.body);
        e
    }

    pub fn math(&self) -> &Math {
        &self.math
    }

    pub fn math_mut(&mut self) -> &mut Math {
        &mut self.math
    }

    pub fn into_math(self) -> Math {
        self.math
    }

    pub fn caret(&self) -> &Caret {
        &self.caret
    }

    /// Replace the whole equation (the caret goes to the end).
    pub fn set_math(&mut self, m: Math) {
        *self = Editor::new(m);
    }

    /// True when nothing has been typed.
    pub fn is_blank(&self) -> bool {
        units(&self.math.body) == 0
    }

    /// The selected range in the caret's sequence, if any.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret.pos).then(|| (a.min(self.caret.pos), a.max(self.caret.pos)))
    }

    /// The sequence the caret is in.
    pub fn seq(&self) -> &Seq {
        seq_at(&self.math.body, &self.caret.path).unwrap_or(&self.math.body)
    }

    fn seq_mut(&mut self) -> Option<&mut Seq> {
        seq_at_mut(&mut self.math.body, &self.caret.path)
    }

    fn len_here(&self) -> usize {
        units(self.seq())
    }

    /// Repair a caret that no longer points into the tree.
    fn fix(&mut self) {
        if seq_at(&self.math.body, &self.caret.path).is_none() {
            self.caret = Caret { path: vec![], pos: units(&self.math.body) };
            self.anchor = None;
        }
        let n = self.len_here();
        self.caret.pos = self.caret.pos.min(n);
        self.anchor = self.anchor.map(|a| a.min(n));
    }

    /// Put the caret at `c` (clamped into the tree), dropping any selection.
    pub fn set_caret(&mut self, c: Caret) {
        self.caret = c;
        self.anchor = None;
        self.fix();
    }

    /// Move the caret to `c` keeping the selection anchor, when `c` is in the same sequence
    /// (a mouse drag). Otherwise the caret just moves there.
    pub fn drag_caret(&mut self, c: Caret) {
        self.fix();
        if c.path == self.caret.path {
            let anchor = self.anchor.unwrap_or(self.caret.pos);
            self.caret.pos = c.pos;
            self.anchor = Some(anchor);
            self.fix();
        } else {
            self.set_caret(c);
        }
    }

    /// Select the whole top row.
    pub fn select_all(&mut self) {
        self.caret = Caret { path: vec![], pos: units(&self.math.body) };
        self.anchor = Some(0);
    }

    fn can_nest(&self) -> bool {
        self.caret.path.len() + 8 < MAX_DEPTH
    }

    // ---------- typing ----------

    /// Type text: every character as if typed on the keyboard.
    pub fn type_str(&mut self, s: &str) {
        for c in s.chars().take(MAX_TYPED) {
            self.type_char(c);
        }
    }

    /// Type one character.
    pub fn type_char(&mut self, c: char) {
        self.fix();
        match c {
            '^' => self.script(true),
            '_' => self.script(false),
            '/' => self.fraction(),
            '-' => self.insert_char('\u{2212}'),
            c if c.is_whitespace() || c.is_control() => {}
            c => {
                self.insert_char(c);
                if c.is_ascii_alphabetic() {
                    self.autoconvert();
                }
            }
        }
    }

    /// Insert a symbol from the palette, replacing the selection. No name conversion.
    pub fn insert_symbol(&mut self, c: char) {
        self.fix();
        self.insert_char(c);
    }

    fn take_range(&mut self, a: usize, b: usize) -> Vec<Node> {
        self.anchor = None;
        let out = match self.seq_mut() {
            Some(seq) => {
                let i = boundary(seq, a);
                let j = boundary(seq, b).min(seq.len());
                let i = i.min(j);
                seq.drain(i..j).collect()
            }
            None => vec![],
        };
        self.caret.pos = a;
        out
    }

    fn delete_range(&mut self, a: usize, b: usize) {
        let _ = self.take_range(a, b);
        if let Some(seq) = self.seq_mut() {
            merge(seq);
        }
    }

    fn drop_selection(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
        }
        self.anchor = None;
    }

    /// Insert nodes at the caret; the index of the first one.
    fn insert_nodes(&mut self, nodes: Vec<Node>) -> Option<usize> {
        let pos = self.caret.pos;
        let seq = self.seq_mut()?;
        let i = boundary(seq, pos).min(seq.len());
        seq.splice(i..i, nodes);
        Some(i)
    }

    fn insert_char(&mut self, c: char) {
        self.drop_selection();
        let pos = self.caret.pos;
        let Some(seq) = self.seq_mut() else { return };
        let i = boundary(seq, pos).min(seq.len());
        let prev = i.checked_sub(1).and_then(|p| seq.get_mut(p));
        if let Some(Node::Text(t)) = prev {
            t.push(c);
        } else if let Some(Node::Text(t)) = seq.get_mut(i) {
            t.insert(0, c);
        } else {
            seq.insert(i, Node::Text(c.to_string()));
        }
        self.caret.pos = pos + 1;
    }

    /// Where the term before the caret starts: just the last atom (`atom`, for a script base) or
    /// the whole run of letters, digits and structures (for a numerator).
    fn term_start(&self, atom: bool) -> usize {
        let cls = unit_chars(self.seq());
        let pos = self.caret.pos.min(cls.len());
        if pos == 0 {
            return 0;
        }
        if atom {
            return match cls.get(pos - 1) {
                Some(Some(c)) if c.is_ascii_digit() => {
                    let mut s = pos - 1;
                    while s > 0 && matches!(cls.get(s - 1), Some(Some(d)) if d.is_ascii_digit() || *d == '.') {
                        s -= 1;
                    }
                    s
                }
                _ => pos - 1,
            };
        }
        let mut s = pos;
        while s > 0 {
            match cls.get(s - 1) {
                Some(None) => s -= 1,
                Some(Some(c)) if c.is_alphanumeric() || *c == '.' || *c == '\u{2032}' => s -= 1,
                _ => break,
            }
        }
        s
    }

    fn script(&mut self, sup: bool) {
        if !self.can_nest() {
            return;
        }
        let base = if let Some((a, b)) = self.selection() {
            self.take_range(a, b)
        } else {
            if self.extend_script_before(sup) {
                return;
            }
            let (s, p) = (self.term_start(true), self.caret.pos);
            self.take_range(s, p)
        };
        let node = Node::Script { base, sub: (!sup).then(Vec::new), sup: sup.then(Vec::new) };
        let Some(i) = self.insert_nodes(vec![node]) else { return };
        self.caret.path.push((i, 1));
        self.caret.pos = 0;
        self.anchor = None;
    }

    /// The caret sits right after a script: add (or re-enter) the wanted part of it.
    fn extend_script_before(&mut self, sup: bool) -> bool {
        let pos = self.caret.pos;
        let Some(seq) = self.seq_mut() else { return false };
        let i = boundary(seq, pos).min(seq.len());
        let Some(p) = i.checked_sub(1) else { return false };
        let Some(Node::Script { sub, sup: up, .. }) = seq.get_mut(p).map(bare_mut) else { return false };
        if sup && up.is_none() {
            *up = Some(vec![]);
        } else if !sup && sub.is_none() {
            *sub = Some(vec![]);
        }
        let idx = if sup { 1 + usize::from(sub.is_some()) } else { 1 };
        self.caret.path.push((p, idx));
        self.caret.pos = self.len_here();
        self.anchor = None;
        true
    }

    fn fraction(&mut self) {
        if !self.can_nest() {
            return;
        }
        let num = if let Some((a, b)) = self.selection() {
            self.take_range(a, b)
        } else {
            let (s, p) = (self.term_start(false), self.caret.pos);
            self.take_range(s, p)
        };
        let filled = units(&num) > 0;
        let Some(i) = self.insert_nodes(vec![Node::Frac { num, den: vec![] }]) else { return };
        self.caret.path.push((i, usize::from(filled)));
        self.caret.pos = 0;
        self.anchor = None;
    }

    /// After a letter: turn a just-completed name (`alpha`, `sqrt`...) into its symbol.
    fn autoconvert(&mut self) {
        let cls = unit_chars(self.seq());
        let pos = self.caret.pos.min(cls.len());
        let mut s = pos;
        while s > 0 && matches!(cls.get(s - 1), Some(Some(c)) if c.is_ascii_alphabetic()) {
            s -= 1;
        }
        let run: String = cls.get(s..pos).unwrap_or(&[]).iter().filter_map(|c| *c).collect();
        if run.ends_with("sqrt") && self.can_nest() {
            self.delete_range(pos - 4, pos);
            if let Some(i) = self.insert_nodes(vec![Node::Rad { deg: None, body: vec![] }]) {
                self.caret.path.push((i, 0));
                self.caret.pos = 0;
            }
            return;
        }
        let exact = GREEK.iter().find(|(n, _)| *n == run);
        let suffix = || GREEK.iter().filter(|(n, _)| n.len() >= 4 && run.ends_with(n)).max_by_key(|(n, _)| n.len());
        if let Some((name, sym)) = exact.or_else(suffix) {
            let n = name.chars().count();
            self.delete_range(pos - n, pos);
            self.insert_char(*sym);
        }
    }

    // ---------- templates ----------

    /// Insert a palette structure at the caret. A script, fraction or accent takes the term
    /// before the caret (or the selection) as its base; other structures wrap the selection
    /// into their first blank. The caret lands in the first blank place.
    pub fn insert_template(&mut self, t: &Math) {
        self.fix();
        if !self.can_nest() {
            return;
        }
        let mut nodes = t.body.clone();
        strip_blanks(&mut nodes, 0);
        if nodes.is_empty() {
            return;
        }
        let single = nodes.len() == 1;
        // The part that takes what is before the caret, if the structure has one.
        let taker = match nodes.first().map(Node::bare) {
            Some(Node::Script { base, .. }) if single && base.is_empty() => Some((true, false)),
            Some(Node::Accent { body, .. } | Node::Bar { body, .. } | Node::GroupChr { body, .. }) if single && body.is_empty() => Some((true, true)),
            Some(Node::Frac { num, den }) if single && num.is_empty() && den.is_empty() => Some((false, false)),
            _ => None,
        };
        if let Some((atom, close)) = taker {
            let taken = if let Some((a, b)) = self.selection() {
                self.take_range(a, b)
            } else {
                let (s, p) = (self.term_start(atom), self.caret.pos);
                self.take_range(s, p)
            };
            let filled = units(&taken) > 0;
            if let Some(n) = nodes.first_mut()
                && let Some(first) = children_mut(bare_mut(n)).into_iter().next()
            {
                *first = taken;
            }
            let Some(i) = self.insert_nodes(nodes) else { return };
            if close && filled {
                self.caret.pos += 1;
            } else {
                // First place still blank: scripts go to their script, a fraction to its
                // denominator, an empty accent into its body.
                let c = usize::from(!(close && !filled) && (filled || atom));
                self.caret.path.push((i, c));
                self.caret.pos = 0;
            }
            self.anchor = None;
            return;
        }
        let selected = self.selection().map(|(a, b)| self.take_range(a, b)).unwrap_or_default();
        let target = first_empty(&nodes, 0);
        let mut land = units(&selected);
        if let Some(rel) = &target
            && !selected.is_empty()
            && let Some(slot) = seq_at_mut(&mut nodes, rel)
        {
            *slot = selected;
        } else {
            land = 0;
        }
        let count = units(&nodes);
        let Some(i) = self.insert_nodes(nodes) else { return };
        match target {
            Some(mut rel) => {
                if let Some(first) = rel.first_mut() {
                    first.0 += i;
                }
                self.caret.path.extend(rel);
                self.caret.pos = land;
            }
            None => self.caret.pos += count,
        }
        self.anchor = None;
    }

    // ---------- keys ----------

    /// Press a navigation or deletion key; `shift` extends the selection (Left, Right, Home, End).
    pub fn key(&mut self, key: Key, shift: bool) {
        self.fix();
        match key {
            Key::Backspace => self.backspace(),
            Key::Delete => self.delete_forward(),
            Key::Left | Key::Right | Key::Home | Key::End if shift => self.extend(key),
            Key::Left | Key::Right => {
                if let Some((a, b)) = self.selection() {
                    self.caret.pos = if key == Key::Left { a } else { b };
                    self.anchor = None;
                } else {
                    self.anchor = None;
                    if key == Key::Left { self.move_left() } else { self.move_right() }
                }
            }
            Key::Up | Key::Down => {
                self.anchor = None;
                self.move_vertical(key == Key::Up);
            }
            Key::Home | Key::End => {
                self.anchor = None;
                let to_start = key == Key::Home;
                let edge = if to_start { 0 } else { self.len_here() };
                if self.caret.pos == edge {
                    self.caret.path.clear();
                    self.caret.pos = if to_start { 0 } else { units(&self.math.body) };
                } else {
                    self.caret.pos = edge;
                }
            }
        }
        self.fix();
    }

    fn extend(&mut self, key: Key) {
        let len = self.len_here();
        let pos = self.caret.pos;
        let to = match key {
            Key::Left => pos.saturating_sub(1),
            Key::Right => (pos + 1).min(len),
            Key::Home => 0,
            _ => len,
        };
        if self.anchor.is_none() {
            self.anchor = Some(pos);
        }
        self.caret.pos = to;
        if self.anchor == Some(to) {
            self.anchor = None;
        }
    }

    /// Facts about the unit at `pos`: (node index, is text, child count, is a script).
    fn unit_info(&self, pos: usize) -> Option<(usize, bool, usize, bool)> {
        let seq = self.seq();
        let (i, _) = locate(seq, pos)?;
        let n = seq.get(i)?;
        Some((i, text_of(n).is_some(), children(n).len(), matches!(n.bare(), Node::Script { .. })))
    }

    fn move_right(&mut self) {
        let pos = self.caret.pos;
        if pos < self.len_here() {
            match self.unit_info(pos) {
                Some((i, false, kids, script)) if kids > 0 && self.caret.path.len() < MAX_DEPTH => {
                    self.caret.path.push((i, 0));
                    self.caret.pos = 0;
                    if script {
                        // Over the base letter, not in front of it (that is where we came from).
                        self.caret.pos = self.len_here().min(1);
                    }
                }
                _ => self.caret.pos = pos + 1,
            }
        } else {
            self.leave_right();
        }
    }

    fn move_left(&mut self) {
        let pos = self.caret.pos;
        if pos > 0 {
            match self.unit_info(pos - 1) {
                Some((i, false, kids, _)) if kids > 0 && self.caret.path.len() < MAX_DEPTH => {
                    self.caret.path.push((i, kids - 1));
                    self.caret.pos = self.len_here();
                }
                _ => self.caret.pos = pos - 1,
            }
        } else {
            self.leave_left();
        }
    }

    fn leave_right(&mut self) {
        let Some((i, c)) = self.caret.path.pop() else { return };
        let kids = self.seq().get(i).map_or(0, |n| children(n).len());
        if c + 1 < kids {
            self.caret.path.push((i, c + 1));
            self.caret.pos = 0;
        } else {
            self.caret.pos = start_of(self.seq(), i) + 1;
        }
    }

    fn leave_left(&mut self) {
        let Some((i, c)) = self.caret.path.pop() else { return };
        if c > 0 {
            self.caret.path.push((i, c - 1));
            self.caret.pos = self.len_here();
        } else {
            self.caret.pos = start_of(self.seq(), i);
        }
    }

    fn move_vertical(&mut self, up: bool) {
        let mut path = self.caret.path.clone();
        let pos = self.caret.pos;
        while let Some((i, c)) = path.pop() {
            let next = seq_at(&self.math.body, &path).and_then(|s| s.get(i)).and_then(|n| vertical_neighbor(n, c, up));
            if let Some(nc) = next {
                path.push((i, nc));
                let n = seq_at(&self.math.body, &path).map_or(0, |s| units(s));
                self.caret = Caret { path, pos: pos.min(n) };
                return;
            }
        }
        self.caret = Caret { path: vec![], pos: if up { 0 } else { units(&self.math.body) } };
    }

    fn backspace(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
            return;
        }
        self.anchor = None;
        let pos = self.caret.pos;
        if pos > 0 {
            self.delete_range(pos - 1, pos);
        } else {
            self.dissolve();
        }
    }

    fn delete_forward(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.delete_range(a, b);
            return;
        }
        self.anchor = None;
        let pos = self.caret.pos;
        if pos < self.len_here() {
            self.delete_range(pos, pos + 1);
        } else {
            let _ = self.remove_if_empty();
        }
    }

    /// The structure the caret is in, when every one of its places is empty: remove it.
    fn remove_if_empty(&mut self) -> bool {
        let Some(&(i, _)) = self.caret.path.last() else { return false };
        let mut parent_path = self.caret.path.clone();
        parent_path.pop();
        let empty = seq_at(&self.math.body, &parent_path).and_then(|s| s.get(i)).is_some_and(|n| children(n).iter().all(|k| units(k) == 0));
        if !empty {
            return false;
        }
        self.caret.path = parent_path;
        let start = start_of(self.seq(), i);
        if let Some(seq) = self.seq_mut() {
            if i < seq.len() {
                seq.remove(i);
            }
            merge(seq);
        }
        self.caret.pos = start;
        true
    }

    /// Backspace at the start of a place: remove an empty structure, drop an empty script part,
    /// unwrap a structure into its contents, or step out to the left.
    fn dissolve(&mut self) {
        let Some(&(i, c)) = self.caret.path.last() else { return };
        if self.remove_if_empty() {
            return;
        }
        let mut parent_path = self.caret.path.clone();
        parent_path.pop();
        let facts = seq_at(&self.math.body, &parent_path).and_then(|s| s.get(i)).map(|n| {
            let kids = children(n);
            (matches!(n.bare(), Node::Script { .. }), kids.get(c).is_none_or(|k| units(k) == 0), kids.iter().take(c).map(|k| units(k)).sum::<usize>())
        });
        let Some((script, this_empty, before)) = facts else { return };
        if script {
            if c > 0 && this_empty {
                self.drop_script_part(parent_path, i, c);
            } else {
                self.leave_left();
            }
        } else if c == 0 || this_empty {
            self.unwrap_node(parent_path, i, before);
        } else {
            self.leave_left();
        }
    }

    fn drop_script_part(&mut self, parent_path: Path, i: usize, c: usize) {
        let Some(seq) = seq_at_mut(&mut self.math.body, &parent_path) else { return };
        let Some(Node::Script { base, sub, sup }) = seq.get_mut(i).map(bare_mut) else { return };
        if sub.is_some() && c == 1 {
            *sub = None;
        } else {
            *sup = None;
        }
        let base_units = units(base);
        if sub.is_none() && sup.is_none() {
            let flat = std::mem::take(base);
            let start = start_of(seq, i);
            seq.splice(i..=i, flat);
            merge(seq);
            self.caret = Caret { path: parent_path, pos: start + base_units };
        } else {
            self.caret.path = parent_path;
            self.caret.path.push((i, 0));
            self.caret.pos = base_units;
        }
    }

    fn unwrap_node(&mut self, parent_path: Path, i: usize, before: usize) {
        let Some(seq) = seq_at_mut(&mut self.math.body, &parent_path) else { return };
        if i >= seq.len() {
            return;
        }
        let mut node = seq.remove(i);
        let mut flat: Vec<Node> = vec![];
        for k in children_mut(&mut node) {
            flat.extend(std::mem::take(k));
        }
        let start = start_of(seq, i);
        seq.splice(i..i, flat);
        merge(seq);
        self.caret = Caret { path: parent_path, pos: start + before };
    }

    /// The tree for display: every empty place holds a box character so it can be seen and
    /// clicked. The edited tree itself is untouched.
    pub fn display_math(&self) -> Math {
        fn fill(seq: &mut Seq, depth: usize) {
            if depth > MAX_DEPTH {
                return;
            }
            for n in seq.iter_mut() {
                for child in children_mut(n) {
                    if units(child) == 0 {
                        *child = vec![Node::Text("\u{25A1}".into())];
                    } else {
                        fill(child, depth + 1);
                    }
                }
            }
        }
        let mut m = self.math.clone();
        fill(&mut m.body, 0);
        m
    }

    /// True when the caret points at a real place of the tree (tests, debug).
    pub fn is_valid(&self) -> bool {
        seq_at(&self.math.body, &self.caret.path).is_some_and(|s| self.caret.pos <= units(s))
    }
}

#[cfg(test)]
mod tests;
