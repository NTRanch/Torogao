//! The dispatcher: read a spec, verify its carried W-5
//! binding, route it to its leg, and seal the assembly
//! document with the source binding + self-hash.
//!
//! Skinning (GAP-01): a `part-spec/1` spec may declare a
//! `part-spec-skinning/1` block. The dispatcher DISPOSE-
//! checks every such block — it is carried into the assembly
//! document BY NAME (verbatim, with its validated per-part
//! M-6 classes) with a `SKINNING_DISPOSE` gate row per part,
//! or the spec is refused BY NAME. A silent drop is a gate
//! failure by construction: there is no code path that reads
//! a skinning block and produces an assembly without it. A
//! skinning block on any other format is refused
//! `EXTENSION_NOT_CARRIED` — this builder does not carry it,
//! and says so, rather than dropping it.

use serde_json::{Value, json};

use torogao_format::part_spec_skinning::{
    SKINNING_EXTENSION, Stratum, WeightsMode, validate_skinning,
};

use crate::common::{
    AssemblyError, Result, canonical_json, self_hash, sha256_hex, verify_carried_hash,
};
use crate::gates::{GateReport, GateRow};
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

    // DISPOSE, first half: a declared skinning block is
    // either carried (part-spec/1, below) or refused by
    // name. It is never ignored.
    let skinning_summary = if spec.get("skinning").is_some() {
        if format != "part-spec/1" {
            return Err(AssemblyError::new(
                "EXTENSION_NOT_CARRIED",
                format!(
                    "spec declares a {SKINNING_EXTENSION} skinning block but its format \
                     is {format:?} — this builder carries skinning only on part-spec/1 \
                     and refuses rather than silently dropping the block"
                ),
            ));
        }
        validate_skinning(spec).map_err(|err| AssemblyError::new(err.name, err.detail))?
    } else {
        None
    };

    let (mut document, mut gates) = match format {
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

    // DISPOSE, second half: carry the validated block into
    // the assembly document BY NAME — verbatim under
    // `declared`, with the per-part M-6 summaries beside it —
    // and name it in the gate report, one row per part.
    if let Some(summary) = &skinning_summary {
        let parts_json: Vec<Value> = summary
            .parts
            .iter()
            .map(|part| {
                json!({
                    "part_id": part.part_id,
                    "chain": part.chain,
                    "texture_page": part.texture_page,
                    "weights_mode": match part.weights_mode {
                        WeightsMode::Inline => "inline",
                        WeightsMode::Reference => "reference",
                    },
                    "weights_ref": part.weights_ref,
                    "vertex_count": part.vertex_count,
                    "max_influences": part.max_influences,
                    "weight_class": part.computed_class.as_ref().map(|class| {
                        json!({
                            "histogram_class": class.histogram_class,
                            "entropy_norm": class.entropy_norm,
                            "entropy_band": class.entropy_band,
                        })
                    }),
                    "declared_histogram_class": part.declared_histogram_class,
                    "declared_class_verified": part.declared_class_verified,
                })
            })
            .collect();
        if let Value::Object(map) = &mut document {
            map.insert(
                "skinning".to_string(),
                json!({
                    "extension": SKINNING_EXTENSION,
                    "stratum": summary.stratum.as_str(),
                    "stratum_declared": summary.stratum_declared,
                    "influence_ceiling": summary.stratum.influence_ceiling(),
                    "bone_count": summary.bone_count,
                    "texture_page_count": summary.texture_page_count,
                    "total_vertices": summary.total_vertices,
                    "parts": parts_json,
                    "declared": spec.get("skinning").cloned().unwrap_or(Value::Null),
                }),
            );
        }
        for part in &summary.parts {
            let weights_detail = match part.weights_mode {
                WeightsMode::Inline => {
                    let class = part
                        .computed_class
                        .as_ref()
                        .expect("inline weights always compute a class");
                    format!(
                        "{} vertices inline, M-6 class {} (normalised entropy {:.4}, \
                         band {})",
                        part.vertex_count,
                        class.histogram_class,
                        class.entropy_norm,
                        class.entropy_band
                    )
                }
                WeightsMode::Reference => format!(
                    "weights by reference {:?}, declared M-6 class {}",
                    part.weights_ref.as_deref().unwrap_or(""),
                    part.declared_histogram_class.as_deref().unwrap_or("")
                ),
            };
            let detail = match &part.class_mismatch {
                Some(mismatch) => format!(
                    "{SKINNING_EXTENSION} carried by name for this part, but its \
                     declared class does not verify: {mismatch}"
                ),
                None => format!(
                    "{SKINNING_EXTENSION} carried into the assembly by name: chain {}, \
                     texture page {}, {weights_detail}; declared class verified",
                    part.chain.join(" -> "),
                    part.texture_page
                        .map(|page| page.to_string())
                        .unwrap_or_else(|| "none".to_string()),
                ),
            };
            gates.rows.push(GateRow::part(
                "SKINNING_DISPOSE",
                &part.part_id,
                part.declared_class_verified,
                detail,
            ));
        }
        let max_influences = summary
            .parts
            .iter()
            .map(|part| part.max_influences)
            .max()
            .unwrap_or(0);
        gates.rows.push(GateRow::whole(
            "SKINNING_STRATUM_RULE",
            true,
            match summary.stratum {
                Stratum::ThreeD => format!(
                    "stratum \"3d\"{}: the hard 4-influence ceiling (S-A5) held — \
                     max {} influences over {} parts / {} vertices",
                    if summary.stratum_declared {
                        " declared"
                    } else {
                        " derived from the medium class"
                    },
                    max_influences,
                    summary.parts.len(),
                    summary.total_vertices
                ),
                Stratum::TwoD => format!(
                    "stratum \"2d\"{}: influence count uncapped BY DESIGN (S-A5) — \
                     the 3D ceiling was not applied; max {} influences over {} \
                     parts / {} vertices",
                    if summary.stratum_declared {
                        " declared"
                    } else {
                        " derived from the medium class"
                    },
                    max_influences,
                    summary.parts.len(),
                    summary.total_vertices
                ),
            },
        ));
    }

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
