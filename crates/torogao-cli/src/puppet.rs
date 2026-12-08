//! The puppet-assembly tools (spine-animation-ai review
//! tranche, 2026-12-07): `puppet_draw_order_derive` and
//! `puppet_adjustment_validate`, landed over the
//! `torogao-part-assembly` crate's occlusion module.
//!
//! Clean-room: the mechanisms (occlusion-evidence draw order;
//! original/delta/final adjustment records) were adapted from
//! a mechanism-level review of GenielabsOpenSource/
//! spine-animation-ai (PolyForm Noncommercial 1.0) — no
//! upstream code, text, or assets are reproduced. The estate
//! implementation strengthens both: draw order resolves as a
//! topological sort with cyclic evidence refused by name and
//! indecisive pairs reported unresolved, and the adjustment
//! record carries rotation through to its final offset so a
//! rotation delta is verifiable rather than dropped.

use serde_json::{Value, json};
use torogao_part_assembly::occlusion::{
    PartPlacement, derive_draw_order, fit_rgba, load_rgba_png, validate_adjustment_record,
};

use crate::registry::ToolResult;

/// A malformed registry argument (wrong JSON shape).
fn invalid(detail: &str) -> ToolResult {
    ToolResult::fail("invalid_arguments", detail)
}

/// `puppet_draw_order_derive`: derive a back-to-front draw
/// order for placed puppet parts from occlusion evidence in
/// the assembled reference image. Arguments: `reference`
/// (PNG path) and `parts` — an array of {name, path, x, y,
/// width, height} placements on the reference canvas.
pub fn tool_puppet_draw_order_derive(args: &Value) -> ToolResult {
    let reference_path = match crate::registry::string_arg(args, "reference") {
        Ok(text) => text,
        Err(err) => return err,
    };
    let Some(part_args) = args.get("parts").and_then(Value::as_array) else {
        return invalid("argument 'parts' (array) is required");
    };
    let (ref_w, ref_h, reference) = match load_rgba_png(&reference_path) {
        Ok(loaded) => loaded,
        Err(err) => return ToolResult::fail(err.name, &err.detail),
    };
    let mut parts: Vec<PartPlacement> = Vec::new();
    for entry in part_args {
        let (Some(name), Some(path)) = (
            entry.get("name").and_then(Value::as_str),
            entry.get("path").and_then(Value::as_str),
        ) else {
            return invalid("each part requires 'name' and 'path' strings");
        };
        let (Some(x), Some(y), Some(width), Some(height)) = (
            entry.get("x").and_then(Value::as_i64),
            entry.get("y").and_then(Value::as_i64),
            entry
                .get("width")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
            entry
                .get("height")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok()),
        ) else {
            return invalid("each part requires integer 'x', 'y', 'width', 'height'");
        };
        let (src_w, src_h, pixels) = match load_rgba_png(path) {
            Ok(loaded) => loaded,
            Err(err) => return ToolResult::fail(err.name, &err.detail),
        };
        parts.push(PartPlacement {
            name: name.to_string(),
            x,
            y,
            width,
            height,
            rgba: fit_rgba(&pixels, src_w, src_h, width, height),
        });
    }
    match derive_draw_order(&reference, ref_w, ref_h, &parts) {
        Ok(doc) => ToolResult::ok(doc),
        Err(err) => ToolResult::fail(err.name, &err.detail),
    }
}

/// `puppet_adjustment_validate`: validate an adjustment
/// record (per-part original/delta/final offsets plus an
/// optional draw order). The verdict is data — a structurally
/// sound record whose finals do not reconcile returns
/// `valid: false` with named problems, not an error.
pub fn tool_puppet_adjustment_validate(args: &Value) -> ToolResult {
    let Some(record) = args.get("record") else {
        return invalid("argument 'record' (object) is required");
    };
    if !record.is_object() {
        return invalid("argument 'record' (object) is required");
    }
    ToolResult::ok(json!({
        "result": validate_adjustment_record(record),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjustment_tool_round_trips_a_valid_record() {
        let out = tool_puppet_adjustment_validate(&json!({
            "record": {
                "adjustments": {
                    "head": {
                        "original_offset": {"x": 0.0, "y": 0.0},
                        "user_offset": {"dx": 1.5, "dy": 0.0, "drot": 0.0},
                        "final_offset": {"x": 1.5, "y": 0.0}
                    }
                },
                "draw_order": ["head"]
            }
        }));
        assert!(!out.is_error, "{}", out.error_message);
        assert_eq!(out.payload["result"]["valid"], json!(true));
    }

    #[test]
    fn adjustment_tool_rejects_missing_record() {
        let out = tool_puppet_adjustment_validate(&json!({}));
        assert!(out.is_error);
        assert_eq!(out.error_code, "invalid_arguments");
    }
}
