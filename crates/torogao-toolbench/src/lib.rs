//! The toolbench core: forms over the torogao tool
//! registry, generated from the registry's own contracts.
//!
//! The registry (`torogao_cli::registry`) is the single
//! tool layer for the CLI, MCP, and A2A faces; this crate
//! is the fourth face — the hand surface. It holds no
//! tool implementations and no second copy of any tool's
//! parameters: every form is derived at runtime from the
//! registered `ToolMeta::input_schema_json`, and every
//! invocation delegates to `registry::call_tool`, so a
//! tool's contract cannot drift between faces (the
//! hand-maintained-schema defect this design refuses to
//! recreate).
//!
//! The surface mutates no state of its own: selecting a
//! tool and editing its form are view state, and running
//! a tool is exactly the registry call the other faces
//! make — read-only tools stay read-only, export tools
//! write only where their arguments say, and the one
//! disabled tool refuses through the registry's own gate.

// No `#![forbid(unsafe_code)]` here: the Slint
// compiler's generated module carries its own
// `#[allow(unsafe_code)]` for its vtable statics, which
// a crate-level forbid overrules (the torogao-creator-ui
// precedent). This crate's own code writes no unsafe.

use serde_json::{Map, Value};
use torogao_cli::registry::{self, ToolResult};
use torogao_cli::registry_data::ToolMeta;

/// How one schema property is edited by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A free-text string.
    Text,
    /// A checkbox.
    Bool,
    /// A number or integer, parsed from text.
    Number,
    /// An array or object, edited as JSON text.
    Json,
}

impl FieldKind {
    /// The kind's stable label (form dumps, tests).
    pub fn label(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Bool => "bool",
            FieldKind::Number => "number",
            FieldKind::Json => "json",
        }
    }
}

/// One editable field of a tool form.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldSpec {
    /// The argument name (a schema property name).
    pub name: String,
    /// How the field is edited.
    pub kind: FieldKind,
    /// Whether the schema requires the argument.
    pub required: bool,
    /// The schema's own description of the argument.
    pub description: String,
}

/// A tool's hand form: its registry metadata plus the
/// fields generated from its input schema.
#[derive(Debug, Clone)]
pub struct ToolForm {
    /// Surface name, unique across the registry.
    pub name: String,
    /// Owning namespace (the bench's grouping face).
    pub namespace: String,
    /// Short human title.
    pub title: String,
    /// What the tool does.
    pub description: String,
    /// Posture label: "read-only" / "export" / "disabled".
    pub posture: String,
    /// The gate keeping a disabled tool off ("" when none).
    pub gate: String,
    /// The generated fields, in schema order.
    pub fields: Vec<FieldSpec>,
}

/// Generates one tool's form from its registered schema.
///
/// The schema is the registry's own contract text; a
/// schema that does not parse (the registry's gates keep
/// that from shipping) yields a form with no fields
/// rather than a guessed parameter set.
pub fn form_for(tool: &ToolMeta) -> ToolForm {
    let mut fields = Vec::new();
    if let Ok(schema) = serde_json::from_str::<Value>(tool.input_schema_json) {
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
            for (name, property) in properties {
                let kind = match property.get("type").and_then(Value::as_str) {
                    Some("boolean") => FieldKind::Bool,
                    Some("number") | Some("integer") => FieldKind::Number,
                    Some("array") | Some("object") => FieldKind::Json,
                    _ => FieldKind::Text,
                };
                fields.push(FieldSpec {
                    name: name.clone(),
                    kind,
                    required: required.contains(&name.as_str()),
                    description: property
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
            }
        }
    }
    ToolForm {
        name: tool.name.to_string(),
        namespace: tool.namespace.to_string(),
        title: tool.title.to_string(),
        description: tool.description.to_string(),
        posture: tool.posture.to_string(),
        gate: tool.gate.to_string(),
        fields,
    }
}

/// Every registered tool's form, in registry order
/// (sorted by name, as every face lists them).
pub fn forms() -> Vec<ToolForm> {
    registry::list_tools()
        .iter()
        .map(|tool| form_for(tool))
        .collect()
}

/// The registry's tool names, in registry order.
pub fn registry_names() -> Vec<String> {
    registry::list_tools()
        .iter()
        .map(|tool| tool.name.to_string())
        .collect()
}

/// Diffs a candidate tool-name list against the
/// registry's own list: names the registry does not
/// carry (planted or stale) and names the candidate
/// misses. An empty result is full coverage.
pub fn coverage_problems(candidate: &[String]) -> Vec<String> {
    let registered = registry_names();
    let mut problems = Vec::new();
    for name in candidate {
        if !registered.contains(name) {
            problems.push(format!("'{name}' is not a registered tool"));
        }
    }
    for name in &registered {
        if !candidate.contains(name) {
            problems.push(format!("registered tool '{name}' is missing"));
        }
    }
    problems
}

/// Collects a form's edited values into the argument
/// object the registry expects.
///
/// `values` maps field name to its raw edited text
/// (checkboxes pass "true" / "false"). An empty optional
/// field is omitted, exactly as a hand-written CLI call
/// would omit it; an empty required field, an unparsable
/// number, or malformed JSON text is a named refusal —
/// never a silently defaulted argument.
pub fn collect_args(form: &ToolForm, values: &Map<String, Value>) -> Result<Value, String> {
    let mut args = Map::new();
    for field in &form.fields {
        let raw = values
            .get(&field.name)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if raw.is_empty() {
            if field.required {
                return Err(format!("argument '{}' is required", field.name));
            }
            continue;
        }
        let value = match field.kind {
            FieldKind::Text => Value::String(raw.to_string()),
            FieldKind::Bool => match raw {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                _ => return Err(format!("argument '{}' must be true or false", field.name)),
            },
            FieldKind::Number => {
                if let Ok(int) = raw.parse::<i64>() {
                    Value::from(int)
                } else if let Ok(float) = raw.parse::<f64>() {
                    serde_json::Number::from_f64(float)
                        .map(Value::Number)
                        .ok_or_else(|| {
                            format!("argument '{}' is not a finite number", field.name)
                        })?
                } else {
                    return Err(format!("argument '{}' must be a number", field.name));
                }
            }
            FieldKind::Json => serde_json::from_str::<Value>(raw)
                .map_err(|_| format!("argument '{}' must be valid JSON", field.name))?,
        };
        args.insert(field.name.clone(), value);
    }
    Ok(Value::Object(args))
}

/// Invokes a tool through the one registry — the same
/// call the CLI, MCP, and A2A faces make.
pub fn invoke(name: &str, args: &Value) -> ToolResult {
    registry::call_tool(name, args)
}

/// A call's outcome as one JSON document: the payload
/// when ok, the typed error object when failed (the
/// shape every face reports).
pub fn outcome_json(result: &ToolResult) -> Value {
    if result.is_error {
        result.error_json()
    } else {
        result.payload.clone()
    }
}

/// The bench census as a JSON document (the headless
/// `--dump` face and the gate evidence): registry
/// version, tool count, and every form's fields.
pub fn dump_json() -> Value {
    let forms = forms();
    Value::Object({
        let mut doc = Map::new();
        doc.insert(
            "version".to_string(),
            Value::String(registry::REGISTRY_VERSION.to_string()),
        );
        doc.insert("tools".to_string(), Value::from(forms.len()));
        doc.insert(
            "forms".to_string(),
            Value::Array(
                forms
                    .iter()
                    .map(|form| {
                        let mut entry = Map::new();
                        entry.insert("name".to_string(), Value::String(form.name.clone()));
                        entry.insert(
                            "namespace".to_string(),
                            Value::String(form.namespace.clone()),
                        );
                        entry.insert("posture".to_string(), Value::String(form.posture.clone()));
                        entry.insert(
                            "fields".to_string(),
                            Value::Array(
                                form.fields
                                    .iter()
                                    .map(|field| {
                                        let mut f = Map::new();
                                        f.insert(
                                            "name".to_string(),
                                            Value::String(field.name.clone()),
                                        );
                                        f.insert(
                                            "kind".to_string(),
                                            Value::String(field.kind.label().to_string()),
                                        );
                                        f.insert(
                                            "required".to_string(),
                                            Value::Bool(field.required),
                                        );
                                        Value::Object(f)
                                    })
                                    .collect(),
                            ),
                        );
                        Value::Object(entry)
                    })
                    .collect(),
            ),
        );
        doc
    })
}

slint::include_modules!();

/// One tool row for the bench's list model.
pub fn tool_row(form: &ToolForm) -> ToolRow {
    ToolRow {
        name: form.name.clone().into(),
        namespace: form.namespace.clone().into(),
        title: form.title.clone().into(),
        posture: form.posture.clone().into(),
    }
}

/// One field row for the bench's form model.
pub fn field_row(field: &FieldSpec, value: &str) -> FieldRow {
    FieldRow {
        name: field.name.clone().into(),
        kind: field.kind.label().into(),
        required: field.required,
        description: field.description.clone().into(),
        value: value.into(),
        checked: value == "true",
    }
}

#[cfg(test)]
mod ui_tests {
    //! The hand surface itself, built headlessly: the
    //! window lists every registered tool and honours
    //! the reduced-motion property.
    use super::{ToolbenchWindow, forms, registry_names, tool_row};
    use slint::{ComponentHandle, Model, ModelRc, VecModel};

    #[test]
    fn bench_window_lists_all_registered_tools() {
        i_slint_backend_testing::init_no_event_loop();
        let window = ToolbenchWindow::new().expect("toolbench window builds");
        // The expected count is the registry's own: the
        // bench's contract is to list every registered
        // tool, so the number derives from
        // `registry_names()` at test time rather than a
        // pinned literal (the pinned 57 went stale when
        // T7 landed scene/combat; census of record: Lane A
        // verification, 2026-12-07 — 64 tools).
        let expected = registry_names().len();
        let rows: Vec<_> = forms().iter().map(tool_row).collect();
        assert_eq!(rows.len(), expected);
        window.set_tools(ModelRc::new(VecModel::from(rows)));
        assert_eq!(window.get_tools().row_count() as usize, expected);
        window.set_reduced_motion(true);
        assert!(window.get_reduced_motion());
        let _ = window.as_weak();
    }
}
