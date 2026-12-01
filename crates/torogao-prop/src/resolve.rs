//! `resolve()`: the pure binding functions.
//!
//! - [`resolve_template`] turns a `prop-template/1` plus a
//!   `body-parameters/1` binding input into a `prop-record/1`
//!   instance. Every `relative` figure is replaced by its
//!   computed literal; the result is re-validated as a record
//!   before it is returned, so a resolved value can never be
//!   an invalid record.
//! - [`resolve_grips`] binds a record's grip frames to a
//!   puppet's `GripAnchorL` / `GripAnchorR` anchors (the
//!   anchors this tranche adds to the `torogao-template/1`
//!   vocabulary). Fail-closed: a missing anchor is
//!   `PRP-GRIP-ANCHOR`, a span the wielder cannot reach is
//!   `PRP-GRIP-SPAN`. There is no approximate placement.
//!
//! Both functions are pure: same inputs, byte-identical
//! outputs (the twin-run gate exercises exactly this).

use serde_json::{Map, Value};

use crate::canon::freeze_hex;
use crate::refusal::{R, Refusal};
use crate::validate::{as_arr, as_obj, figure_value, req, validate_record, validate_template};

/// The format id of the binding-input document.
pub const BODY_PARAMETERS_FORMAT: &str = "body-parameters/1";

/// Default grip-span tolerance in mm, used when a span figure
/// states no `tolerance_mm` of its own. Named here so the
/// default is a decision in the open, not a hidden constant in
/// a comparison.
pub const SPAN_TOLERANCE_DEFAULT_MM: f64 = 25.0;

/// One grip's binding outcome: which puppet anchor the grip
/// frame binds to.
#[derive(Debug, Clone, PartialEq)]
pub struct GripBind {
    /// The grip's role in the record (`primary`, `secondary`,
    /// `mount`).
    pub role: String,
    /// The grip's declared hand.
    pub hand: String,
    /// The puppet anchor it binds to, or `None` when the frame
    /// is positioned by another grip's binding (a two-hand
    /// secondary once the primary binds).
    pub anchor: Option<String>,
}

/// The outcome of a successful grip resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct GripBinding {
    /// The record's id.
    pub record_id: String,
    /// Per-grip bindings, in record order.
    pub binds: Vec<GripBind>,
    /// The span check outcome, when a span was stated and a
    /// wielder reach was available to check it against:
    /// `(span_mm, hand_to_hand_mm, tolerance_mm)`.
    pub span_check: Option<(f64, f64, f64)>,
}

/// Reads one named measurement (in mm) from a
/// `body-parameters/1` document. The document's shape is
/// G-P1's binding contract: `{format, id, measurements:
/// {<name>: <classed figure>}}`.
pub fn body_measurement(body: &Value, name: &str) -> R<f64> {
    let body = as_obj(body, "body-parameters")?;
    match body.get("format").and_then(Value::as_str) {
        Some(BODY_PARAMETERS_FORMAT) => {}
        other => {
            return Err(Refusal::new(
                "PRP-TEMPLATE",
                format!(
                    "body-parameters: format must be {BODY_PARAMETERS_FORMAT}, \
                     got {other:?}"
                ),
            ));
        }
    }
    let measurements = as_obj(
        body.get("measurements").ok_or_else(|| {
            Refusal::new("PRP-TEMPLATE", "body-parameters: no measurements block")
        })?,
        "body-parameters.measurements",
    )?;
    let figure = measurements.get(name).ok_or_else(|| {
        Refusal::new(
            "PRP-TEMPLATE",
            format!("body-parameters: no measurement named `{name}`"),
        )
    })?;
    figure_value(figure).ok_or_else(|| {
        Refusal::new(
            "PRP-TEMPLATE",
            format!("body-parameters: measurement `{name}` carries no value"),
        )
    })
}

/// Resolves a template against body parameters, producing a
/// validated `prop-record/1` instance.
pub fn resolve_template(template: &Value, body: &Value) -> R<Value> {
    validate_template(template)?;
    // The parameter environment: body measurements first, then
    // the template's derived parameters in declaration order
    // (each may reference anything already in the environment).
    let mut env: Vec<(String, f64)> = Vec::new();
    let body_map = as_obj(body, "body-parameters")?;
    let measurements = as_obj(
        body_map.get("measurements").ok_or_else(|| {
            Refusal::new("PRP-TEMPLATE", "body-parameters: no measurements block")
        })?,
        "body-parameters.measurements",
    )?;
    for (name, figure) in measurements {
        if let Some(v) = figure_value(figure) {
            env.push((name.clone(), v));
        }
    }
    if let Some(derived) = template.get("derived_params") {
        let derived = as_obj(derived, "template.derived_params")?;
        for (name, expr) in derived {
            let expr = as_obj(expr, "template.derived_params")?;
            let param = expr
                .get("param")
                .and_then(Value::as_str)
                .ok_or_else(|| Refusal::new("PRP-TEMPLATE", "derived param: no param"))?;
            let factor = expr
                .get("factor")
                .and_then(Value::as_f64)
                .ok_or_else(|| Refusal::new("PRP-TEMPLATE", "derived param: no factor"))?;
            let base = env_lookup(&env, param)?;
            env.push((name.clone(), base * factor));
        }
    }
    let mut record = template.clone();
    {
        let map = record
            .as_object_mut()
            .expect("validated template is an object");
        map.insert(
            "format".to_string(),
            Value::String(crate::validate::RECORD_FORMAT.to_string()),
        );
        map.remove("derived_params");
    }
    rewrite_relatives(&mut record, &env)?;
    // Provenance: the template joins the governing references,
    // cited by its freeze, so the instance names its source.
    let provenance = record
        .as_object_mut()
        .expect("validated template is an object")
        .get_mut("provenance")
        .and_then(Value::as_object_mut)
        .expect("validated template carries provenance");
    if let Some(refs) = provenance
        .get_mut("governing_references")
        .and_then(Value::as_array_mut)
    {
        refs.push(serde_json::json!({
            "what": "prop-template/1 source template",
            "id": template
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            "freeze": freeze_hex(template),
        }));
    }
    validate_record(&record)?;
    Ok(record)
}

fn env_lookup(env: &[(String, f64)], name: &str) -> R<f64> {
    env.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            Refusal::new(
                "PRP-TEMPLATE",
                format!("relative figure references unknown parameter `{name}`"),
            )
        })
}

/// Rewrites every `relative` figure in the document to its
/// literal computed value, preserving the figure's class and
/// evidence payload. Depth-bounded by the document's own
/// nesting (input size is bounded at parse).
fn rewrite_relatives(value: &mut Value, env: &[(String, f64)]) -> R<()> {
    match value {
        Value::Object(map) => {
            if let Some(relative) = map.get("relative").cloned() {
                let relative = as_obj(&relative, "figure.relative")?;
                let param = relative
                    .get("param")
                    .and_then(Value::as_str)
                    .ok_or_else(|| Refusal::new("PRP-TEMPLATE", "relative figure: no param"))?;
                let factor = relative
                    .get("factor")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| Refusal::new("PRP-TEMPLATE", "relative figure: no factor"))?;
                let computed = env_lookup(env, param)? * factor;
                map.remove("relative");
                map.insert(
                    "value".to_string(),
                    serde_json::Number::from_f64(computed)
                        .map(Value::Number)
                        .ok_or_else(|| {
                            Refusal::new(
                                "PRP-TEMPLATE",
                                "relative figure computed a non-finite value",
                            )
                        })?,
                );
                return Ok(());
            }
            for item in map.values_mut() {
                rewrite_relatives(item, env)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                rewrite_relatives(item, env)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Binds a record's grips to a puppet's grip anchors.
///
/// `puppet` is a `torogao-template/1` puppet document; its
/// `anchors` name map must declare `GripAnchorL` /
/// `GripAnchorR` (as anchor names among its values) for the
/// hands the record's grips need. `body`, when supplied,
/// provides the wielder's `hand_to_hand_mm` reach for the
/// span check.
pub fn resolve_grips(record: &Value, puppet: &Value, body: Option<&Value>) -> R<GripBinding> {
    validate_record(record)?;
    let record_map = as_obj(record, "record")?;
    let record_id = record_map
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let anchors = puppet_anchor_names(puppet)?;
    let grips = as_arr(req(record_map, "grips", "record")?, "grips")?;
    let mut binds: Vec<GripBind> = Vec::new();
    for grip in grips {
        let grip = as_obj(grip, "grip")?;
        let role = grip.get("role").and_then(Value::as_str).unwrap_or("");
        let hand = grip.get("hand").and_then(Value::as_str).unwrap_or("");
        let bind = bind_one_grip(role, hand, &anchors, &binds)?;
        binds.push(bind);
    }
    let span_check = check_span(grips, body)?;
    Ok(GripBinding {
        record_id,
        binds,
        span_check,
    })
}

fn puppet_anchor_names(puppet: &Value) -> R<Vec<String>> {
    let puppet = as_obj(puppet, "puppet")?;
    let anchors = puppet
        .get("anchors")
        .ok_or_else(|| Refusal::new("PRP-GRIP-ANCHOR", "puppet declares no anchors map"))?;
    let anchors = as_obj(anchors, "puppet.anchors")?;
    let mut names: Vec<String> = anchors
        .values()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    names.sort();
    Ok(names)
}

fn bind_one_grip(role: &str, hand: &str, anchors: &[String], prior: &[GripBind]) -> R<GripBind> {
    let has = |name: &str| anchors.iter().any(|a| a == name);
    let missing = |anchor: &str| {
        Refusal::new(
            "PRP-GRIP-ANCHOR",
            format!(
                "grip `{role}` (hand {hand}) needs puppet anchor `{anchor}`, \
                 which the puppet does not declare; no approximate placement \
                 is made"
            ),
        )
    };
    let anchor = match hand {
        "left" => {
            if !has("GripAnchorL") {
                return Err(missing("GripAnchorL"));
            }
            Some("GripAnchorL".to_string())
        }
        "right" => {
            if !has("GripAnchorR") {
                return Err(missing("GripAnchorR"));
            }
            Some("GripAnchorR".to_string())
        }
        "either" => {
            if has("GripAnchorR") {
                Some("GripAnchorR".to_string())
            } else if has("GripAnchorL") {
                Some("GripAnchorL".to_string())
            } else {
                return Err(missing("GripAnchorL or GripAnchorR"));
            }
        }
        "both" => {
            if role == "primary" {
                if !has("GripAnchorR") {
                    return Err(missing("GripAnchorR"));
                }
                if !has("GripAnchorL") {
                    return Err(missing("GripAnchorL"));
                }
                Some("GripAnchorR+GripAnchorL".to_string())
            } else {
                // A two-hand secondary frame is positioned by
                // the primary's binding plus the span; it needs
                // the primary to have bound first.
                if !prior
                    .iter()
                    .any(|b| b.role == "primary" && b.anchor.is_some())
                {
                    return Err(Refusal::new(
                        "PRP-GRIP-ANCHOR",
                        format!(
                            "grip `{role}` (hand both) is positioned by the \
                             primary grip, which has not bound"
                        ),
                    ));
                }
                None
            }
        }
        _ => {
            return Err(Refusal::new(
                "PRP-TYPE",
                format!("grip `{role}`: unknown hand `{hand}`"),
            ));
        }
    };
    Ok(GripBind {
        role: role.to_string(),
        hand: hand.to_string(),
        anchor,
    })
}

fn check_span(grips: &[Value], body: Option<&Value>) -> R<Option<(f64, f64, f64)>> {
    let mut primary: Option<&Map<String, Value>> = None;
    let mut secondary: Option<&Map<String, Value>> = None;
    for grip in grips {
        let grip = as_obj(grip, "grip")?;
        match grip.get("role").and_then(Value::as_str) {
            Some("primary") => primary = Some(grip),
            Some("secondary") => secondary = Some(grip),
            _ => {}
        }
    }
    let Some(primary) = primary else {
        return Ok(None);
    };
    let Some(span_figure) = primary.get("span_mm") else {
        return Ok(None);
    };
    let Some(span_mm) = figure_value(span_figure) else {
        return Ok(None);
    };
    let tolerance_mm = span_figure
        .get("tolerance_mm")
        .and_then(Value::as_f64)
        .unwrap_or(SPAN_TOLERANCE_DEFAULT_MM);
    // Internal consistency: the stated span must equal the
    // distance between the two grip frames, when both frames
    // carry values.
    if let Some(secondary) = secondary {
        if let (Some(a), Some(b)) = (grip_origin(primary), grip_origin(secondary)) {
            let dist =
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            if (dist - span_mm).abs() > tolerance_mm {
                return Err(Refusal::new(
                    "PRP-GRIP-SPAN",
                    format!(
                        "grip span stated {span_mm} mm but the grip frames are \
                         {dist:.3} mm apart (tolerance {tolerance_mm} mm)"
                    ),
                ));
            }
        }
    }
    // Wielder reach: the span must equal the wielder's
    // resolved hand-to-hand reach within the stated tolerance.
    if let Some(body) = body {
        if let Ok(reach) = body_measurement(body, "hand_to_hand_mm") {
            if (reach - span_mm).abs() > tolerance_mm {
                return Err(Refusal::new(
                    "PRP-GRIP-SPAN",
                    format!(
                        "grip span {span_mm} mm does not equal the wielder's \
                         hand-to-hand reach {reach} mm (tolerance \
                         {tolerance_mm} mm)"
                    ),
                ));
            }
            return Ok(Some((span_mm, reach, tolerance_mm)));
        }
    }
    Ok(None)
}

fn grip_origin(grip: &Map<String, Value>) -> Option<[f64; 3]> {
    let origin = grip.get("origin_mm")?.as_array()?;
    let mut out = [0.0f64; 3];
    for (i, component) in origin.iter().enumerate() {
        out[i] = figure_value(component)?;
    }
    Some(out)
}
