//! The "linear" format: equations as typed text, e.g. `x^2 + sqrt(a)/b`, `pi`, `a<=b`.
//!
//! [`from_linear`] is a port of (and superset of) the old `pretty_equation` dialog helper: `^`,
//! `*`, `sqrt`, `<=`, `>=`, `!=`, `pi`, `+-` all keep working, and `a/b`, `x_1` and Greek names
//! now build real structure. [`to_linear`] prints a tree back in the same syntax (Unicode symbols
//! are written as themselves), so `from_linear(to_linear(m))` reproduces canonical trees.

use crate::{MAX_DEPTH, Math, Node, Seq};

const GREEK: &[(&str, char)] = &[
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ε'),
    ("varepsilon", 'ϵ'),
    ("zeta", 'ζ'),
    ("eta", 'η'),
    ("theta", 'θ'),
    ("vartheta", 'ϑ'),
    ("iota", 'ι'),
    ("kappa", 'κ'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("nu", 'ν'),
    ("xi", 'ξ'),
    ("omicron", 'ο'),
    ("pi", 'π'),
    ("varpi", 'ϖ'),
    ("rho", 'ρ'),
    ("sigma", 'σ'),
    ("varsigma", 'ς'),
    ("tau", 'τ'),
    ("upsilon", 'υ'),
    ("phi", 'φ'),
    ("varphi", 'ϕ'),
    ("chi", 'χ'),
    ("psi", 'ψ'),
    ("omega", 'ω'),
    ("Gamma", 'Γ'),
    ("Delta", 'Δ'),
    ("Theta", 'Θ'),
    ("Lambda", 'Λ'),
    ("Xi", 'Ξ'),
    ("Pi", 'Π'),
    ("Sigma", 'Σ'),
    ("Phi", 'Φ'),
    ("Psi", 'Ψ'),
    ("Omega", 'Ω'),
];

const FUNCS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln", "exp", "lim", "max", "min", "det",
    "gcd",
];

const ACCENTS: &[(&str, char)] = &[
    ("hat", '\u{0302}'),
    ("tilde", '\u{0303}'),
    ("bar", '\u{0305}'),
    ("dot", '\u{0307}'),
    ("ddot", '\u{0308}'),
    ("vec", '\u{20D7}'),
    ("breve", '\u{0306}'),
    ("check", '\u{030C}'),
    ("acute", '\u{0301}'),
    ("grave", '\u{0300}'),
];

const NARY: &[(&str, char)] =
    &[("sum", '∑'), ("prod", '∏'), ("int", '∫'), ("iint", '∬'), ("iiint", '∭'), ("oint", '∮'), ("bigcup", '⋃'), ("bigcap", '⋂')];

const NARY_CHARS: &[char] = &['∑', '∏', '∫', '∬', '∭', '∮', '⋃', '⋂'];

// ---- parsing ------------------------------------------------------------------------------

struct Parser {
    c: Vec<char>,
    pos: usize,
    depth: usize,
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

fn push_node(out: &mut Seq, n: Node) {
    match n {
        Node::Text(t) => push_text(out, &t),
        n => out.push(n),
    }
}

/// Parse typed text into an equation. Never fails; bad input stays literal text.
pub fn from_linear(s: &str) -> Math {
    let mut p = Parser { c: s.chars().collect(), pos: 0, depth: 0 };
    Math { body: p.seq() }
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.pos).copied()
    }
    fn at(&self, off: usize) -> Option<char> {
        self.c.get(self.pos + off).copied()
    }

    /// Index of the `)` matching the `(` at `open`, if any.
    fn matching(&self, open: usize, o: char, cl: char) -> Option<usize> {
        let mut d = 0usize;
        for i in open..self.c.len() {
            let ch = *self.c.get(i)?;
            if ch == o {
                d += 1;
            } else if ch == cl {
                d = d.saturating_sub(1);
                if d == 0 {
                    return Some(i);
                }
            }
        }
        None
    }

    fn sub(&self, from: usize, to: usize) -> Parser {
        Parser { c: self.c.get(from..to).map(|s| s.to_vec()).unwrap_or_default(), pos: 0, depth: self.depth + 1 }
    }

    /// Parse a balanced `(...)` group at the cursor; returns the inner sequence.
    fn group(&mut self) -> Option<Seq> {
        if self.depth >= MAX_DEPTH || self.peek() != Some('(') {
            return None;
        }
        let m = self.matching(self.pos, '(', ')')?;
        let inner = self.sub(self.pos + 1, m).seq();
        self.pos = m + 1;
        Some(inner)
    }

    fn seq(&mut self) -> Seq {
        let mut out = Seq::new();
        while let Some(ch) = self.peek() {
            match ch {
                '(' => {
                    let start = self.pos;
                    match self.group() {
                        Some(inner) => out.push(Node::Delim { open: "(".into(), close: ")".into(), sep: "|".into(), items: vec![inner] }),
                        None => {
                            self.pos = start + 1;
                            push_text(&mut out, "(");
                        }
                    }
                }
                '^' | '_' => {
                    self.pos += 1;
                    let operand = self.atom(false);
                    attach_script(&mut out, ch == '^', operand);
                }
                '/' => {
                    self.pos += 1;
                    let num = take_numerator(&mut out);
                    let den = self.operand(true);
                    out.push(Node::Frac { num, den });
                }
                '*' => {
                    self.pos += 1;
                    push_text(&mut out, "·");
                }
                '<' if self.at(1) == Some('=') => {
                    self.pos += 2;
                    push_text(&mut out, "≤");
                }
                '>' if self.at(1) == Some('=') => {
                    self.pos += 2;
                    push_text(&mut out, "≥");
                }
                '!' if self.at(1) == Some('=') => {
                    self.pos += 2;
                    push_text(&mut out, "≠");
                }
                '+' if self.at(1) == Some('-') => {
                    self.pos += 2;
                    push_text(&mut out, "±");
                }
                '-' if self.at(1) == Some('>') => {
                    self.pos += 2;
                    push_text(&mut out, "→");
                }
                '√' => {
                    self.pos += 1;
                    let n = self.radical();
                    out.push(n);
                }
                '■' if self.at(1) == Some('(') => {
                    self.pos += 1;
                    match self.matrix() {
                        Some(n) => out.push(n),
                        None => push_text(&mut out, "■"),
                    }
                }
                c if NARY_CHARS.contains(&c) => {
                    self.pos += 1;
                    let n = self.nary(c);
                    out.push(n);
                }
                c if c.is_ascii_alphabetic() => {
                    let w = self.word();
                    match self.special(&w) {
                        Some(n) => push_node(&mut out, n),
                        None => push_text(&mut out, &w),
                    }
                }
                c => {
                    self.pos += 1;
                    push_text(&mut out, &c.to_string());
                }
            }
        }
        out
    }

    fn word(&mut self) -> String {
        let mut w = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                w.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        w
    }

    /// A word with meaning (Greek letter, `sqrt`, function, accent, n-ary). Consumes input only
    /// when it returns `Some`.
    fn special(&mut self, w: &str) -> Option<Node> {
        if let Some((_, g)) = GREEK.iter().find(|(n, _)| *n == w) {
            return Some(Node::Text(g.to_string()));
        }
        match w {
            "sqrt" => return Some(self.radical()),
            "inf" | "infty" => return Some(Node::Text("∞".into())),
            "times" => return Some(Node::Text("×".into())),
            _ => {}
        }
        if let Some((_, op)) = NARY.iter().find(|(n, _)| *n == w) {
            return Some(self.nary(*op));
        }
        if self.peek() == Some('(') && self.depth < MAX_DEPTH {
            if FUNCS.contains(&w) {
                let body = self.group()?;
                return Some(Node::Func { name: w.to_string(), body });
            }
            if let Some((_, ch)) = ACCENTS.iter().find(|(n, _)| *n == w) {
                let body = self.group()?;
                return Some(Node::Accent { ch: *ch, body });
            }
        }
        None
    }

    fn radical(&mut self) -> Node {
        let mut deg = None;
        if self.peek() == Some('[')
            && let Some(m) = self.matching(self.pos, '[', ']')
            && self.depth < MAX_DEPTH
        {
            deg = Some(self.sub(self.pos + 1, m).seq());
            self.pos = m + 1;
        }
        let body = self.operand(true);
        Node::Rad { deg, body }
    }

    fn nary(&mut self, op: char) -> Node {
        let (mut sub, mut sup) = (None, None);
        for _ in 0..2 {
            match self.peek() {
                Some('_') if sub.is_none() => {
                    self.pos += 1;
                    sub = Some(self.atom(false));
                }
                Some('^') if sup.is_none() => {
                    self.pos += 1;
                    sup = Some(self.atom(false));
                }
                _ => break,
            }
        }
        let body = self.operand(true);
        Node::Nary { op, sub, sup, body }
    }

    fn matrix(&mut self) -> Option<Node> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        let m = self.matching(self.pos, '(', ')')?;
        let (from, to) = (self.pos + 1, m);
        let mut rows: Vec<Vec<Seq>> = vec![];
        let mut row: Vec<Seq> = vec![];
        let (mut depth, mut start) = (0usize, from);
        for i in from..=to {
            let ch = if i == to { '@' } else { *self.c.get(i)? };
            match ch {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                '&' | '@' if depth == 0 => {
                    row.push(self.sub(start, i).seq());
                    start = i + 1;
                    if ch == '@' {
                        rows.push(std::mem::take(&mut row));
                    }
                }
                _ => {}
            }
        }
        self.pos = m + 1;
        Some(Node::Matrix { rows })
    }

    /// An atom followed by any scripts, used for denominators, radicands and n-ary bodies.
    fn operand(&mut self, full_word: bool) -> Seq {
        if self.depth >= MAX_DEPTH {
            return vec![];
        }
        self.depth += 1;
        let mut out = self.atom(full_word);
        while let Some(ch @ ('^' | '_')) = self.peek() {
            self.pos += 1;
            let operand = self.atom(false);
            attach_script(&mut out, ch == '^', operand);
        }
        self.depth -= 1;
        out
    }

    /// One atom: a parenthesised group (parens stripped), a number, a word or a single symbol.
    fn atom(&mut self, full_word: bool) -> Seq {
        let Some(ch) = self.peek() else { return vec![] };
        if ch == '(' {
            let start = self.pos;
            return match self.group() {
                Some(inner) => inner,
                None => {
                    self.pos = start + 1;
                    vec![Node::Text("(".into())]
                }
            };
        }
        if ch == '√' {
            self.pos += 1;
            return vec![self.radical()];
        }
        let signed = (ch == '+' || ch == '-') && self.at(1).is_some_and(|c| c.is_ascii_digit());
        if ch.is_ascii_digit() || signed {
            let mut s = String::new();
            if signed {
                s.push(ch);
                self.pos += 1;
            }
            while let Some(d) = self.peek() {
                let dot = d == '.' && self.at(1).is_some_and(|c| c.is_ascii_digit());
                if d.is_ascii_digit() || dot {
                    s.push(d);
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return vec![Node::Text(s)];
        }
        if (ch == '+' || ch == '-') && self.at(1).is_some_and(|c| c.is_alphabetic()) {
            self.pos += 1;
            let mut rest = self.atom(false);
            let mut out = vec![Node::Text(ch.to_string())];
            out.append(&mut rest);
            let mut merged = Seq::new();
            for n in out {
                push_node(&mut merged, n);
            }
            return merged;
        }
        if ch.is_ascii_alphabetic() {
            let start = self.pos;
            let w = self.word();
            if let Some(n) = self.special(&w) {
                return vec![n];
            }
            if full_word {
                return vec![Node::Text(w)];
            }
            self.pos = start + 1;
            return vec![Node::Text(ch.to_string())];
        }
        self.pos += 1;
        vec![Node::Text(ch.to_string())]
    }
}

/// Remove and return the base a script attaches to.
fn pop_base(out: &mut Seq) -> Seq {
    match out.pop() {
        None => vec![],
        Some(Node::Text(t)) => {
            let chars: Vec<char> = t.chars().collect();
            let mut i = chars.len();
            if chars.last().is_some_and(|c| c.is_ascii_digit()) {
                while i > 0 && chars.get(i - 1).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                    i -= 1;
                }
            } else {
                i = i.saturating_sub(1);
            }
            let head: String = chars.iter().take(i).collect();
            let tail: String = chars.iter().skip(i).collect();
            if !head.is_empty() {
                out.push(Node::Text(head));
            }
            vec![Node::Text(tail)]
        }
        Some(n) => vec![n],
    }
}

fn attach_script(out: &mut Seq, sup: bool, operand: Seq) {
    if let Some(Node::Script { sub: s, sup: p, .. }) = out.last_mut() {
        let slot = if sup { p } else { s };
        if slot.is_none() {
            *slot = Some(operand);
            return;
        }
    }
    let base = pop_base(out);
    let (sub, sup_v) = if sup { (None, Some(operand)) } else { (Some(operand), None) };
    out.push(Node::Script { base, sub, sup: sup_v });
}

fn take_numerator(out: &mut Seq) -> Seq {
    match out.pop() {
        None => vec![],
        Some(Node::Text(t)) => {
            let chars: Vec<char> = t.chars().collect();
            let mut i = chars.len();
            while i > 0 && chars.get(i - 1).is_some_and(|c| c.is_alphanumeric() || *c == '.') {
                i -= 1;
            }
            let head: String = chars.iter().take(i).collect();
            let tail: String = chars.iter().skip(i).collect();
            if !head.is_empty() {
                out.push(Node::Text(head));
            }
            if tail.is_empty() { vec![] } else { vec![Node::Text(tail)] }
        }
        Some(Node::Delim { open, close, items, .. }) if open == "(" && close == ")" && items.len() == 1 => {
            items.into_iter().next().unwrap_or_default()
        }
        Some(n) => vec![n],
    }
}

// ---- printing -----------------------------------------------------------------------------

/// Print an equation in the linear format.
pub fn to_linear(m: &Math) -> String {
    let mut out = String::new();
    seq(&mut out, &m.body, 0);
    out
}

fn lin(s: &Seq, depth: usize) -> String {
    let mut o = String::new();
    seq(&mut o, s, depth);
    o
}

fn run_atomic(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '.')
}

fn number(s: &str) -> bool {
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn script_atomic(s: &str) -> bool {
    number(s) || (s.chars().count() == 1 && s.chars().all(|c| c.is_alphabetic()))
}

fn base_atomic(s: &str) -> bool {
    (s.chars().count() == 1 && s.chars().all(|c| c.is_alphabetic())) || (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

fn paren(s: String, atomic: bool) -> String {
    if atomic { s } else { format!("({s})") }
}

fn seq(out: &mut String, s: &Seq, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let d = depth + 1;
    for n in s {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Frac { num, den } => {
                let (a, b) = (lin(num, d), lin(den, d));
                let glued = out.chars().last().is_some_and(|c| c.is_alphanumeric() || c == '.');
                let na = run_atomic(&a) && !glued;
                out.push_str(&paren(a, na));
                out.push('/');
                let da = run_atomic(&b);
                out.push_str(&paren(b, da));
            }
            Node::Rad { deg, body } => {
                out.push('√');
                if let Some(dg) = deg {
                    out.push('[');
                    out.push_str(&lin(dg, d));
                    out.push(']');
                }
                out.push_str(&format!("({})", lin(body, d)));
            }
            Node::Script { base, sub, sup } => {
                let b = lin(base, d);
                let ba = base_atomic(&b) || matches!(base.as_slice(), [Node::Delim { .. }]);
                out.push_str(&paren(b, ba));
                if let Some(s) = sub {
                    let t = lin(s, d);
                    let a = script_atomic(&t);
                    out.push('_');
                    out.push_str(&paren(t, a));
                }
                if let Some(s) = sup {
                    let t = lin(s, d);
                    let a = script_atomic(&t);
                    out.push('^');
                    out.push_str(&paren(t, a));
                }
            }
            Node::Nary { op, sub, sup, body } => {
                out.push(*op);
                if let Some(s) = sub {
                    let t = lin(s, d);
                    let a = script_atomic(&t);
                    out.push('_');
                    out.push_str(&paren(t, a));
                }
                if let Some(s) = sup {
                    let t = lin(s, d);
                    let a = script_atomic(&t);
                    out.push('^');
                    out.push_str(&paren(t, a));
                }
                out.push_str(&format!("({})", lin(body, d)));
            }
            Node::Delim { open, close, sep, items } => {
                out.push_str(open);
                let parts: Vec<String> = items.iter().map(|i| lin(i, d)).collect();
                out.push_str(&parts.join(sep));
                out.push_str(close);
            }
            Node::Matrix { rows } => {
                let rs: Vec<String> = rows.iter().map(|r| r.iter().map(|c| lin(c, d)).collect::<Vec<_>>().join("&")).collect();
                out.push_str(&format!("■({})", rs.join("@")));
            }
            Node::Func { name, body } => out.push_str(&format!("{name}({})", lin(body, d))),
            Node::Accent { ch, body } => match ACCENTS.iter().find(|(_, c)| c == ch) {
                Some((name, _)) => out.push_str(&format!("{name}({})", lin(body, d))),
                None => {
                    out.push_str(&lin(body, d));
                    out.push(*ch);
                }
            },
            Node::Raw(_) => out.push('□'),
        }
    }
}
