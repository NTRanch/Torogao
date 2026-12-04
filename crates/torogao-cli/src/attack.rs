//! The `attack_record_validate` tool (T7 tranche 2): the
//! B4 combat-data surface, landed in the registry over the
//! merged `torogao-combat-data` crate.
//!
//! The record arrives as raw document text (`record_text`),
//! not as a parsed JSON value, on purpose: the format's
//! lexer-class refusals — `DuplicateKey`, `TrailingContent`,
//! `NonIntegerNumber` — are part of its validation contract
//! and are only reachable over the document's own bytes. A
//! client that already holds the document as JSON text loses
//! nothing; a parsed value would silently forgive all three.
//!
//! Validation is the crate's own composition: `parse_attack`
//! (which carries shape validation), plus binding validation
//! when the caller supplies any registry argument —
//! `clip_ids`, `collider_sets` (collider-set/1 document
//! texts), `templates` (a state-templates/1 document text;
//! the builtin library is in force when bindings run without
//! one). Every refusal names its `CombatError` variant.

use std::collections::BTreeSet;

use combat_data::{
    Registry, builtin_library, parse_attack, parse_collider_set, parse_library, serialize_attack,
    validate_bindings,
};
use serde_json::{Value, json};

use crate::registry::ToolResult;

/// A crate refusal as a registry failure: the variant name
/// is the error code, the crate's named text the message.
fn refusal(error: combat_data::CombatError) -> ToolResult {
    ToolResult::fail(error.name(), &error.to_string())
}

/// A malformed registry argument (wrong JSON shape).
fn invalid(detail: &str) -> ToolResult {
    ToolResult::fail("invalid_arguments", detail)
}

/// `attack_record_validate`: parse + shape-validate an
/// attack/1 record, optionally binding-validate it against
/// caller-supplied registries.
pub fn tool_attack_record_validate(args: &Value) -> ToolResult {
    let text = match crate::registry::string_arg(args, "record_text") {
        Ok(text) => text,
        Err(err) => return err,
    };
    let record = match parse_attack(&text) {
        Ok(record) => record,
        Err(error) => return refusal(error),
    };
    let bindings_requested = args.get("clip_ids").is_some()
        || args.get("collider_sets").is_some()
        || args.get("templates").is_some();
    let mut bindings_checked = false;
    if bindings_requested {
        let templates = match args.get("templates") {
            Some(Value::String(doc)) => match parse_library(doc) {
                Ok(library) => library,
                Err(error) => return refusal(error),
            },
            Some(_) => return invalid("argument 'templates' (string) is required"),
            None => match builtin_library() {
                Ok(library) => library,
                Err(error) => return refusal(error),
            },
        };
        let mut collider_sets = Vec::new();
        if let Some(given) = args.get("collider_sets") {
            let Some(docs) = given.as_array() else {
                return invalid("argument 'collider_sets' (array of strings) is required");
            };
            for doc in docs {
                let Some(doc) = doc.as_str() else {
                    return invalid("argument 'collider_sets' (array of strings) is required");
                };
                match parse_collider_set(doc) {
                    Ok(set) => collider_sets.push(set),
                    Err(error) => return refusal(error),
                }
            }
        }
        let mut clip_ids = BTreeSet::new();
        if let Some(given) = args.get("clip_ids") {
            let Some(ids) = given.as_array() else {
                return invalid("argument 'clip_ids' (array of strings) is required");
            };
            for id in ids {
                let Some(id) = id.as_str() else {
                    return invalid("argument 'clip_ids' (array of strings) is required");
                };
                clip_ids.insert(id.to_string());
            }
        }
        let registry = Registry {
            clip_ids: &clip_ids,
            collider_sets: &collider_sets,
            templates: &templates,
        };
        if let Err(error) = validate_bindings(&record, &registry) {
            return refusal(error);
        }
        bindings_checked = true;
    }
    ToolResult::ok(json!({
        "bindings_checked": bindings_checked,
        "canonical": serialize_attack(&record),
        "format": "attack/1",
        "id": record.id,
        "valid": true,
    }))
}
