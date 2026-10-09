//! Equations: an inline `Math` run holds the OMML (canonical, with `xmlns:m`) and its linear
//! text. The commands here create, replace and read those runs; the dialog and agents use them.

use deckcraft_math::Math;
use deckcraft_model::ShapeId;
use deckcraft_model::text::{Run, RunKind, RunProps};
use serde_json::{Value, json};

use super::*;
use crate::{EngineError, Result, Session};

/// Largest OMML document accepted from a parameter.
const MAX_OMML: usize = 1 << 20;
/// Largest linear text accepted from a parameter.
const MAX_LINEAR: usize = 1 << 18;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.equation",
            "Equation",
            ["Insert", "Symbols"],
            None,
            "{linear? | omml?, display?: bool, rect?: [x,y,w,h]} → {id, omml, linear}: a new text box holding the equation",
            has_slide,
            insert_equation
        ),
        cmd!(
            "equation.update",
            "Edit Equation",
            ["Equation"],
            None,
            "{linear? | omml?, display?: bool, id?, paragraph?, run?} replaces an equation, keeping its formatting",
            has_slide,
            update
        ),
        cmd!(
            query "equation.get",
            "Get Equation",
            [],
            None,
            "{id?, paragraph?, run?} → {id, paragraph, run, omml, linear, display, tree}",
            has_slide,
            get
        ),
        cmd!(query "equation.templates", "Equation Templates", [], None, "{} → [{id, label, group, linear, omml}]", always, templates),
        cmd!(
            query "equation.fromLinear",
            "Linear Text to Equation",
            [],
            None,
            "{linear} → {omml, linear, display, tree}",
            always,
            from_linear
        ),
    ]
}

/// Parse the `omml` / `linear` parameters into a math tree; the OMML reader never fails, so
/// text that is not an equation is rejected here.
fn math_param(cmd: &str, p: &Value) -> Result<Math> {
    let mut m = if let Some(x) = str_param(p, "omml") {
        if x.len() > MAX_OMML {
            return Err(bad(cmd, "`omml` is too large"));
        }
        let t = x.trim();
        if !t.starts_with('<') || !(t.contains("oMath") || t.contains("oMathPara")) {
            return Err(bad(cmd, "`omml` is not an Office Math (m:oMath) element"));
        }
        deckcraft_math::from_omml(t)
    } else if let Some(x) = str_param(p, "linear") {
        if x.len() > MAX_LINEAR {
            return Err(bad(cmd, "`linear` is too large"));
        }
        deckcraft_math::from_linear(x)
    } else {
        return Err(bad(cmd, "missing `linear` or `omml`"));
    };
    if m.is_empty() || deckcraft_math::to_linear(&m).trim().is_empty() {
        return Err(bad(cmd, "the equation is empty"));
    }
    if let Some(d) = bool_param(p, "display") {
        m.para = d;
    }
    Ok(m)
}

/// The run payload for an equation: canonical OMML and its linear text (never empty, so the
/// run keeps a character width in the text).
fn payload(m: &Math) -> (String, String) {
    let linear = deckcraft_math::to_linear(m);
    let linear = if linear.trim().is_empty() { "\u{25A1}".to_string() } else { linear };
    (deckcraft_math::to_omml(m), linear)
}

fn insert_equation(s: &mut Session, p: &Value) -> Result<Value> {
    let m = math_param("insert.equation", p)?;
    let (omml, linear) = payload(&m);
    let rect = rect_param(p, "rect").unwrap_or_else(|| super::insert::default_rect(s, 300.0, 50.0));
    let mut shape = super::insert::new_text_box(rect, "");
    shape.name = String::new();
    if let Some(tb) = shape.text.as_mut()
        && let Some(para) = tb.paragraphs.first_mut()
    {
        let props = RunProps { size: Some(28.0), font: Some("Liberation Serif".into()), ..Default::default() };
        para.end_props = props.clone();
        para.runs = vec![Run { text: linear.clone(), props, kind: RunKind::Math { omml: omml.clone() } }];
    }
    let id = super::insert::add_shape(s, shape, true)?;
    super::text::fit_text_box(s, id)?;
    Ok(json!({"id": id, "omml": omml, "linear": linear}))
}

/// Where an equation lives: shape, paragraph, run.
fn locate(s: &Session, cmd: &str, p: &Value) -> Result<(ShapeId, usize, usize)> {
    let st = s.doc()?;
    let id = id_param(p, "id")
        .or_else(|| st.selection.text.as_ref().map(|t| t.shape))
        .or_else(|| st.selection.shapes.first().copied())
        .ok_or_else(|| bad(cmd, "select an equation or pass `id`"))?;
    let shape = st.shape(id).ok_or_else(|| EngineError::Other(format!("no shape {id}")))?;
    let body = shape.text.as_ref().ok_or_else(|| bad(cmd, "the shape has no text"))?;
    let is_math = |pi: usize, ri: usize| body.paragraphs.get(pi).and_then(|q| q.runs.get(ri)).is_some_and(|r| matches!(r.kind, RunKind::Math { .. }));
    if let (Some(pi), Some(ri)) = (usize_param(p, "paragraph"), usize_param(p, "run")) {
        return if is_math(pi, ri) { Ok((id, pi, ri)) } else { Err(bad(cmd, "that run is not an equation")) };
    }
    // The equation the insertion point touches, else the first one in the shape.
    if let Some(t) = st.selection.text.as_ref().filter(|t| t.shape == id) {
        let (a, b) = t.ordered();
        if let Some(q) = body.paragraphs.get(a.0) {
            let mut at = 0;
            for (ri, r) in q.runs.iter().enumerate() {
                let end = at + r.char_len();
                if matches!(r.kind, RunKind::Math { .. }) && b.0 == a.0 && at <= b.1 && a.1 <= end {
                    return Ok((id, a.0, ri));
                }
                at = end;
            }
        }
    }
    for (pi, q) in body.paragraphs.iter().enumerate() {
        if let Some(ri) = q.runs.iter().position(|r| matches!(r.kind, RunKind::Math { .. })) {
            return Ok((id, pi, ri));
        }
    }
    Err(bad(cmd, "no equation found"))
}

fn update(s: &mut Session, p: &Value) -> Result<Value> {
    let m = math_param("equation.update", p)?;
    let (id, pi, ri) = locate(s, "equation.update", p)?;
    let (omml, linear) = payload(&m);
    let (o, l) = (omml.clone(), linear.clone());
    s.edit(|doc, sel| {
        let shapes = crate::shapes_mut(doc, sel).ok_or_else(|| bad("equation.update", "no slide"))?;
        let run = deckcraft_model::find_shape_mut(shapes, id)
            .and_then(|sh| sh.text.as_mut())
            .and_then(|tb| tb.paragraphs.get_mut(pi))
            .and_then(|q| q.runs.get_mut(ri))
            .ok_or_else(|| bad("equation.update", "the equation is gone"))?;
        run.text = l;
        run.kind = RunKind::Math { omml: o };
        Ok(())
    })?;
    super::text::fit_text_box(s, id)?;
    Ok(json!({"id": id, "paragraph": pi, "run": ri, "omml": omml, "linear": linear}))
}

fn describe(m: &Math) -> Value {
    json!({
        "omml": deckcraft_math::to_omml(m),
        "linear": deckcraft_math::to_linear(m),
        "display": m.para,
        "tree": serde_json::to_value(m).unwrap_or(Value::Null),
    })
}

fn get(s: &mut Session, p: &Value) -> Result<Value> {
    let (id, pi, ri) = locate(s, "equation.get", p)?;
    let run = s
        .doc()?
        .shape(id)
        .and_then(|sh| sh.text.as_ref())
        .and_then(|tb| tb.paragraphs.get(pi))
        .and_then(|q| q.runs.get(ri))
        .cloned()
        .ok_or_else(|| bad("equation.get", "the equation is gone"))?;
    let RunKind::Math { omml } = &run.kind else { return Err(bad("equation.get", "that run is not an equation")) };
    let mut v = describe(&deckcraft_math::from_omml(omml));
    if let Some(o) = v.as_object_mut() {
        o.insert("id".into(), json!(id));
        o.insert("paragraph".into(), json!(pi));
        o.insert("run".into(), json!(ri));
    }
    Ok(v)
}

fn templates(_s: &mut Session, _p: &Value) -> Result<Value> {
    let list: Vec<Value> = deckcraft_math::templates()
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "label": t.label,
                "group": t.group,
                "linear": deckcraft_math::to_linear(&t.math),
                "omml": deckcraft_math::to_omml(&t.math),
            })
        })
        .collect();
    Ok(Value::Array(list))
}

fn from_linear(_s: &mut Session, p: &Value) -> Result<Value> {
    let text = str_param(p, "linear").ok_or_else(|| bad("equation.fromLinear", "missing `linear`"))?;
    if text.len() > MAX_LINEAR {
        return Err(bad("equation.fromLinear", "`linear` is too large"));
    }
    let mut m = deckcraft_math::from_linear(text);
    if let Some(d) = bool_param(p, "display") {
        m.para = d;
    }
    Ok(describe(&m))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::*;

    fn session() -> Session {
        Session::with_new()
    }

    fn math_run(s: &Session, id: u64) -> deckcraft_model::text::Run {
        let sh = s.doc().unwrap().shape(deckcraft_model::ShapeId(id as u32)).unwrap().clone();
        sh.text.unwrap().paragraphs[0].runs[0].clone()
    }

    #[test]
    fn insert_creates_box_with_math_run_and_undoes() {
        let mut s = session();
        let before = s.doc().unwrap().current_slide().unwrap().shapes.len();
        let r = s.execute("insert.equation", &json!({"linear": "a^2+b^2=c^2"})).unwrap();
        let id = r["id"].as_u64().unwrap();
        assert!(r["omml"].as_str().unwrap().contains("xmlns:m="));
        let run = math_run(&s, id);
        assert!(matches!(&run.kind, deckcraft_model::text::RunKind::Math { omml } if omml.contains("xmlns:m=")));
        assert!(!run.text.is_empty());
        assert_eq!(run.props.size, Some(28.0));
        assert_eq!(s.doc().unwrap().current_slide().unwrap().shapes.len(), before + 1);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().current_slide().unwrap().shapes.len(), before);
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().current_slide().unwrap().shapes.len(), before + 1);
        assert!(math_run(&s, id).text.contains('c'));
    }

    #[test]
    fn update_get_round_trip_keeps_props_and_undoes() {
        let mut s = session();
        let id = s.execute("insert.equation", &json!({"linear": "x/2"})).unwrap()["id"].as_u64().unwrap();
        let before = math_run(&s, id);
        let r = s.execute("equation.update", &json!({"id": id, "linear": "sqrt(x)+1", "display": true})).unwrap();
        assert!(r["omml"].as_str().unwrap().contains("oMathPara"));
        let after = math_run(&s, id);
        assert_eq!(after.props, before.props);
        assert_ne!(after.text, before.text);
        let g = s.execute("equation.get", &json!({"id": id})).unwrap();
        assert_eq!(g["display"], true);
        assert_eq!(g["linear"], after.text);
        assert!(g["tree"].is_object());
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(math_run(&s, id), before);
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(math_run(&s, id), after);
    }

    #[test]
    fn update_accepts_omml() {
        let mut s = session();
        let id = s.execute("insert.equation", &json!({"linear": "1"})).unwrap()["id"].as_u64().unwrap();
        let omml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath>"#;
        s.execute("equation.update", &json!({"id": id, "omml": omml})).unwrap();
        let g = s.execute("equation.get", &json!({"id": id})).unwrap();
        assert!(g["omml"].as_str().unwrap().contains("<m:f>"));
        assert!(g["omml"].as_str().unwrap().contains("xmlns:m="));
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        let mut s = session();
        let before = s.doc().unwrap().revision;
        for p in [
            json!({}),
            json!({"linear": ""}),
            json!({"linear": "   "}),
            json!({"omml": "not xml at all"}),
            json!({"omml": "<<<"}),
            json!({"omml": "<a><b/></a>"}),
            json!({"omml": "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"></m:oMath>"}),
            json!({"omml": 5}),
        ] {
            assert!(s.execute("insert.equation", &p).is_err(), "{p}");
        }
        assert_eq!(s.doc().unwrap().revision, before);
        let huge = "x".repeat(2 << 20);
        assert!(s.execute("insert.equation", &json!({"linear": huge})).is_err());
        // update/get with nothing to act on
        assert!(s.execute("equation.get", &json!({})).is_err());
        assert!(s.execute("equation.update", &json!({"id": 424242, "linear": "x"})).is_err());
        let title = s.doc().unwrap().current_slide().unwrap().shapes[0].id.0;
        assert!(s.execute("equation.get", &json!({"id": title})).is_err());
        assert!(s.execute("equation.update", &json!({"id": title, "linear": "x", "paragraph": 0, "run": 0})).is_err());
    }

    #[test]
    fn templates_and_from_linear_are_queries() {
        let mut s = session();
        let t = s.execute("equation.templates", &json!({})).unwrap();
        let list = t.as_array().unwrap();
        assert!(list.len() > 10);
        assert!(list.iter().any(|x| x["id"] == "frac"));
        assert!(list.iter().all(|x| x["omml"].as_str().unwrap().contains("xmlns:m=")));
        let r = s.execute("equation.fromLinear", &json!({"linear": "(a+b)/c"})).unwrap();
        assert!(r["omml"].as_str().unwrap().contains("<m:f>"));
        assert!(s.execute("equation.fromLinear", &json!({})).is_err());
        // Queries leave the document and history alone.
        assert!(s.doc().unwrap().history.undo.is_empty());
    }

    #[test]
    fn text_editing_removes_a_math_run_whole() {
        let mut s = session();
        let id = s.execute("insert.equation", &json!({"linear": "a/b"})).unwrap()["id"].as_u64().unwrap();
        let n = math_run(&s, id).text.chars().count();
        s.execute("text.edit", &json!({"id": id, "end": true})).unwrap();
        s.execute("text.delete", &json!({"dir": "backward"})).unwrap();
        let sh = s.doc().unwrap().shape(deckcraft_model::ShapeId(id as u32)).unwrap().clone();
        assert!(sh.text.unwrap().paragraphs[0].runs.iter().all(|r| r.kind == deckcraft_model::text::RunKind::Text), "{n}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(matches!(math_run(&s, id).kind, deckcraft_model::text::RunKind::Math { .. }));
    }
}
