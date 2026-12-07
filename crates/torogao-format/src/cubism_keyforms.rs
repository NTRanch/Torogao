//! The Cubism keyform-grid assignment companion
//! (Character Capability Build-Out T8, GAP-12).
//!
//! Cubism keyform grids are NOT facestate data. The standards
//! study's facestate mapping declares the non-mapping outright,
//! and the F3 Cubism hand-off packet names the per-parameter
//! keyform-grid assignment as a gap: which parameters a grid
//! runs over, at which keys, and which drawable / deformer
//! binding it drives is Cubism-side structure that no
//! facestate document can carry. This module is that
//! companion shape, `torogao-cubism-keyform-grid/1`: a
//! canonical JSON document, validated in the same loud-error
//! style as the crate's other companions — checks run in
//! specification order, stop at the first failure, and refuse
//! by name. Nothing is repaired, dropped, or clamped.
//!
//! The document is parameter-side. It declares the model's
//! parameter set, one grid per bound parameter (a 1D grid over
//! that parameter's authored keys, naming the parameter
//! binding it drives), one 2D grid per combined-parameter
//! pair (its axes are the members' own 1D key axes — a
//! combined grid that redefines a member's keys is a
//! contradiction and refuses), and the target table: every
//! drawable and deformer with the keyform-binding index it
//! carries and the size of its keyform window. A census block
//! may ride along; every figure in it that the document
//! itself determines is recomputed and refused on mismatch.
//! The moc3 keyform *table sizes* a census may also declare
//! (the warp table is 638 entries in the radium trial) are
//! source figures, carried labelled by kind and never summed
//! into a window total — the F3 correction of record: a table
//! size is not a keyform total.
//!
//! What this document does NOT carry, by design: the
//! per-target axis assignment (which keyform binding combines
//! which parameters on a given drawable) is not published by
//! the estate's moc3 census — the F3 packet names it a gap,
//! and this companion does not improvise it. The binding
//! *indices* are carried so a future reconstruction has the
//! link to hang from.
//!
//! This module is specification + validator only. No Cubism
//! runtime, importer, or player lives here.

use std::fmt;

use serde_json::Value;

use crate::jsonfmt::to_d_json;
use crate::limits::{
    COMPANION_NAME_BYTES_MAX, INPUT_BYTES_MAX, KEYFORM_BINDING_INDEX_MAX, KEYFORM_GRIDS_MAX,
    KEYFORM_KEYS_PER_AXIS_MAX, KEYFORM_PARAMETERS_MAX, KEYFORM_TARGETS_MAX,
};

/// Format stamp of the keyform-grid assignment companion.
pub const KEYFORM_GRID_FORMAT: &str = "torogao-cubism-keyform-grid/1";

/// The closed target-kind vocabulary, in the document's
/// canonical sort order: deformers (rotation before warp)
/// before drawables.
pub const TARGET_KINDS: [&str; 3] = ["deformer_rotation", "deformer_warp", "drawable"];

/// A typed refusal from the keyform-grid validator: a stable
/// `TG-KEYGRID-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyformError {
    code: &'static str,
    message: String,
}

impl KeyformError {
    fn new(code: &'static str, message: impl Into<String>) -> KeyformError {
        KeyformError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for KeyformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for KeyformError {}

/// The result type every keyform-grid operation returns.
pub type KeyformResult<T> = Result<T, KeyformError>;

/// The canonical byte form of a keyform-grid document: the
/// estate canonical JSON writer, so the document is
/// byte-identical on every target and round-trips through
/// parse + re-serialise.
pub fn canonical_bytes(doc: &Value) -> String {
    to_d_json(doc)
}

fn parse_document(bytes: &[u8]) -> KeyformResult<Value> {
    if bytes.len() > INPUT_BYTES_MAX {
        return Err(KeyformError::new(
            "TG-KEYGRID-TOO-LARGE",
            format!(
                "keyform-grid document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    serde_json::from_slice(bytes).map_err(|error| {
        KeyformError::new(
            "TG-KEYGRID-NOT-JSON",
            format!("keyform-grid document is not JSON: {error}"),
        )
    })
}

fn root_object(doc: &Value) -> KeyformResult<&serde_json::Map<String, Value>> {
    doc.as_object().ok_or_else(|| {
        KeyformError::new(
            "TG-KEYGRID-NOT-OBJECT",
            "the keyform-grid root is not an object",
        )
    })
}

fn item_object<'a>(
    item: &'a Value,
    context: &str,
) -> KeyformResult<&'a serde_json::Map<String, Value>> {
    item.as_object().ok_or_else(|| {
        KeyformError::new(
            "TG-KEYGRID-WRONG-TYPE",
            format!("{context} is not an object"),
        )
    })
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> KeyformResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) => {
            if text.is_empty() {
                Err(KeyformError::new(
                    "TG-KEYGRID-MISSING-FIELD",
                    format!("{context} {field} is empty"),
                ))
            } else if text.len() > COMPANION_NAME_BYTES_MAX {
                Err(KeyformError::new(
                    "TG-KEYGRID-FIELD-TOO-LONG",
                    format!(
                        "{context} {field} is {} bytes, over the {COMPANION_NAME_BYTES_MAX} limit",
                        text.len()
                    ),
                ))
            } else {
                Ok(text.clone())
            }
        }
        Some(_) => Err(KeyformError::new(
            "TG-KEYGRID-WRONG-TYPE",
            format!("{context} {field} is not a string"),
        )),
        None => Err(KeyformError::new(
            "TG-KEYGRID-MISSING-FIELD",
            format!("{context} is missing required field {field}"),
        )),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> KeyformResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(KeyformError::new(
            "TG-KEYGRID-WRONG-TYPE",
            format!("{field} is not an array"),
        )),
        None => Err(KeyformError::new(
            "TG-KEYGRID-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_number(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> KeyformResult<f64> {
    match parent.get(field) {
        Some(value) => match value.as_f64() {
            Some(number) if number.is_finite() => Ok(number),
            _ => Err(KeyformError::new(
                "TG-KEYGRID-NUMBER",
                format!("{context} {field} is not a finite number"),
            )),
        },
        None => Err(KeyformError::new(
            "TG-KEYGRID-MISSING-FIELD",
            format!("{context} is missing required field {field}"),
        )),
    }
}

fn required_count(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> KeyformResult<u64> {
    match parent.get(field) {
        Some(value) => value.as_u64().ok_or_else(|| {
            KeyformError::new(
                "TG-KEYGRID-NUMBER",
                format!("{context} {field} is not a non-negative integer"),
            )
        }),
        None => Err(KeyformError::new(
            "TG-KEYGRID-MISSING-FIELD",
            format!("{context} is missing required field {field}"),
        )),
    }
}

/// One declared parameter, as validation established it.
struct Parameter {
    id: String,
    min: f64,
    max: f64,
}

/// What a successful keyform-grid validation established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyformGridReport {
    /// The document's name.
    pub name: String,
    /// How many parameters the document declares.
    pub parameters: usize,
    /// Parameter ids carrying a 1D grid (bound parameters),
    /// in document order.
    pub bound_parameters: Vec<String>,
    /// How many grids the document declares (1D + 2D).
    pub grids: usize,
    /// How many grids are two-dimensional (combined pairs).
    pub two_dimensional: usize,
    /// Total keyforms over the grids (sum of grid
    /// `keyform_count`).
    pub grid_keyforms: usize,
    /// How many targets the target table carries.
    pub targets: usize,
    /// Total keyform windows over the targets (sum of target
    /// `keyform_count`) — the window sum, never a moc3 table
    /// size.
    pub target_keyforms: usize,
}

/// Validates a keyform-grid assignment document from its
/// bytes.
pub fn validate_keyform_grid(bytes: &[u8]) -> KeyformResult<KeyformGridReport> {
    let doc = parse_document(bytes)?;
    validate_keyform_grid_document(&doc)
}

/// Validates an already-parsed keyform-grid document.
///
/// Shape (FORMATS.md, `torogao-cubism-keyform-grid/1`):
/// `parameters` declares the model's parameter set in
/// canonical (id-sorted) order; `grids` carries one 1D grid
/// per bound parameter and one 2D grid per combined pair, in
/// canonical order; `targets` carries every drawable and
/// deformer with its keyform-binding index and keyform
/// window size, in canonical order; an optional `census`
/// block's self-determined figures are recomputed. A grid
/// naming a parameter the document does not declare is
/// refused by name; a `keyform_count` that disagrees with
/// the grid it declares is refused by name.
pub fn validate_keyform_grid_document(doc: &Value) -> KeyformResult<KeyformGridReport> {
    let root = root_object(doc)?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == KEYFORM_GRID_FORMAT => {}
        Some(token) => {
            return Err(KeyformError::new(
                "TG-KEYGRID-FORMAT",
                format!("format stamp is {token:?}, not {KEYFORM_GRID_FORMAT:?}"),
            ));
        }
        None => {
            return Err(KeyformError::new(
                "TG-KEYGRID-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }
    let name = required_string(root, "name", "keyform-grid document")?;

    // ---- parameters: the declared set, canonically ordered ----
    let parameters_raw = required_array(root, "parameters")?;
    if parameters_raw.is_empty() {
        return Err(KeyformError::new(
            "TG-KEYGRID-PARAMETERS-EMPTY",
            "the document declares no parameters; a keyform grid runs over at least one",
        ));
    }
    if parameters_raw.len() > KEYFORM_PARAMETERS_MAX {
        return Err(KeyformError::new(
            "TG-KEYGRID-TOO-MANY-PARAMETERS",
            format!(
                "{} parameters, over the {KEYFORM_PARAMETERS_MAX} limit",
                parameters_raw.len()
            ),
        ));
    }
    let mut parameters: Vec<Parameter> = Vec::with_capacity(parameters_raw.len());
    for (index, item) in parameters_raw.iter().enumerate() {
        let context = format!("parameter {index}");
        let item = item_object(item, &context)?;
        let id = required_string(item, "id", &context)?;
        if let Some(previous) = parameters.last() {
            if previous.id == id {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DUP-PARAMETER",
                    format!("parameter {id:?} is declared twice"),
                ));
            }
            if previous.id > id {
                return Err(KeyformError::new(
                    "TG-KEYGRID-PARAMETER-ORDER",
                    format!(
                        "parameter {id:?} follows {:?}; parameters are in canonical id order",
                        previous.id
                    ),
                ));
            }
        }
        let min = required_number(item, "min", &context)?;
        let max = required_number(item, "max", &context)?;
        if min.partial_cmp(&max) != Some(std::cmp::Ordering::Less) {
            return Err(KeyformError::new(
                "TG-KEYGRID-PARAMETER-RANGE",
                format!("parameter {id:?} has min {min} not below max {max}"),
            ));
        }
        let default = required_number(item, "default", &context)?;
        if default < min || default > max {
            return Err(KeyformError::new(
                "TG-KEYGRID-PARAMETER-DEFAULT",
                format!("parameter {id:?} default {default} is outside [{min}, {max}]"),
            ));
        }
        parameters.push(Parameter { id, min, max });
    }
    let parameter_by_id = |id: &str| parameters.iter().find(|p| p.id == id);

    // ---- grids, first pass: the 1D grids define the axes ----
    let grids_raw = required_array(root, "grids")?;
    if grids_raw.is_empty() {
        return Err(KeyformError::new(
            "TG-KEYGRID-GRIDS-EMPTY",
            "the document declares no grids; an assignment has at least one",
        ));
    }
    if grids_raw.len() > KEYFORM_GRIDS_MAX {
        return Err(KeyformError::new(
            "TG-KEYGRID-TOO-MANY-GRIDS",
            format!(
                "{} grids, over the {KEYFORM_GRIDS_MAX} limit",
                grids_raw.len()
            ),
        ));
    }
    // (parameter id, keys) for every 1D grid, in document order.
    let mut axes: Vec<(String, Vec<f64>)> = Vec::new();
    let mut binding_indices: Vec<u64> = Vec::new();
    let mut grid_keyforms = 0usize;
    let mut sort_keys: Vec<String> = Vec::with_capacity(grids_raw.len());
    for (index, item) in grids_raw.iter().enumerate() {
        let context = format!("grid {index}");
        let item = item_object(item, &context)?;
        let dimensions = required_count(item, "dimensions", &context)?;
        if dimensions != 1 && dimensions != 2 {
            return Err(KeyformError::new(
                "TG-KEYGRID-DIMENSIONS",
                format!("{context} declares dimensions {dimensions}; a keyform grid is 1D or 2D"),
            ));
        }
        if dimensions == 1 {
            let parameter = required_string(item, "parameter", &context)?;
            let declared = parameter_by_id(&parameter).ok_or_else(|| {
                KeyformError::new(
                    "TG-KEYGRID-UNKNOWN-PARAMETER",
                    format!("{context} assigns a grid to parameter {parameter:?}, which the document does not declare"),
                )
            })?;
            if axes.iter().any(|(id, _)| id == &parameter) {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DUP-GRID",
                    format!("parameter {parameter:?} carries two 1D grids"),
                ));
            }
            let keys = read_keys(item, "keys", &context, declared)?;
            let count = required_count(item, "keyform_count", &context)?;
            if count != keys.len() as u64 {
                return Err(KeyformError::new(
                    "TG-KEYGRID-KEYFORM-COUNT",
                    format!(
                        "grid for parameter {parameter:?} declares keyform_count {count} but its axis carries {} keys",
                        keys.len()
                    ),
                ));
            }
            let binding = required_count(item, "binding_index", &context)?;
            if binding > KEYFORM_BINDING_INDEX_MAX {
                return Err(KeyformError::new(
                    "TG-KEYGRID-BINDING-INDEX",
                    format!(
                        "grid for parameter {parameter:?} names binding_index {binding}, over the {KEYFORM_BINDING_INDEX_MAX} limit"
                    ),
                ));
            }
            if binding_indices.contains(&binding) {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DUP-BINDING",
                    format!("binding_index {binding} is driven by two grids"),
                ));
            }
            binding_indices.push(binding);
            grid_keyforms += keys.len();
            sort_keys.push(parameter.clone());
            axes.push((parameter, keys));
        } else {
            // 2D grids are cross-checked in the second pass,
            // once every 1D axis is known; here only the sort
            // key and the declared shape are read.
            let pair = required_array(item, "parameters")?;
            if pair.len() != 2 {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DIMENSIONS",
                    format!(
                        "{context} is 2D but names {} parameters, not two",
                        pair.len()
                    ),
                ));
            }
            let mut ids = Vec::with_capacity(2);
            for member in pair {
                let member = member.as_str().ok_or_else(|| {
                    KeyformError::new(
                        "TG-KEYGRID-WRONG-TYPE",
                        format!("{context} parameters carries a non-string entry"),
                    )
                })?;
                ids.push(member.to_string());
            }
            sort_keys.push(ids.join("+"));
        }
        if let Some(previous) = sort_keys.iter().nth_back(1) {
            if previous >= sort_keys.last().expect("just pushed") {
                return Err(KeyformError::new(
                    "TG-KEYGRID-GRID-ORDER",
                    format!(
                        "grid {:?} follows {:?}; grids are in canonical order",
                        sort_keys.last().expect("just pushed"),
                        previous
                    ),
                ));
            }
        }
    }

    // ---- grids, second pass: the 2D combined grids ----
    let mut two_dimensional = 0usize;
    let mut combined_members: Vec<String> = Vec::new();
    for (index, item) in grids_raw.iter().enumerate() {
        let context = format!("grid {index}");
        let item = item_object(item, &context)?;
        if required_count(item, "dimensions", &context)? != 2 {
            continue;
        }
        two_dimensional += 1;
        match item.get("combined") {
            Some(Value::Bool(true)) => {}
            _ => {
                return Err(KeyformError::new(
                    "TG-KEYGRID-COMBINED",
                    format!(
                        "{context} is 2D but does not declare combined: true; a 2D keyform grid is a combined-parameter grid"
                    ),
                ));
            }
        }
        let pair = required_array(item, "parameters")?;
        let mut ids = Vec::with_capacity(2);
        for member in pair {
            ids.push(
                member
                    .as_str()
                    .expect("validated as strings in pass one")
                    .to_string(),
            );
        }
        if ids[0] == ids[1] {
            return Err(KeyformError::new(
                "TG-KEYGRID-COMBINED",
                format!("{context} combines parameter {:?} with itself", ids[0]),
            ));
        }
        for id in &ids {
            if parameter_by_id(id).is_none() {
                return Err(KeyformError::new(
                    "TG-KEYGRID-UNKNOWN-PARAMETER",
                    format!(
                        "{context} assigns a grid to parameter {id:?}, which the document does not declare"
                    ),
                ));
            }
            if combined_members.contains(id) {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DUP-COMBINED",
                    format!("parameter {id:?} is combined in two 2D grids"),
                ));
            }
            combined_members.push(id.clone());
        }
        let axes_raw = required_array(item, "axes")?;
        if axes_raw.len() != 2 {
            return Err(KeyformError::new(
                "TG-KEYGRID-DIMENSIONS",
                format!(
                    "{context} is 2D but carries {} axes, not two",
                    axes_raw.len()
                ),
            ));
        }
        let mut product = 1u64;
        for (axis_index, axis) in axes_raw.iter().enumerate() {
            let axis = item_object(axis, &format!("{context} axis {axis_index}"))?;
            let axis_parameter =
                required_string(axis, "parameter", &format!("{context} axis {axis_index}"))?;
            if axis_parameter != ids[axis_index] {
                return Err(KeyformError::new(
                    "TG-KEYGRID-AXIS-MISMATCH",
                    format!(
                        "{context} axis {axis_index} is parameter {axis_parameter:?} but the grid's parameters[{axis_index}] is {:?}",
                        ids[axis_index]
                    ),
                ));
            }
            let declared = parameter_by_id(&axis_parameter).expect("checked above");
            let keys = read_keys(
                axis,
                "keys",
                &format!("{context} axis {axis_index}"),
                declared,
            )?;
            let own = axes
                .iter()
                .find(|(id, _)| id == &axis_parameter)
                .map(|(_, keys)| keys)
                .ok_or_else(|| {
                    KeyformError::new(
                        "TG-KEYGRID-AXIS-MISMATCH",
                        format!(
                            "{context} combines parameter {axis_parameter:?}, which carries no 1D grid; a combined grid's axes are its members' own key axes"
                        ),
                    )
                })?;
            if keys != *own {
                return Err(KeyformError::new(
                    "TG-KEYGRID-AXIS-MISMATCH",
                    format!(
                        "{context} redefines the keys of parameter {axis_parameter:?}; a combined grid's axis is the parameter's own 1D key axis"
                    ),
                ));
            }
            product *= keys.len() as u64;
        }
        let count = required_count(item, "keyform_count", &context)?;
        if count != product {
            return Err(KeyformError::new(
                "TG-KEYGRID-KEYFORM-COUNT",
                format!(
                    "grid for parameters {:?} declares keyform_count {count} but its axes carry {product} keyforms",
                    ids.join("+")
                ),
            ));
        }
        grid_keyforms += count as usize;
    }

    // ---- targets: every drawable / deformer and its window ----
    let targets_raw = required_array(root, "targets")?;
    if targets_raw.is_empty() {
        return Err(KeyformError::new(
            "TG-KEYGRID-TARGETS-EMPTY",
            "the document declares no targets; a grid assignment drives at least one",
        ));
    }
    if targets_raw.len() > KEYFORM_TARGETS_MAX {
        return Err(KeyformError::new(
            "TG-KEYGRID-TOO-MANY-TARGETS",
            format!(
                "{} targets, over the {KEYFORM_TARGETS_MAX} limit",
                targets_raw.len()
            ),
        ));
    }
    let mut target_keyforms = 0usize;
    let mut window_sums = [0u64; 3]; // rotation, warp, drawable
    let mut previous_target: Option<(String, String)> = None;
    for (index, item) in targets_raw.iter().enumerate() {
        let context = format!("target {index}");
        let item = item_object(item, &context)?;
        let kind = required_string(item, "kind", &context)?;
        let kind_index = TARGET_KINDS
            .iter()
            .position(|known| *known == kind)
            .ok_or_else(|| {
                KeyformError::new(
                    "TG-KEYGRID-TARGET-KIND",
                    format!(
                        "{context} kind {kind:?} is not one of {}",
                        TARGET_KINDS.join(", ")
                    ),
                )
            })?;
        let id = required_string(item, "id", &context)?;
        let current = (kind.clone(), id.clone());
        if let Some(previous) = &previous_target {
            if *previous == current {
                return Err(KeyformError::new(
                    "TG-KEYGRID-DUP-TARGET",
                    format!("target {kind} {id:?} is declared twice"),
                ));
            }
            if *previous > current {
                return Err(KeyformError::new(
                    "TG-KEYGRID-TARGET-ORDER",
                    format!(
                        "target {kind} {id:?} follows {} {:?}; targets are in canonical (kind, id) order",
                        previous.0, previous.1
                    ),
                ));
            }
        }
        previous_target = Some(current);
        let binding = required_count(item, "keyform_binding_index", &context)?;
        if binding > KEYFORM_BINDING_INDEX_MAX {
            return Err(KeyformError::new(
                "TG-KEYGRID-BINDING-INDEX",
                format!(
                    "target {kind} {id:?} names keyform_binding_index {binding}, over the {KEYFORM_BINDING_INDEX_MAX} limit"
                ),
            ));
        }
        let count = required_count(item, "keyform_count", &context)?;
        if count == 0 {
            return Err(KeyformError::new(
                "TG-KEYGRID-TARGET-KEYFORMS",
                format!("target {kind} {id:?} declares a keyform window of zero"),
            ));
        }
        window_sums[kind_index] += count;
        target_keyforms += count as usize;
    }

    // ---- census: self-determined figures are recomputed ----
    if let Some(census) = root.get("census") {
        let census = item_object(census, "census")?;
        let check = |field: &str, computed: u64| -> KeyformResult<()> {
            let declared = required_count(census, field, "census")?;
            if declared != computed {
                return Err(KeyformError::new(
                    "TG-KEYGRID-CENSUS",
                    format!(
                        "census {field} declares {declared} but the document carries {computed}"
                    ),
                ));
            }
            Ok(())
        };
        check("parameters", parameters.len() as u64)?;
        check("parameter_bindings", axes.len() as u64)?;
        check(
            "parameter_binding_keys",
            axes.iter().map(|(_, keys)| keys.len() as u64).sum(),
        )?;
        check("targets", targets_raw.len() as u64)?;
        // The moc3 keyform table sizes are declared source
        // figures: carried, labelled by kind, never recomputed
        // and never summed. They must at least be positive.
        for field in [
            "part_keyform_table",
            "warp_keyform_table",
            "rotation_keyform_table",
            "art_mesh_keyform_table",
        ] {
            if census.contains_key(field) {
                let value = required_count(census, field, "census")?;
                if value == 0 {
                    return Err(KeyformError::new(
                        "TG-KEYGRID-CENSUS",
                        format!("census {field} declares zero; a keyform table is not empty"),
                    ));
                }
            }
        }
        if let Some(sums) = census.get("window_sums") {
            let sums = item_object(sums, "census window_sums")?;
            for (field, computed) in [
                ("rotation", window_sums[0]),
                ("warp", window_sums[1]),
                ("art_mesh", window_sums[2]),
            ] {
                let declared = required_count(sums, field, "census window_sums")?;
                if declared != computed {
                    return Err(KeyformError::new(
                        "TG-KEYGRID-CENSUS-WINDOWS",
                        format!(
                            "census window_sums {field} declares {declared} but the target windows sum to {computed}; a window sum is not a moc3 table size"
                        ),
                    ));
                }
            }
        }
    }

    Ok(KeyformGridReport {
        name,
        parameters: parameters.len(),
        bound_parameters: axes.iter().map(|(id, _)| id.clone()).collect(),
        grids: grids_raw.len(),
        two_dimensional,
        grid_keyforms,
        targets: targets_raw.len(),
        target_keyforms,
    })
}

/// Reads one axis's key list: at least two keys, strictly
/// increasing, every key inside the parameter's declared
/// range. A key outside the range is refused by name — a
/// keyform authored past the parameter's own contract is an
/// authoring error, not a clamp candidate.
fn read_keys(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
    parameter: &Parameter,
) -> KeyformResult<Vec<f64>> {
    let raw = required_array(parent, field)?;
    if raw.len() < 2 || raw.len() > KEYFORM_KEYS_PER_AXIS_MAX {
        return Err(KeyformError::new(
            "TG-KEYGRID-AXIS-KEYS",
            format!(
                "{context} axis for parameter {:?} carries {} keys; a grid axis carries 2..={KEYFORM_KEYS_PER_AXIS_MAX}",
                parameter.id,
                raw.len()
            ),
        ));
    }
    let mut keys = Vec::with_capacity(raw.len());
    for value in raw {
        let key = value
            .as_f64()
            .filter(|number| number.is_finite())
            .ok_or_else(|| {
                KeyformError::new(
                    "TG-KEYGRID-NUMBER",
                    format!(
                        "{context} axis for parameter {:?} carries a non-finite key",
                        parameter.id
                    ),
                )
            })?;
        if key < parameter.min || key > parameter.max {
            return Err(KeyformError::new(
                "TG-KEYGRID-KEY-RANGE",
                format!(
                    "{context} key {key} for parameter {:?} is outside its declared range [{}, {}]",
                    parameter.id, parameter.min, parameter.max
                ),
            ));
        }
        if let Some(previous) = keys.last() {
            if key <= *previous {
                return Err(KeyformError::new(
                    "TG-KEYGRID-AXIS-KEYS",
                    format!(
                        "{context} axis for parameter {:?} has key {key} not above the previous key {previous}; keys are strictly increasing",
                        parameter.id
                    ),
                ));
            }
        }
        keys.push(key);
    }
    Ok(keys)
}
