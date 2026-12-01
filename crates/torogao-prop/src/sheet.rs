//! Hand surface (a) (G-P0 DESIGN section 4.7): a
//! human-legible rendering of a prop record — the
//! `staging_sheet()` pattern. The sheet is a reading surface
//! only; the canonical JSON is the record. Hand-authored JSON
//! and code-built records freeze identically (the gate
//! exercises this), so the sheet and the file are two views
//! of one contract.

use serde_json::Value;

use crate::refusal::R;
use crate::validate::{figure_value, validate_record};

/// Renders a validated record as a plain-text sheet.
pub fn render_sheet(record: &Value) -> R<String> {
    validate_record(record)?;
    let map = record.as_object().expect("validated record is an object");
    let identity = map.get("identity").and_then(Value::as_object);
    let get_str = |m: Option<&serde_json::Map<String, Value>>, key: &str| -> String {
        m.and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let mut out = String::new();
    out.push_str(&format!(
        "PROP SHEET — {} ({})\n",
        get_str(identity, "name"),
        map.get("id").and_then(Value::as_str).unwrap_or("")
    ));
    out.push_str(&format!(
        "class: {}    format: prop-record/1 v{}\n",
        map.get("class").and_then(Value::as_str).unwrap_or(""),
        map.get("version").and_then(Value::as_i64).unwrap_or(0)
    ));
    out.push_str(&format!("{}\n", get_str(identity, "description")));
    let wielder = identity
        .and_then(|i| i.get("wielder"))
        .and_then(Value::as_str)
        .unwrap_or("(unbound)");
    out.push_str(&format!("wielder: {wielder}\n\n"));

    if let Some(geometry) = map.get("geometry").and_then(Value::as_object) {
        out.push_str("geometry (long-axis stations, mm):\n");
        if let Some(stations) = geometry.get("stations").and_then(Value::as_array) {
            for station in stations {
                out.push_str(&format!(
                    "  {:<16} at {:>8}  section {:<12} {} x {}\n",
                    station.get("name").and_then(Value::as_str).unwrap_or(""),
                    fmt_fig(station.get("at_mm")),
                    station.get("section").and_then(Value::as_str).unwrap_or(""),
                    fmt_fig(station.get("width_mm")),
                    fmt_fig(station.get("depth_mm")),
                ));
            }
        }
        if let Some(overall) = geometry.get("overall").and_then(Value::as_object) {
            out.push_str(&format!(
                "  overall: {} x {} x {}   balance at {}\n",
                fmt_fig(overall.get("length_mm")),
                fmt_fig(overall.get("width_mm")),
                fmt_fig(overall.get("height_mm")),
                fmt_fig(geometry.get("balance")),
            ));
        }
        out.push('\n');
    }
    if let Some(grips) = map.get("grips").and_then(Value::as_array) {
        if !grips.is_empty() {
            out.push_str("grips:\n");
            for grip in grips {
                out.push_str(&format!(
                    "  {} ({}) — {}\n",
                    grip.get("role").and_then(Value::as_str).unwrap_or(""),
                    grip.get("hand").and_then(Value::as_str).unwrap_or(""),
                    grip.get("wrap").and_then(Value::as_str).unwrap_or(""),
                ));
            }
            out.push('\n');
        }
    }
    if let Some(anchors) = map.get("fixture_anchors").and_then(Value::as_array) {
        if !anchors.is_empty() {
            out.push_str("fixture anchors:\n");
            for anchor in anchors {
                out.push_str(&format!(
                    "  {} — {}\n",
                    anchor.get("name").and_then(Value::as_str).unwrap_or(""),
                    anchor.get("role").and_then(Value::as_str).unwrap_or(""),
                ));
            }
            out.push('\n');
        }
    }
    if let Some(channels) = map.get("channels").and_then(Value::as_array) {
        if channels.is_empty() {
            out.push_str("channels: none (rigid)\n");
        } else {
            out.push_str("channels:\n");
            for channel in channels {
                out.push_str(&format!(
                    "  {} — {}\n",
                    channel.get("id").and_then(Value::as_str).unwrap_or(""),
                    channel.get("kind").and_then(Value::as_str).unwrap_or(""),
                ));
            }
        }
    }
    Ok(out)
}

fn fmt_fig(figure: Option<&Value>) -> String {
    match figure.and_then(figure_value) {
        Some(v) => {
            let class = figure
                .and_then(|f| f.get("class"))
                .and_then(Value::as_str)
                .unwrap_or("");
            format!("{v} [{class}]")
        }
        None => "— [NO-EVIDENCE]".to_string(),
    }
}
