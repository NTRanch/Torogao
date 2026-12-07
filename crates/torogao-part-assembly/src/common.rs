//! Shared machinery: canonical JSON, W-5-style hashing, and
//! the builder's named refusal type.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// A named refusal: the spec is not assemblable and the
/// builder says why, by name. Refusals are not gate failures —
/// a gate failure is a verdict on a well-formed spec; a
/// refusal means the input could not be read as the format it
/// claims to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyError {
    /// Machine-readable refusal name (e.g. `FORMAT_MISMATCH`).
    pub name: &'static str,
    /// What, exactly, refused.
    pub detail: String,
}

impl AssemblyError {
    pub fn new(name: &'static str, detail: impl Into<String>) -> Self {
        AssemblyError {
            name,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for AssemblyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.detail)
    }
}

impl std::error::Error for AssemblyError {}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, AssemblyError>;

/// `value` rebuilt with every object's keys in sorted order,
/// recursively — the estate canonical-JSON shape (the same
/// construction `torogao-meshfit`'s GLB writer uses), so
/// serialisation emits sorted keys regardless of the map
/// backing serde_json was compiled with.
pub fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: Map<String, Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(key, val)| (key.clone(), sort_keys(val)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

/// Canonical JSON text: sorted keys, compact separators,
/// UTF-8 — the byte shape C6's hash binding is defined over.
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&sort_keys(value)).expect("serialising a serde_json::Value cannot fail")
}

/// sha256 hex of a byte string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The W-5-style self-hash of a document: sha256 of the
/// canonical JSON of the document minus its `hash_binding`
/// block. This is C6's binding, recomputed identically.
pub fn self_hash(document: &Value) -> String {
    let mut body = document.clone();
    if let Value::Object(map) = &mut body {
        map.remove("hash_binding");
    }
    sha256_hex(canonical_json(&body).as_bytes())
}

/// Verify a document's carried `hash_binding.spec_hash`, when
/// it carries one. Returns the refusal to raise when the hash
/// does not recompute; documents without a binding are
/// accepted and the caller records that no binding was
/// carried.
pub fn verify_carried_hash(document: &Value) -> Result<bool> {
    let claimed = document
        .get("hash_binding")
        .and_then(|binding| binding.get("spec_hash"))
        .and_then(Value::as_str);
    match claimed {
        None => Ok(false),
        Some(claimed) => {
            let actual = self_hash(document);
            if actual == claimed {
                Ok(true)
            } else {
                Err(AssemblyError::new(
                    "HASH_MISMATCH",
                    format!(
                        "spec_hash does not recompute (W-5 binding): claimed {claimed}, \
                         recomputed {actual}"
                    ),
                ))
            }
        }
    }
}

/// Read a required field of an object, refusing by name when
/// it is absent or of an unexpected kind.
pub fn req<'a>(obj: &'a Value, field: &str, what: &str) -> Result<&'a Value> {
    obj.get(field).ok_or_else(|| {
        AssemblyError::new("MISSING_FIELD", format!("{what} carries no {field} field"))
    })
}

/// Read a required string field.
pub fn req_str(obj: &Value, field: &str, what: &str) -> Result<String> {
    req(obj, field, what)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AssemblyError::new("FIELD_TYPE", format!("{what}.{field} is not a string")))
}

/// Read a required integer field.
pub fn req_i64(obj: &Value, field: &str, what: &str) -> Result<i64> {
    req(obj, field, what)?.as_i64().ok_or_else(|| {
        AssemblyError::new("FIELD_TYPE", format!("{what}.{field} is not an integer"))
    })
}

/// Read a required array field.
pub fn req_arr<'a>(obj: &'a Value, field: &str, what: &str) -> Result<&'a Vec<Value>> {
    req(obj, field, what)?
        .as_array()
        .ok_or_else(|| AssemblyError::new("FIELD_TYPE", format!("{what}.{field} is not an array")))
}
