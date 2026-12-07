//! The dispatcher: read a spec, verify its carried W-5
//! binding, route it to its leg, and seal the assembly
//! document with the source binding + self-hash.

use serde_json::Value;

use crate::common::{
    AssemblyError, Result, canonical_json, self_hash, sha256_hex, verify_carried_hash,
};
use crate::gates::GateReport;
use crate::{leg2d, leg3d, legflat, legpixel};

/// One completed assembly: the sealed document + its gates.
#[derive(Debug)]
pub struct Assembled {
    /// The `part-assembly/1` document, hash block included.
    pub document: Value,
    /// The dual-gate report.
    pub gates: GateReport,
    /// sha256 of the canonical input spec — the source binding.
    pub source_hash: String,
    /// True when the input carried a `hash_binding` that
    /// recomputed. False means the input carried none (the
    /// record says so; several estate spec shapes predate the
    /// binding).
    pub input_hash_verified: bool,
}

/// Assemble a spec document (already parsed).
pub fn assemble(spec: &Value) -> Result<Assembled> {
    let input_hash_verified = verify_carried_hash(spec)?;
    let source_hash = sha256_hex(canonical_json(spec).as_bytes());
    let format = spec
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| AssemblyError::new("FORMAT_MISMATCH", "spec carries no format field"))?;
    let (mut document, gates) = match format {
        "extraction-to-build-spec/1" => leg3d::assemble(spec)?,
        "cubism-creation-handoff/1" => leg2d::assemble(spec)?,
        "part-spec/1" => {
            let has_pixels = spec
                .get("parts")
                .and_then(Value::as_array)
                .map(|parts| parts.iter().any(|part| part.get("pixels").is_some()))
                .unwrap_or(false);
            if has_pixels {
                legpixel::assemble(spec)?
            } else {
                legflat::assemble(spec)?
            }
        }
        other => {
            return Err(AssemblyError::new(
                "FORMAT_MISMATCH",
                format!(
                    "format {other:?} is not an assembly input (expected \
                     extraction-to-build-spec/1, cubism-creation-handoff/1, or part-spec/1)"
                ),
            ));
        }
    };
    if let Value::Object(map) = &mut document {
        map.insert(
            "source_hash".to_string(),
            Value::String(source_hash.clone()),
        );
    }
    let hash = self_hash(&document);
    if let Value::Object(map) = &mut document {
        map.insert(
            "hash_binding".to_string(),
            serde_json::json!({
                "hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the document minus hash_binding (W-5 style)",
                "spec_hash": hash,
            }),
        );
    }
    Ok(Assembled {
        document,
        gates,
        source_hash,
        input_hash_verified,
    })
}

/// Parse + assemble from raw spec bytes.
pub fn assemble_bytes(bytes: &[u8]) -> Result<Assembled> {
    let spec: Value = serde_json::from_slice(bytes).map_err(|err| {
        AssemblyError::new("FORMAT_MISMATCH", format!("spec is not valid JSON: {err}"))
    })?;
    assemble(&spec)
}
