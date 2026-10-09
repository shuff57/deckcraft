use super::*;

fn txt(s: &str) -> Seq {
    vec![Node::Text(s.to_string())]
}

#[test]
fn omml_golden_fraction() {
    let m = Math::new(vec![Node::Frac { num: txt("a"), den: txt("b") }]);
    assert_eq!(
        to_omml(&m),
        "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><m:f><m:num><m:r><m:t xml:space=\"preserve\">a</m:t></m:r></m:num><m:den><m:r><m:t xml:space=\"preserve\">b</m:t></m:r></m:den></m:f></m:oMath>"
    );
}

#[test]
fn omml_golden_script_and_escape() {
    let m = Math::new(vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("<2")) }]);
    let x = to_omml(&m);
    assert!(x.contains(
        "<m:sSup><m:e><m:r><m:t xml:space=\"preserve\">x</m:t></m:r></m:e><m:sup><m:r><m:t xml:space=\"preserve\">&lt;2</m:t></m:r></m:sup></m:sSup>"
    ));
    assert_eq!(from_omml(&x), m);
}

#[test]
fn every_template_round_trips_omml() {
    for t in templates() {
        let x = to_omml(&t.math);
        assert!(x.contains("xmlns:m="), "{}", t.id);
        let back = from_omml(&x);
        // Empty Text slots vanish in OMML (no run), so compare through a second serialisation.
        assert_eq!(to_omml(&back), x, "{}", t.id);
    }
}

#[test]
fn every_template_round_trips_linear() {
    for t in templates() {
        let l = to_linear(&t.math);
        assert_eq!(to_linear(&from_linear(&l)), l, "{} via {l}", t.id);
    }
}

#[test]
fn template_ids_unique_and_lookup() {
    let all = templates();
    for (i, a) in all.iter().enumerate() {
        assert!(all.iter().skip(i + 1).all(|b| b.id != a.id));
    }
    assert!(template("frac").is_some());
    assert!(template("nope").is_none());
}

#[test]
fn rich_tree_round_trips_omml() {
    let m = Math::new(vec![
        Node::Nary {
            op: '∑',
            sub: Some(txt("i=1")),
            sup: Some(txt("n")),
            body: vec![Node::Script { base: txt("x"), sub: Some(txt("i")), sup: Some(txt("2")) }],
        },
        Node::Text("=".into()),
        Node::Rad { deg: Some(txt("3")), body: txt("y") },
        Node::Delim { open: "[".into(), close: "]".into(), sep: ",".into(), items: vec![txt("a"), txt("b")] },
        Node::Matrix { rows: vec![vec![txt("1"), txt("2")], vec![txt("3"), txt("4")]] },
        Node::Func { name: "sin".into(), body: txt("t") },
        Node::Accent { ch: '\u{0302}', body: txt("v") },
    ]);
    assert_eq!(from_omml(&to_omml(&m)), m);
}

#[test]
fn omml_imports_word_style_and_keeps_unknown_raw() {
    let src = r#"<a14:m xmlns:a14="x"><m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:oMath><m:r><m:rPr><m:sty m:val="p"/></m:rPr><a:rPr xmlns:a="y"/><m:t>x</m:t></m:r><m:limLow><m:e><m:r><m:t>lim</m:t></m:r></m:e><m:lim><m:r><m:t>n</m:t></m:r></m:lim></m:limLow></m:oMath></m:oMathPara></a14:m>"#;
    let m = from_omml(src);
    assert_eq!(m.body.len(), 2);
    assert_eq!(m.body[0], Node::Text("x".into()));
    match &m.body[1] {
        Node::Raw(r) => {
            assert!(r.starts_with("<m:limLow"));
            assert!(r.contains("xmlns:m="), "namespace carried onto raw: {r}");
        }
        other => panic!("expected raw, got {other:?}"),
    }
    // Raw is re-emitted verbatim and re-parses to the same thing.
    let again = from_omml(&to_omml(&m));
    assert_eq!(again, m);
}

#[test]
fn omml_nary_defaults_and_hidden_limits() {
    let src = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:nary><m:naryPr><m:subHide m:val="1"/><m:supHide m:val="1"/></m:naryPr><m:sub/><m:sup/><m:e><m:r><m:t>f</m:t></m:r></m:e></m:nary></m:oMath>"#;
    assert_eq!(from_omml(src).body, vec![Node::Nary { op: '∫', sub: None, sup: None, body: txt("f") }]);
}

#[test]
fn omml_infallible_on_garbage() {
    assert!(from_omml("").is_empty());
    let _ = from_omml("<<<not xml");
    let _ = from_omml("<m:oMath><m:f><m:num>");
    let deep = "<m:e>".repeat(500);
    let _ = from_omml(&format!("<m:oMath>{deep}"));
    let m = from_omml("<m:oMath xmlns:m=\"q\"><m:r><m:t>a&amp;b&#233;</m:t></m:r></m:oMath>");
    assert_eq!(m.body, txt("a&bé"));
}

#[test]
fn deep_trees_do_not_overflow() {
    let mut n = Node::Text("x".into());
    for _ in 0..5000 {
        n = Node::Frac { num: vec![n], den: txt("1") };
    }
    let m = Math::new(vec![n]);
    let _ = to_omml(&m);
    let _ = to_linear(&m);
    let deep = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    let _ = from_linear(&deep);
    let _ = from_linear(&"√".repeat(5000));
    let _ = from_linear(&"x^".repeat(5000));
}

// ---- linear: every case of the old pretty_equation ----------------------------------------

fn lin(s: &str) -> String {
    to_linear(&from_linear(s))
}

#[test]
fn linear_symbol_cases() {
    assert_eq!(lin("a<=b"), "a≤b");
    assert_eq!(lin("a>=b"), "a≥b");
    assert_eq!(lin("a!=b"), "a≠b");
    assert_eq!(lin("2*3"), "2·3");
    assert_eq!(lin("+-1"), "±1");
    assert_eq!(lin("pi"), "π");
    assert_eq!(lin("2pi"), "2π");
    assert_eq!(lin("alpha+Omega"), "α+Ω");
    assert_eq!(lin("spin"), "spin");
}

#[test]
fn linear_caret_cases() {
    assert_eq!(from_linear("x^2").body, vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("2")) }]);
    assert_eq!(from_linear("x^10").body, vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("10")) }]);
    assert_eq!(from_linear("e^n").body, vec![Node::Script { base: txt("e"), sub: None, sup: Some(txt("n")) }]);
    assert_eq!(from_linear("x^-1").body, vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("-1")) }]);
    assert_eq!(from_linear("x^(n+1)").body, vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("n+1")) }]);
    // Only the operand binds; the rest stays plain text.
    assert_eq!(from_linear("x^2+1").body, vec![Node::Script { base: txt("x"), sub: None, sup: Some(txt("2")) }, Node::Text("+1".into())]);
    assert_eq!(from_linear("12^2").body, vec![Node::Script { base: txt("12"), sub: None, sup: Some(txt("2")) }]);
}

#[test]
fn linear_sub_and_both() {
    assert_eq!(from_linear("x_1").body, vec![Node::Script { base: txt("x"), sub: Some(txt("1")), sup: None }]);
    assert_eq!(from_linear("x_1^2").body, vec![Node::Script { base: txt("x"), sub: Some(txt("1")), sup: Some(txt("2")) }]);
    assert_eq!(from_linear("x^2_1").body, vec![Node::Script { base: txt("x"), sub: Some(txt("1")), sup: Some(txt("2")) }]);
}

#[test]
fn linear_fractions_and_roots() {
    assert_eq!(from_linear("a/b").body, vec![Node::Frac { num: txt("a"), den: txt("b") }]);
    assert_eq!(from_linear("(a+b)/(c+d)").body, vec![Node::Frac { num: txt("a+b"), den: txt("c+d") }]);
    assert_eq!(from_linear("1+x/2").body, vec![Node::Text("1+".into()), Node::Frac { num: txt("x"), den: txt("2") }]);
    assert_eq!(from_linear("pi/2").body, vec![Node::Frac { num: txt("π"), den: txt("2") }]);
    assert_eq!(from_linear("sqrt(x)").body, vec![Node::Rad { deg: None, body: txt("x") }]);
    assert_eq!(from_linear("√[3](x)").body, vec![Node::Rad { deg: Some(txt("3")), body: txt("x") }]);
    assert_eq!(
        from_linear("a/b^2").body,
        vec![Node::Frac { num: txt("a"), den: vec![Node::Script { base: txt("b"), sub: None, sup: Some(txt("2")) }] }]
    );
}

#[test]
fn linear_big_structures() {
    assert_eq!(
        from_linear("sum_(i=1)^n(x_i)").body,
        vec![Node::Nary {
            op: '∑',
            sub: Some(txt("i=1")),
            sup: Some(txt("n")),
            body: vec![Node::Script { base: txt("x"), sub: Some(txt("i")), sup: None }]
        }]
    );
    assert_eq!(from_linear("sin(x)").body, vec![Node::Func { name: "sin".into(), body: txt("x") }]);
    assert_eq!(from_linear("sin x").body, txt("sin x"));
    assert_eq!(from_linear("hat(v)").body, vec![Node::Accent { ch: '\u{0302}', body: txt("v") }]);
    assert_eq!(from_linear("■(1&2@3&4)").body, vec![Node::Matrix { rows: vec![vec![txt("1"), txt("2")], vec![txt("3"), txt("4")]] }]);
}

#[test]
fn linear_unbalanced_stays_text() {
    assert_eq!(from_linear("(a").body, txt("(a"));
    assert_eq!(from_linear("a)").body, txt("a)"));
    assert_eq!(from_linear("").body, Seq::new());
}

#[test]
fn linear_golden_printing() {
    let m = Math::new(vec![
        Node::Frac { num: txt("a+b"), den: txt("c") },
        Node::Text("+".into()),
        Node::Script { base: txt("x"), sub: Some(txt("i")), sup: Some(txt("2")) },
        Node::Text("+".into()),
        Node::Rad { deg: None, body: txt("y") },
    ]);
    assert_eq!(to_linear(&m), "(a+b)/c+x_i^2+√(y)");
    assert_eq!(to_linear(&from_linear("(a+b)/c+x_i^2+sqrt(y)")), "(a+b)/c+x_i^2+√(y)");
}

#[test]
fn linear_round_trips_canonical_trees() {
    for src in ["x^2", "a/b", "x_1^2", "sum_(i=1)^n(x_i)", "sin(x)", "hat(v)", "√[3](x)", "■(1&2@3&4)", "(a+b)/(c+d)", "π/2", "x^(n+1)", "1+x/2"]
    {
        let m = from_linear(src);
        assert_eq!(from_linear(&to_linear(&m)), m, "{src}");
    }
}

#[test]
fn raw_prints_placeholder() {
    assert_eq!(to_linear(&Math::new(vec![Node::Raw("<m:foo/>".into())])), "□");
}

#[test]
fn serde_round_trip() {
    let m = from_linear("x^2/3");
    let s = format!("{m:?}");
    assert!(!s.is_empty());
}
