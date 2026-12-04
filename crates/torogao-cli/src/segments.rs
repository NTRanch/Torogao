//! The segment-manifest/1 tool family (T7 tranche 2): the
//! B1 scene player's three tools, landed from the `seg-mcp`
//! seat server (T7 tranche 1) over the bundled
//! `cinematic-segments` crate (`crates/torogao-segments`).
//!
//! The seat surface's contract is unchanged: the same tool
//! names, the same argument shapes, the same result documents,
//! and domain refusals carrying the crate's typed `SEG-*`
//! codes. The one shape adaptation is the house envelope: this
//! registry's results are payload JSON, so the frozen / trace
//! documents ride twice — parsed, as `document`, and verbatim
//! canonical bytes, as `canonical` — which is what keeps the
//! freeze byte-identity checkable through this surface.
//!
//! All three tools are pure functions over the caller's
//! document: no state, no writes.

use std::collections::BTreeMap;

use cinematic_segments::{PlayInputs, freeze_document, play, serialize_canonical, sha256_hex};
use serde_json::{Value, json};

use crate::registry::ToolResult;

/// The manifest argument, or the registry's typed
/// invalid-arguments failure.
fn manifest_arg(args: &Value) -> Result<Value, ToolResult> {
    match args.get("manifest") {
        Some(doc) if doc.is_object() => Ok(doc.clone()),
        _ => Err(ToolResult::fail(
            "invalid_arguments",
            "argument 'manifest' (object) is required",
        )),
    }
}

/// A crate refusal as a registry failure: the SEG-* code is
/// the error code, the crate's named text the message — the
/// same refusal the `seg-player` CLI prints.
fn refusal(error: cinematic_segments::SegError) -> ToolResult {
    ToolResult::fail(error.code, &error.to_string())
}

/// `segment_manifest_validate`: the format's typed rules over
/// the supplied document.
pub fn tool_segment_manifest_validate(args: &Value) -> ToolResult {
    let doc = match manifest_arg(args) {
        Ok(doc) => doc,
        Err(err) => return err,
    };
    match cinematic_segments::validate(&doc) {
        Ok(()) => ToolResult::ok(json!({"valid": true})),
        Err(error) => refusal(error),
    }
}

/// `segment_manifest_freeze`: validate and freeze; the frozen
/// document returns parsed and as canonical bytes, with its
/// freeze hash.
pub fn tool_segment_manifest_freeze(args: &Value) -> ToolResult {
    let doc = match manifest_arg(args) {
        Ok(doc) => doc,
        Err(err) => return err,
    };
    match freeze_document(&doc) {
        Ok(frozen) => {
            let canonical = serialize_canonical(&frozen);
            let freeze_hash = frozen
                .get("freeze")
                .and_then(|freeze| freeze.get("hash"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            ToolResult::ok(json!({
                "canonical": canonical,
                "canonical_sha256": sha256_hex(canonical.as_bytes()),
                "document": frozen,
                "freeze_hash": freeze_hash,
            }))
        }
        Err(error) => refusal(error),
    }
}

/// The play inputs object, parsed with the seat surface's
/// rules (loop counts are non-negative integers; the two
/// signals are optional tick counts).
fn play_inputs(args: &Value) -> Result<PlayInputs, ToolResult> {
    let mut inputs = PlayInputs::default();
    let Some(given) = args.get("inputs") else {
        return Ok(inputs);
    };
    if let Some(loops) = given.get("loops") {
        let Some(object) = loops.as_object() else {
            return Err(ToolResult::fail(
                "invalid_arguments",
                "inputs.loops must be an object of segment name -> count",
            ));
        };
        let mut map = BTreeMap::new();
        for (name, count) in object {
            let Some(count) = count.as_u64() else {
                return Err(ToolResult::fail(
                    "invalid_arguments",
                    "inputs.loops values must be non-negative integers",
                ));
            };
            map.insert(name.clone(), count);
        }
        inputs.loops = map;
    }
    inputs.interrupt_at_tick = given.get("interrupt_at_tick").and_then(Value::as_u64);
    inputs.max_ticks = given.get("max_ticks").and_then(Value::as_u64);
    Ok(inputs)
}

/// `segment_play`: play the document through the generic
/// scene player and return the deterministic
/// segment-trace/1 document.
pub fn tool_segment_play(args: &Value) -> ToolResult {
    let doc = match manifest_arg(args) {
        Ok(doc) => doc,
        Err(err) => return err,
    };
    let inputs = match play_inputs(args) {
        Ok(inputs) => inputs,
        Err(err) => return err,
    };
    match play(&doc, &inputs) {
        Ok(trace) => ToolResult::ok(json!({
            "canonical": trace.to_canonical_string(),
            "document": trace.document,
            "trace_hash": trace.hash(),
        })),
        Err(error) => refusal(error),
    }
}
