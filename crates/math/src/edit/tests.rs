use super::*;
use crate::{from_linear, template, to_linear};

fn ed() -> Editor {
    Editor::new(Math::default())
}

fn typed(s: &str) -> Editor {
    let mut e = ed();
    e.type_str(s);
    e
}

fn lin(e: &Editor) -> String {
    to_linear(e.math()).replace(' ', "")
}

fn tpl(id: &str) -> Math {
    template(id).map(|t| t.math).unwrap_or_default()
}

#[test]
fn x_caret_2_builds_a_superscript_with_the_caret_inside() {
    let e = typed("x^2");
    assert_eq!(lin(&e), "x^2");
    assert!(matches!(e.math().body.first(), Some(Node::Script { sup: Some(_), .. })));
    assert_eq!(e.caret().path.len(), 1, "caret is inside the superscript");
    assert_eq!(e.caret().pos, 1);
}

#[test]
fn right_arrow_leaves_the_superscript() {
    let mut e = typed("x^2");
    e.key(Key::Right, false);
    assert!(e.caret().path.is_empty());
    e.type_str("+1");
    assert_eq!(lin(&e), "x^2+1");
}

#[test]
fn underscore_makes_a_subscript_and_both_parts_combine() {
    let e = typed("a_1");
    assert_eq!(lin(&e), "a_1");
    let mut e = typed("x^2");
    e.key(Key::Right, false);
    e.type_str("_i");
    assert!(matches!(e.math().body.first(), Some(Node::Script { sub: Some(_), sup: Some(_), .. })), "{:?}", e.math().body);
    assert_eq!(e.math().body.len(), 1, "one script, not two");
}

#[test]
fn a_number_stays_together_as_the_base() {
    let e = typed("12^3");
    assert!(matches!(e.math().body.first(), Some(Node::Script { base, .. }) if base.len() == 1));
    let e = typed("ab^2");
    assert_eq!(e.math().body.len(), 2, "only b takes the exponent");
}

#[test]
fn slash_turns_the_preceding_term_into_a_numerator() {
    let mut e = typed("1+ab/");
    match e.math().body.get(1) {
        Some(Node::Frac { num, den }) => {
            assert_eq!(units(num), 2);
            assert!(den.is_empty());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(e.caret().path, vec![(1, 1)], "caret is in the denominator");
    e.type_str("c");
    e.key(Key::Right, false);
    e.type_str("=2");
    assert_eq!(lin(&e).replace(['(', ')'], ""), "1+ab/c=2");
}

#[test]
fn slash_with_nothing_before_it_puts_the_caret_in_the_numerator() {
    let e = typed("/");
    assert_eq!(e.caret().path, vec![(0, 0)]);
}

#[test]
fn sqrt_typed_makes_a_root_with_the_caret_inside() {
    let mut e = typed("sqrt");
    assert!(matches!(e.math().body.first(), Some(Node::Rad { deg: None, .. })));
    assert_eq!(e.caret().path, vec![(0, 0)]);
    e.type_str("x+1");
    e.key(Key::Right, false);
    e.type_str("y");
    assert!(lin(&e).contains('√') && lin(&e).ends_with('y'), "{}", lin(&e));
}

#[test]
fn greek_names_become_symbols() {
    assert_eq!(lin(&typed("alpha")), "α");
    assert_eq!(lin(&typed("2pi r")), "2πr");
    assert_eq!(lin(&typed("Delta x")), "Δx");
    assert_eq!(lin(&typed("beta+theta")), "β+θ");
    // A name inside a longer word stays text; typing the middle of epsilon does not fire psi.
    assert_eq!(lin(&typed("epsilon")), "ε");
    assert_eq!(lin(&typed("menu")), "menu");
    assert_eq!(lin(&typed("a b")), "ab", "spaces are ignored");
}

#[test]
fn hyphen_is_a_real_minus() {
    assert_eq!(lin(&typed("a-b")), "a\u{2212}b");
}

#[test]
fn arrows_walk_the_tree_in_visual_order() {
    let mut e = typed("a/b");
    // Caret is in the denominator after b. Left twice: before b, then the end of the numerator.
    e.key(Key::Left, false);
    assert_eq!((e.caret().path.clone(), e.caret().pos), (vec![(0, 1)], 0));
    e.key(Key::Left, false);
    assert_eq!((e.caret().path.clone(), e.caret().pos), (vec![(0, 0)], 1));
    e.key(Key::Left, false);
    e.key(Key::Left, false);
    assert_eq!((e.caret().path.clone(), e.caret().pos), (vec![], 0));
    // And back: Right enters the numerator, crosses to the denominator, leaves.
    e.key(Key::Right, false);
    assert_eq!(e.caret().path, vec![(0, 0)]);
    e.key(Key::Right, false);
    e.key(Key::Right, false);
    assert_eq!(e.caret().path, vec![(0, 1)]);
    e.key(Key::Right, false);
    e.key(Key::Right, false);
    assert_eq!((e.caret().path.clone(), e.caret().pos), (vec![], 1));
}

#[test]
fn up_and_down_move_between_numerator_denominator_and_scripts() {
    let mut e = typed("a/b");
    e.key(Key::Up, false);
    assert_eq!(e.caret().path, vec![(0, 0)]);
    e.key(Key::Down, false);
    assert_eq!(e.caret().path, vec![(0, 1)]);
    let mut e = typed("x^2");
    e.key(Key::Down, false);
    assert_eq!(e.caret().path, vec![(0, 0)], "no subscript: down goes to the base");
    e.key(Key::Up, false);
    assert_eq!(e.caret().path, vec![(0, 1)]);
    // Up from the top row goes to the start, Down to the end.
    let mut e = typed("ab");
    e.key(Key::Up, false);
    assert_eq!(e.caret().pos, 0);
    e.key(Key::Down, false);
    assert_eq!(e.caret().pos, 2);
}

#[test]
fn matrix_cells_are_reached_with_up_and_down() {
    let mut e = ed();
    e.insert_template(&tpl("matrix2"));
    e.type_str("1");
    e.key(Key::Down, false);
    e.type_str("3");
    let m = lin(&e);
    assert!(m.contains('1') && m.contains('3'), "{m}");
    let at = e.caret().path.last().map(|p| p.1);
    assert_eq!(at, Some(2), "second row, first column");
}

#[test]
fn backspace_deletes_the_previous_atom_and_unwraps_empty_structures() {
    let mut e = typed("x^2");
    e.key(Key::Backspace, false);
    assert_eq!(e.caret().path.len(), 1);
    e.key(Key::Backspace, false);
    // The empty exponent is dropped and the base remains.
    assert!(e.caret().path.is_empty());
    assert_eq!(lin(&e), "x");
    assert_eq!(e.caret().pos, 1);
    e.key(Key::Backspace, false);
    assert!(e.is_blank());
    // Backspace over a whole fraction removes it.
    let mut e = typed("a/b");
    e.key(Key::Right, false);
    e.key(Key::Backspace, false);
    assert!(e.is_blank());
    // Backspace in the denominator at its start unwraps the fraction.
    let mut e = typed("a/b");
    e.key(Key::Up, false);
    e.key(Key::Home, false);
    e.key(Key::Backspace, false);
    assert_eq!(lin(&e), "ab");
    assert!(e.caret().path.is_empty());
    assert_eq!(e.caret().pos, 0, "in front of a");
    // At the start of the denominator, Backspace only steps back into the numerator.
    let mut e = typed("a/b");
    e.key(Key::Left, false);
    e.key(Key::Backspace, false);
    assert_eq!(lin(&e).replace(['(', ')'], ""), "a/b");
    assert_eq!(e.caret().path, vec![(0, 0)]);
}

#[test]
fn backspace_in_a_fresh_structure_removes_it() {
    let mut e = ed();
    e.insert_template(&tpl("frac"));
    e.key(Key::Backspace, false);
    assert!(e.is_blank() && e.math().body.is_empty());
    let mut e = ed();
    e.insert_template(&tpl("sqrt"));
    e.key(Key::Backspace, false);
    assert!(e.math().body.is_empty());
}

#[test]
fn delete_removes_the_next_atom() {
    let mut e = typed("abc");
    e.key(Key::Home, false);
    e.key(Key::Delete, false);
    assert_eq!(lin(&e), "bc");
    // Delete in front of a structure removes all of it.
    let mut e = typed("a/b");
    e.key(Key::Home, false);
    e.key(Key::Home, false);
    e.key(Key::Delete, false);
    assert!(e.is_blank());
    // Delete at the end of an empty structure removes it.
    let mut e = ed();
    e.insert_template(&tpl("sqrt"));
    e.key(Key::Delete, false);
    assert!(e.math().body.is_empty());
}

#[test]
fn home_and_end_go_to_the_row_ends_then_the_whole_equation() {
    let mut e = typed("a+b/cd");
    e.key(Key::Home, false);
    assert_eq!(e.caret().pos, 0);
    assert_eq!(e.caret().path, vec![(1, 1)], "start of the denominator row");
    e.key(Key::Home, false);
    assert!(e.caret().path.is_empty());
    assert_eq!(e.caret().pos, 0);
    e.key(Key::End, false);
    assert_eq!(e.caret().pos, units(&e.math().body));
}

#[test]
fn shift_arrows_select_and_typing_replaces() {
    let mut e = typed("abc");
    e.key(Key::Left, true);
    e.key(Key::Left, true);
    assert_eq!(e.selection(), Some((1, 3)));
    e.type_str("x");
    assert_eq!(lin(&e), "ax");
    assert_eq!(e.selection(), None);
    // Shift+Home selects to the row start; plain Left collapses to its start.
    let mut e = typed("abc");
    e.key(Key::Home, true);
    assert_eq!(e.selection(), Some((0, 3)));
    e.key(Key::Left, false);
    assert_eq!((e.selection(), e.caret().pos), (None, 0));
    let mut e = typed("abc");
    e.select_all();
    e.key(Key::Backspace, false);
    assert!(e.is_blank());
}

#[test]
fn selection_is_wrapped_by_slash_caret_and_templates() {
    let mut e = typed("a+bc");
    e.key(Key::Left, true);
    e.key(Key::Left, true);
    e.type_str("/");
    assert!(matches!(e.math().body.get(1), Some(Node::Frac { num, .. }) if units(num) == 2));
    let mut e = typed("xy");
    e.key(Key::Left, true);
    e.type_str("^");
    assert!(matches!(e.math().body.get(1), Some(Node::Script { base, .. }) if units(base) == 1));
    let mut e = typed("ab");
    e.select_all();
    e.insert_template(&tpl("sqrt"));
    assert!(matches!(e.math().body.first(), Some(Node::Rad { body, .. }) if units(body) == 2));
    assert_eq!(e.caret().path, vec![(0, 0)]);
    assert_eq!(e.caret().pos, 2, "caret after the wrapped text");
}

#[test]
fn palette_structures_land_the_caret_in_the_first_blank() {
    let mut e = ed();
    e.insert_template(&tpl("frac"));
    assert_eq!(e.caret().path, vec![(0, 0)]);
    e.type_str("a");
    e.key(Key::Down, false);
    e.type_str("b");
    assert_eq!(lin(&e).replace(['(', ')'], ""), "a/b");
    // A superscript from the palette takes the letter before the caret.
    let mut e = typed("b");
    e.insert_template(&tpl("sup"));
    e.type_str("2");
    assert_eq!(lin(&e), "b^2");
    // An integral puts the caret in its lower limit.
    let mut e = ed();
    e.insert_template(&tpl("intlim"));
    e.type_str("0");
    e.key(Key::Right, false);
    e.type_str("1");
    assert!(lin(&e).contains('0') && lin(&e).contains('1'));
    // A fraction takes the term before it.
    let mut e = typed("x+12");
    e.insert_template(&tpl("frac"));
    assert!(matches!(e.math().body.get(1), Some(Node::Frac { num, .. }) if units(num) == 2));
    assert_eq!(e.caret().path, vec![(1, 1)]);
}

#[test]
fn every_template_inserts_and_accepts_typing() {
    for t in crate::templates() {
        let mut e = typed("x");
        e.insert_template(&t.math);
        assert!(e.is_valid(), "{}", t.id);
        e.type_str("y");
        assert!(e.is_valid(), "{}", t.id);
        assert!(lin(&e).contains('y'), "{}: {}", t.id, lin(&e));
        // Left to the start and Right to the end never get stuck.
        for _ in 0..50 {
            e.key(Key::Left, false);
        }
        assert_eq!((e.caret().path.len(), e.caret().pos), (0, 0), "{}", t.id);
        for _ in 0..50 {
            e.key(Key::Right, false);
        }
        assert_eq!(e.caret().path.len(), 0, "{}", t.id);
        assert_eq!(e.caret().pos, units(&e.math().body), "{}", t.id);
    }
}

#[test]
fn display_math_shows_a_box_in_every_empty_place_and_leaves_the_tree_alone() {
    let mut e = ed();
    e.insert_template(&tpl("frac"));
    let d = to_linear(&e.display_math());
    assert_eq!(d.matches('\u{25A1}').count(), 2, "{d}");
    assert!(e.math().body.iter().all(|n| children(n).iter().all(|k| k.is_empty())));
}

#[test]
fn set_caret_clamps_stale_positions() {
    let mut e = typed("ab");
    e.set_caret(Caret { path: vec![(7, 3), (1, 1)], pos: 99 });
    assert!(e.is_valid());
    e.set_caret(Caret { path: vec![], pos: 99 });
    assert_eq!(e.caret().pos, 2);
    let mut e = typed("a/b");
    e.set_caret(Caret { path: vec![(0, 1)], pos: 0 });
    e.drag_caret(Caret { path: vec![(0, 1)], pos: 1 });
    assert_eq!(e.selection(), Some((0, 1)));
    e.drag_caret(Caret { path: vec![], pos: 0 });
    assert_eq!(e.selection(), None, "dragging out of the row just moves the caret");
}

#[test]
fn loaded_equations_are_editable() {
    let mut e = Editor::new(from_linear("x^2+1"));
    e.key(Key::Left, false);
    e.type_str("0");
    assert_eq!(lin(&e), "x^2+01");
    e.key(Key::Home, false);
    e.key(Key::Home, false);
    e.key(Key::Right, false);
    assert!(e.is_valid());
}

#[test]
fn nesting_depth_is_capped() {
    let mut e = ed();
    for _ in 0..(MAX_DEPTH * 3) {
        e.type_str("x^");
    }
    for _ in 0..(MAX_DEPTH * 3) {
        e.type_str("/");
        e.insert_template(&tpl("frac"));
    }
    assert!(e.caret().path.len() <= MAX_DEPTH);
    assert!(e.is_valid());
    // The tree is walkable to its deepest place and back.
    for _ in 0..1000 {
        e.key(Key::Left, false);
    }
    assert!(e.is_valid());
}

#[test]
fn hostile_key_sequences_never_panic_and_keep_the_caret_valid() {
    let keys = [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End, Key::Backspace, Key::Delete];
    let texts = ["x", "^", "_", "/", "sqrt", "alpha", "2", "-", "(", " ", "pi", "\u{0}", "é", "\n"];
    let ids: Vec<&'static str> = crate::templates().iter().map(|t| t.id).collect();
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for round in 0..40 {
        let mut e = if round % 5 == 0 { Editor::new(from_linear("(a+b)^2/sqrt(x)")) } else { ed() };
        for step in 0..1500 {
            let r = next();
            match r % 10 {
                0..=3 => e.key(keys[(r >> 8) as usize % keys.len()], (r >> 20) & 1 == 1),
                4..=7 => e.type_str(texts[(r >> 8) as usize % texts.len()]),
                8 => {
                    let id = ids[(r >> 8) as usize % ids.len()];
                    e.insert_template(&tpl(id));
                }
                _ => match (r >> 8) % 4 {
                    0 => e.select_all(),
                    1 => e.set_caret(Caret { path: vec![((r >> 12) as usize % 5, (r >> 16) as usize % 4)], pos: (r >> 24) as usize % 9 }),
                    2 => e.drag_caret(Caret { path: e.caret().path.clone(), pos: (r >> 24) as usize % 9 }),
                    _ => {
                        let _ = e.display_math();
                    }
                },
            }
            assert!(e.is_valid(), "round {round} step {step}: {:?}", e.caret());
            assert!(e.caret().path.len() <= MAX_DEPTH);
        }
        // Whatever was built still prints and parses.
        let _ = crate::to_omml(e.math());
        let _ = to_linear(e.math());
    }
}

#[test]
fn key_names_parse() {
    assert_eq!(Key::parse("Left"), Some(Key::Left));
    assert_eq!(Key::parse(" backspace "), Some(Key::Backspace));
    assert_eq!(Key::parse("del"), Some(Key::Delete));
    assert_eq!(Key::parse("x"), None);
}
