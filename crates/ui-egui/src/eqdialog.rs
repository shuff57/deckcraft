//! The Equation dialog: a template palette (Structures, Greek, Operators), a live preview drawn
//! by the real text layout, one field per fill-in slot (Tab / Shift-Tab move between them) and a
//! linear-text field for typing an equation quickly. Insert and Update go through the
//! `insert.equation` / `equation.update` commands; re-editing loads `equation.get`.

use deckcraft_engine::Session;
use deckcraft_math::{Math, from_linear, from_omml, templates, to_linear, to_omml};
use egui::{Color32, Key, Modifiers, TextureHandle, TextureOptions, Ui, vec2};
use serde_json::{Value, json};

use crate::dialogs::{Dialog, buttons};
use crate::eqedit::{self, GREEK_LOWER, GREEK_UPPER, OPERATORS};
use crate::theme::{self, Tokens};
use crate::{SlideApp, textures};

/// Widest preview, in points.
const PREVIEW_W: f32 = 540.0;
/// Tallest preview, in points.
const PREVIEW_H: f32 = 110.0;
/// Height of the slot list: exactly this many rows, so no row is ever cut in half.
const SLOT_ROWS: usize = 4;
const SLOT_ROW_H: f32 = 26.0;
/// Render scale of the preview (pixels per point).
const PREVIEW_SCALE: f64 = 2.0;
/// Most slot fields shown (a huge pasted matrix stays usable through the linear field).
const MAX_SLOT_FIELDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Structures,
    Greek,
    Operators,
}

/// Everything the open dialog keeps between frames.
#[derive(Clone)]
pub struct EqState {
    math: Math,
    /// Text of the linear field.
    linear: String,
    /// The slot that gets palette symbols and templates (the last one edited).
    focus: Option<usize>,
    /// Give this slot the keyboard focus on the next frame.
    want_focus: Option<usize>,
    in_linear: bool,
    started: bool,
    tab: Tab,
    /// Where an edited equation lives (`id`, `cell`, `paragraph`, `run`); `None` inserts a new one.
    target: Option<Value>,
    error: Option<String>,
    /// The OMML the preview texture shows, and the texture (`None` texture: nothing to draw).
    preview: Option<(String, Option<(TextureHandle, [usize; 2])>)>,
}

impl std::fmt::Debug for EqState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EqState").field("linear", &self.linear).field("focus", &self.focus).finish_non_exhaustive()
    }
}

impl EqState {
    fn blank() -> Self {
        EqState {
            math: eqedit::blank(),
            linear: String::new(),
            focus: None,
            want_focus: None,
            in_linear: false,
            started: false,
            tab: Tab::Structures,
            target: None,
            error: None,
            preview: None,
        }
    }

    /// Open on an existing equation (`equation.get` with the locating params), or blank.
    fn load(session: &mut Session, params: &Value) -> Self {
        let mut st = Self::blank();
        if params.get("edit").and_then(Value::as_bool) != Some(true) {
            return st;
        }
        let mut loc = serde_json::Map::new();
        for k in ["id", "cell", "paragraph", "run"] {
            if let Some(v) = params.get(k).filter(|v| !v.is_null()) {
                loc.insert(k.into(), v.clone());
            }
        }
        let loc = Value::Object(loc);
        match session.execute("equation.get", &loc) {
            Ok(v) => {
                if let Some(o) = v.get("omml").and_then(Value::as_str) {
                    st.math = from_omml(o);
                    st.linear = to_linear(&st.math);
                    // Update the very run that was read, even if the caret moves meanwhile.
                    let mut t = loc.clone();
                    for k in ["id", "cell", "paragraph", "run"] {
                        if let (Some(x), Some(o)) = (v.get(k), t.as_object_mut()) {
                            o.insert(k.into(), x.clone());
                        }
                    }
                    st.target = Some(t);
                }
            }
            Err(e) => st.error = Some(e.to_string()),
        }
        st
    }

    /// The text of the linear field changed: rebuild the tree from it.
    fn linear_edited(&mut self) {
        let para = self.math.para;
        self.math = from_linear(&self.linear);
        self.math.para = para;
        let n = eqedit::slots(&mut self.math).len();
        self.focus = self.focus.filter(|f| *f < n);
    }

    /// A slot or template changed the tree: show it in the linear field.
    fn tree_edited(&mut self) {
        self.linear = to_linear(&self.math);
    }

    fn is_blank(&self) -> bool {
        to_linear(&self.math).trim().is_empty()
    }
}

/// The preview: the equation as `insert.equation` would lay it out, rendered through the engine
/// into a scratch presentation.
fn render_preview(omml: &str) -> Option<deckcraft_render::Image> {
    let mut s = Session::with_new();
    let r = s.execute("insert.equation", &json!({"omml": omml, "rect": [0.0, 0.0, 400.0, 60.0]})).ok()?;
    let id = deckcraft_model::ShapeId(u32::try_from(r.get("id")?.as_u64()?).ok()?);
    let st = s.active()?;
    deckcraft_render::render_shape(&st.doc, st.current_slide()?, id, PREVIEW_SCALE)
}

fn preview(ui: &mut Ui, st: &mut EqState) {
    // Blanks inside structures show as empty boxes.
    let active = if st.in_linear { None } else { st.focus };
    let omml = to_omml(&eqedit::with_active(&st.math, active));
    if st.preview.as_ref().is_none_or(|(o, _)| *o != omml) {
        let tex = if st.is_blank() {
            None
        } else {
            render_preview(&omml).map(|img| {
                let ci = textures::to_color_image(&img, false);
                let size = ci.size;
                (ui.ctx().load_texture("equation-preview", ci, TextureOptions::LINEAR), size)
            })
        };
        st.preview = Some((omml, tex));
    }
    let t = Tokens::get(ui.ctx());
    egui::Frame::new().fill(Color32::WHITE).stroke(egui::Stroke::new(1.0, t.border)).inner_margin(6.0).show(ui, |ui| {
        // Fixed height: a justified layout would otherwise grow to the whole window.
        ui.set_min_size(vec2(PREVIEW_W, PREVIEW_H));
        ui.set_max_size(vec2(PREVIEW_W, PREVIEW_H));
        match st.preview.as_ref().and_then(|(_, t)| t.as_ref()) {
            Some((tex, px)) => {
                let (w, h) = (px[0] as f32 / PREVIEW_SCALE as f32, px[1] as f32 / PREVIEW_SCALE as f32);
                let k = (PREVIEW_W / w.max(1.0)).min(PREVIEW_H / h.max(1.0)).min(1.0);
                let size = vec2(w * k, h * k);
                ui.allocate_ui_with_layout(vec2(PREVIEW_W, PREVIEW_H), egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                    ui.image((tex.id(), size))
                });
            }
            None => {
                ui.allocate_ui_with_layout(vec2(PREVIEW_W, PREVIEW_H), egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                    ui.label(egui::RichText::new("Choose a structure or type an equation").color(Color32::GRAY))
                });
            }
        }
    });
}

/// The short face of a structure's palette button.
fn glyph(id: &str) -> Option<&'static str> {
    Some(match id {
        "frac" => "a/b",
        "sup" => "x^n",
        "sub" => "x_n",
        "subsup" => "x_n^m",
        "sqrt" => "\u{221A}",
        "root" => "n\u{221A}",
        "sum" => "\u{2211}",
        "prod" => "\u{220F}",
        "int" => "\u{222B}",
        "intlim" => "\u{222B}ab",
        "paren" => "( )",
        "bracket" => "[ ]",
        "brace" => "{ }",
        "abs" => "| |",
        "matrix2" => "2\u{00D7}2",
        "matrix3" => "3\u{00D7}3",
        "sin" | "cos" | "tan" | "log" | "ln" | "lim" => return None,
        "cases" => "{ cases",
        "overline" => "over",
        "underline" => "under",
        "overbrace" => "brace",
        _ => return None,
    })
}

fn palette(ui: &mut Ui, st: &mut EqState) {
    ui.horizontal(|ui| {
        for (tab, name) in [(Tab::Structures, "Structures"), (Tab::Greek, "Greek"), (Tab::Operators, "Operators")] {
            if ui.selectable_label(st.tab == tab, name).clicked() {
                st.tab = tab;
            }
        }
    });
    let mut chosen_symbol: Option<String> = None;
    let mut chosen_template: Option<Math> = None;
    match st.tab {
        Tab::Structures => {
            // Every group at once, compact buttons in one flow; the full name is the tooltip.
            let all = templates();
            for g in ["Fractions", "Scripts", "Radicals", "Large operators", "Brackets", "Matrices", "Functions", "Accents"] {
                ui.horizontal_wrapped(|ui| {
                    ui.add_sized(
                        vec2(92.0, 24.0),
                        egui::Label::new(egui::RichText::new(g).font(theme::bold(11.0)).color(Tokens::get(ui.ctx()).text_dim)),
                    );
                    for tpl in all.iter().filter(|t| t.group == g) {
                        let text = egui::RichText::new(glyph(tpl.id).unwrap_or(tpl.label)).size(15.0);
                        let b = ui.add(egui::Button::new(text).min_size(vec2(30.0, 24.0))).on_hover_text(format!(
                            "{}  ({})",
                            tpl.label,
                            to_linear(&tpl.math)
                        ));
                        if b.clicked() {
                            chosen_template = Some(tpl.math.clone());
                        }
                    }
                });
            }
        }
        Tab::Greek | Tab::Operators => {
            let sets: Vec<&str> = if st.tab == Tab::Greek { vec![GREEK_LOWER, GREEK_UPPER] } else { vec![OPERATORS] };
            for chars in sets {
                ui.horizontal_wrapped(|ui| {
                    for c in chars.chars() {
                        if ui.add(egui::Button::new(egui::RichText::new(c.to_string()).size(16.0)).min_size(vec2(26.0, 26.0))).clicked() {
                            chosen_symbol = Some(c.to_string());
                        }
                    }
                });
            }
        }
    }
    if let Some(tpl) = chosen_template {
        let f = eqedit::insert_template(&mut st.math, st.focus, &tpl);
        st.focus = Some(f);
        st.want_focus = Some(f);
        st.tree_edited();
    }
    if let Some(sym) = chosen_symbol {
        let f = eqedit::append(&mut st.math, st.focus, &sym);
        st.focus = Some(f);
        st.want_focus = Some(f);
        st.tree_edited();
    }
}

/// Keep Tab for the dialog while a text field has the keyboard: egui would otherwise move
/// focus to the next widget in drawing order.
fn keep_tab(ui: &Ui, id: egui::Id) {
    let f = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, f));
}

fn slot_fields(ui: &mut Ui, st: &mut EqState) {
    let all = eqedit::slots(&mut st.math);
    // A blank equation has nothing to map yet; the linear field is where typing starts.
    let t = Tokens::get(ui.ctx());
    let list_h = SLOT_ROWS as f32 * SLOT_ROW_H;
    if all.is_empty() || st.is_blank() && all.len() == 1 {
        // Same height as the filled list, so the dialog never changes size.
        ui.allocate_ui_with_layout(vec2(PREVIEW_W, list_h), egui::Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
            ui.label(egui::RichText::new("Fields of the equation appear here; Tab moves between them.").color(t.text_dim))
        });
        return;
    }
    let count = all.len().min(MAX_SLOT_FIELDS);
    let mut edited: Vec<(usize, String)> = vec![];
    let mut hop: Option<usize> = None;
    egui::ScrollArea::vertical().id_salt("eq-slots").min_scrolled_height(list_h).max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, slot) in all.iter().enumerate().take(MAX_SLOT_FIELDS) {
            let mut text = slot.text.clone();
            ui.allocate_ui_with_layout(vec2(ui.available_width(), SLOT_ROW_H), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let hot = st.focus == Some(i);
                let label = egui::RichText::new(&slot.label).color(if hot { t.accent } else { t.text_dim });
                ui.add_sized(vec2(240.0, 20.0), egui::Label::new(label).truncate()).on_hover_text(&slot.label);
                let id = egui::Id::new(("eq-slot", i));
                // Right at the end of a field (Left at the start) steps out into the next
                // (previous) slot, so a structure is left without reaching for Tab.
                if st.focus == Some(i) && !st.in_linear && ui.memory(|m| m.has_focus(id)) {
                    let pos = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index);
                    let len = text.chars().count();
                    if pos == Some(egui::text::CharIndex(len)) && ui.input_mut(|inp| inp.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                        hop = eqedit::next_slot(Some(i), count, false).filter(|n| *n > i);
                    } else if pos == Some(egui::text::CharIndex(0)) && ui.input_mut(|inp| inp.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                        hop = i.checked_sub(1);
                    }
                }
                let r = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(270.0).font(theme::font(14.0)));
                keep_tab(ui, id);
                if st.want_focus == Some(i) {
                    r.request_focus();
                    r.scroll_to_me(None);
                    // Land the caret after the text, ready to type.
                    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count()))));
                    state.store(ui.ctx(), id);
                }
                if r.has_focus() {
                    st.focus = Some(i);
                    st.in_linear = false;
                }
                if r.changed() {
                    edited.push((i, text.clone()));
                }
            });
        }
    });
    st.want_focus = hop;
    for (i, text) in edited {
        // Typing ^ _ / or sqrt builds the structure in place and moves on to its first blank.
        if let Some(next) = eqedit::set_slot_parsed(&mut st.math, i, &text) {
            st.focus = Some(next);
            st.want_focus = Some(next);
        }
        st.tree_edited();
    }
    if let Some(h) = hop {
        st.focus = Some(h);
    }
}

pub fn body(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog) -> bool {
    ui.set_min_width(PREVIEW_W + 14.0);
    if d.eq.is_none() {
        d.eq = Some(Box::new(EqState::load(&mut app.session, &d.params)));
    }
    let Some(st) = d.eq.as_deref_mut() else { return true };

    // Tab / Shift-Tab step through the slots (before the fields are drawn, so the key is ours).
    let (back, fwd) = ui.ctx().input_mut(|i| (i.consume_key(Modifiers::SHIFT, Key::Tab), i.consume_key(Modifiers::NONE, Key::Tab)));
    if back || fwd {
        let n = eqedit::slots(&mut st.math).len().min(MAX_SLOT_FIELDS);
        let cur = if st.in_linear { None } else { st.focus };
        st.want_focus = eqedit::next_slot(cur, n, back);
    }

    palette(ui, st);
    ui.add_space(4.0);
    preview(ui, st);
    ui.add_space(4.0);
    slot_fields(ui, st);

    // Linear text: the fast path.
    ui.horizontal(|ui| {
        ui.add_sized(vec2(110.0, 20.0), egui::Label::new("Linear text:"));
        let id = egui::Id::new("eq-linear");
        let r = ui.add(
            egui::TextEdit::singleline(&mut st.linear)
                .id(id)
                .desired_width(400.0)
                .font(theme::font(14.0))
                .hint_text("a^2+b^2=c^2, x=(-b±sqrt(b^2-4ac))/2a"),
        );
        keep_tab(ui, id);
        if !st.started {
            st.started = true;
            r.request_focus();
        }
        if r.has_focus() {
            st.in_linear = true;
        }
        if r.changed() {
            st.linear_edited();
        }
    });
    let mut display = st.math.para;
    if ui.checkbox(&mut display, "Display on its own line").changed() {
        st.math.para = display;
    }
    // One line is always reserved for the error, so showing it does not move the buttons.
    ui.allocate_ui_with_layout(vec2(PREVIEW_W, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        if let Some(e) = &st.error {
            ui.colored_label(Tokens::get(ui.ctx()).accent, e);
        }
    });

    let editing = st.target.is_some();
    let (ok, cancel) = buttons(ui, if editing { "Update" } else { "Insert" });
    if ok {
        if st.is_blank() {
            st.error = Some("Type or build an equation first.".into());
            return false;
        }
        let mut p = json!({"omml": to_omml(&st.math)});
        if let (Some(t), Some(o)) = (&st.target, p.as_object_mut())
            && let Some(src) = t.as_object()
        {
            o.extend(src.clone());
        }
        let r = app.run(if editing { "equation.update" } else { "insert.equation" }, p);
        match r {
            Ok(_) => return true,
            Err(e) => {
                st.error = Some(e);
                return false;
            }
        }
    }
    cancel
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::Services;

    fn app() -> SlideApp {
        SlideApp::new(Session::with_new(), Services::default())
    }

    fn harness(app: SlideApp) -> Harness<'static, SlideApp> {
        harness_sized(app, vec2(900.0, 1000.0))
    }

    fn harness_sized(app: SlideApp, size: egui::Vec2) -> Harness<'static, SlideApp> {
        let mut fonts = false;
        Harness::builder().with_size(size).build_ui_state(
            move |ui, app: &mut SlideApp| {
                // The first frame only installs the fonts; they apply from the next one.
                if !fonts {
                    fonts = true;
                    theme::install_fonts(ui.ctx());
                } else {
                    crate::dialogs::show(app, ui.ctx());
                }
            },
            app,
        )
    }

    fn open(app: &mut SlideApp, params: Value) {
        let mut d = Dialog::new("equation");
        d.params = params;
        app.dialog = Some(d);
    }

    fn shape_count(app: &SlideApp) -> usize {
        app.session.active().and_then(|s| s.current_slide()).map(|s| s.shapes.len()).unwrap_or(0)
    }

    #[test]
    fn short_window_keeps_palette_and_buttons_on_screen() {
        let mut a = app();
        open(&mut a, Value::Null);
        let mut h = harness_sized(a, vec2(900.0, 640.0));
        h.run();
        h.run();
        h.get_by_label("\u{221A}").click_accesskit();
        h.run();
        for label in ["a/b", "Insert", "Cancel"] {
            let r = h.get_by_label(label).rect();
            assert!(r.min.y >= 0.0 && r.max.y <= 640.0, "{label} off screen: {r:?}");
        }
    }

    #[test]
    fn palette_template_then_slots_then_insert() {
        let mut a = app();
        open(&mut a, Value::Null);
        let before = shape_count(&a);
        let mut h = harness(a);
        h.run();
        h.run();
        h.get_by_label("a/b").click_accesskit();
        h.run();
        // The numerator has the keyboard: type, Tab to the denominator, type.
        h.event(egui::Event::Text("a".into()));
        h.run();
        h.key_press(Key::Tab);
        h.run();
        h.event(egui::Event::Text("b".into()));
        h.run();
        h.get_by_label("Insert").click_accesskit();
        h.run();
        let app = h.state();
        assert_eq!(shape_count(app), before + 1, "the equation was inserted");
        assert!(app.dialog.is_none(), "the dialog closed");
        let lin = app.session.active().and_then(|s| s.current_slide()).and_then(|s| s.shapes.last()).and_then(|s| s.text.as_ref()).map(|t| t.text());
        assert!(lin.as_ref().is_some_and(|l| l.contains('a') && l.contains('b')), "{lin:?}");
    }

    #[test]
    fn linear_field_fast_path_inserts_and_previews() {
        let mut a = app();
        open(&mut a, Value::Null);
        let before = shape_count(&a);
        let mut h = harness(a);
        h.run();
        h.run();
        // The linear field has the keyboard when the dialog opens.
        h.event(egui::Event::Text("x^2+1".into()));
        h.run();
        h.run();
        let ready = h.state().dialog.as_ref().and_then(|d| d.eq.as_ref()).is_some_and(|e| e.preview.as_ref().is_some_and(|(_, t)| t.is_some()));
        assert!(ready, "the live preview rendered");
        h.get_by_label("Insert").click_accesskit();
        h.run();
        assert_eq!(shape_count(h.state()), before + 1);
        assert!(h.state().dialog.is_none());
    }

    #[test]
    fn reedit_loads_the_equation_and_update_replaces_it_in_place() {
        let mut a = app();
        let r = a.session.execute("insert.equation", &json!({"linear": "a/b"})).unwrap();
        let id = r["id"].as_u64().unwrap();
        let count = shape_count(&a);
        open(&mut a, json!({"edit": true, "id": id, "paragraph": 0, "run": 0}));
        let mut h = harness(a);
        h.run();
        h.run();
        let loaded = h.state().dialog.as_ref().and_then(|d| d.eq.as_ref()).map(|e| e.linear.clone());
        assert_eq!(loaded.as_deref().map(|l| l.replace(' ', "")), Some("a/b".to_string()));
        // Edit a slot: Tab goes from the linear field to the first slot (the numerator).
        h.key_press(Key::Tab);
        h.run();
        h.event(egui::Event::Text("z".into()));
        h.run();
        h.get_by_label("Update").click_accesskit();
        h.run();
        let app = h.state();
        assert!(app.dialog.is_none());
        assert_eq!(shape_count(app), count, "updated, not inserted");
        let g = app
            .session
            .active()
            .and_then(|s| s.shape(deckcraft_model::ShapeId(id as u32)))
            .and_then(|s| s.text.as_ref())
            .map(|t| t.text())
            .unwrap_or_default();
        assert!(g.contains('z'), "{g}");
    }

    #[test]
    fn insert_with_nothing_typed_keeps_the_dialog_open() {
        let mut a = app();
        open(&mut a, Value::Null);
        let before = shape_count(&a);
        let mut h = harness(a);
        h.run();
        h.run();
        h.get_by_label("Insert").click_accesskit();
        h.run();
        assert!(h.state().dialog.is_some());
        assert_eq!(shape_count(h.state()), before);
    }

    #[test]
    fn typing_a_caret_in_a_slot_builds_the_exponent_and_superscript_wraps_the_base() {
        let mut a = app();
        open(&mut a, Value::Null);
        let mut h = harness(a);
        h.run();
        h.run();
        // Linear field: "b", then the Superscript button wraps it instead of adding a new base.
        h.event(egui::Event::Text("b".into()));
        h.run();
        h.get_by_label("x^n").click_accesskit();
        h.run();
        h.run();
        h.event(egui::Event::Text("2".into()));
        h.run();
        let lin = h.state().dialog.as_ref().and_then(|d| d.eq.as_ref()).map(|e| e.linear.replace(' ', ""));
        assert_eq!(lin.as_deref(), Some("b^2"));

        // Slots: typing "c^" in a fresh slot builds the script and puts the caret in the exponent.
        let mut a = app();
        open(&mut a, Value::Null);
        let mut h = harness(a);
        h.run();
        h.run();
        h.get_by_label("a/b").click_accesskit();
        h.run();
        h.event(egui::Event::Text("c^".into()));
        h.run();
        h.run();
        h.event(egui::Event::Text("3".into()));
        h.run();
        let lin = h.state().dialog.as_ref().and_then(|d| d.eq.as_ref()).map(|e| e.linear.replace(' ', ""));
        assert!(lin.as_deref().is_some_and(|l| l.contains("c^3")), "{lin:?}");
    }
}
