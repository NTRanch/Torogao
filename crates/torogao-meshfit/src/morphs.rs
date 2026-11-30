//! S4 — morph & corrective carry-over.
//!
//! The canonical expression set is re-derived on the conformed
//! geometry as shape keys (glTF morph targets), through the same
//! hash-bound correspondence as the weights. The contract is
//! Wrap W-10 — blend, don't swap: carry-over produces deltas on
//! the conformed mesh; it never replaces the mesh. Machine
//! results land in the Basis layer; hand corrections belong in
//! a named Correction layer (W-8), which is the Blender stage's
//! business — this module produces Basis keys and records them.

use serde::Serialize;

use crate::error::{MeshfitError, Result};
use crate::geom::PrimitiveData;
use crate::hash::geometry_hash;
use crate::transfer::Correspondence;

/// The canonical expression set, in canonical order: the lumen
/// emotion templates (10 portrait emotions + neutral basis) plus
/// the sheet/viseme set, as carried by the canonical base's face
/// primitive (28 morph targets, measured from the base GLB).
pub const CANONICAL_EXPRESSIONS: &[&str] = &[
    "aa",
    "alarmed",
    "angry",
    "annoyed",
    "blink",
    "blinkLeft",
    "blinkRight",
    "blush",
    "celebrate",
    "determined",
    "ee",
    "embarrassed",
    "fun",
    "happy",
    "ih",
    "lookDown",
    "lookLeft",
    "lookRight",
    "lookUp",
    "neutral",
    "oh",
    "ou",
    "pout",
    "sad",
    "smug",
    "surprised",
    "wink",
    "worried",
];

/// One carried morph, in memory.
#[derive(Debug, Clone)]
pub struct CarriedMorph {
    /// Canonical expression name.
    pub name: String,
    /// POSITION deltas on the target part, parallel to its
    /// vertices.
    pub deltas: Vec<[f32; 3]>,
}

/// The manifest record of one carried morph.
#[derive(Debug, Clone, Serialize)]
pub struct MorphRecord {
    /// Canonical expression name.
    pub name: String,
    /// Shape-key layer: machine results are "basis"; hand work
    /// lands in a named correction layer and is recorded under
    /// that name by the stage that makes it.
    pub layer: &'static str,
    /// Vertex count the deltas cover.
    pub vertex_count: usize,
    /// Hash of the delta array (positions-only geometry hash).
    pub delta_hash: String,
}

/// Carry the canonical expression set from the base part onto
/// the target part through the correspondence.
///
/// Refuses when the base part lacks any canonical expression —
/// a partial face set is a named failure, not a smaller export —
/// and when a base morph's delta count disagrees with its
/// vertex count.
pub fn carry_morphs(
    base: &PrimitiveData,
    correspondence: &Correspondence,
) -> Result<(Vec<CarriedMorph>, Vec<MorphRecord>)> {
    carry_morphs_for_set(base, correspondence, CANONICAL_EXPRESSIONS)
}

/// Carry a named morph set — the destination character's own
/// census, from a [`crate::targetset::TargetSet`] — from the
/// base part onto the target part through the correspondence.
/// Same refusal law as [`carry_morphs`], against the set's
/// names: a base part missing any expected name refuses by
/// name. This is the Phase 2 form: Lana's 44 body morphs are
/// carried as themselves, never mapped onto the canonical 28.
pub fn carry_morphs_for_set(
    base: &PrimitiveData,
    correspondence: &Correspondence,
    expected_names: &[&str],
) -> Result<(Vec<CarriedMorph>, Vec<MorphRecord>)> {
    let mut missing: Vec<&str> = Vec::new();
    let mut carried = Vec::with_capacity(expected_names.len());
    let mut records = Vec::with_capacity(expected_names.len());
    for name in expected_names {
        let Some(slot) = base
            .morph_names
            .iter()
            .position(|candidate| candidate == name)
        else {
            missing.push(name);
            continue;
        };
        let deltas = &base.morph_positions[slot];
        if deltas.len() != base.positions.len() {
            return Err(MeshfitError::GlbStructure {
                detail: format!(
                    "base morph {name} has {} deltas for {} vertices",
                    deltas.len(),
                    base.positions.len()
                ),
            });
        }
        let target_deltas: Vec<[f32; 3]> = correspondence
            .nearest_base_vertex
            .iter()
            .map(|nearest| deltas[*nearest as usize])
            .collect();
        records.push(MorphRecord {
            name: name.to_string(),
            layer: "basis",
            vertex_count: target_deltas.len(),
            delta_hash: geometry_hash(&target_deltas, &[]),
        });
        carried.push(CarriedMorph {
            name: name.to_string(),
            deltas: target_deltas,
        });
    }
    if !missing.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: format!(
                "base part lacks expressions required by the target set: {}",
                missing.join(", ")
            ),
        });
    }
    Ok((carried, records))
}

/// Carry a part's own morph set onto itself, verbatim — the
/// identity correspondence. This is the multi-part export's
/// carry for every part that ships as its own part (TG-3): the
/// part's deltas are its own, so no correspondence resampling
/// stands between the base and the export (the resampling was
/// the attenuation mechanism: face deltas stamped onto torso
/// vertices shrank, and the eye set cancelled to zero). The
/// records are the same shape a correspondence carry produces,
/// and the refusal law is [`carry_morphs_for_set`]'s: a missing
/// expected name, or a delta count that disagrees with the
/// vertex count, refuses.
pub fn carry_morphs_verbatim(
    part: &PrimitiveData,
    expected_names: &[&str],
) -> Result<(Vec<CarriedMorph>, Vec<MorphRecord>)> {
    let identity = Correspondence {
        base_geometry_hash: geometry_hash(&part.positions, &part.indices),
        target_geometry_hash: geometry_hash(&part.positions, &part.indices),
        nearest_base_vertex: (0..part.positions.len() as u32).collect(),
    };
    carry_morphs_for_set(part, &identity, expected_names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_with_morphs() -> PrimitiveData {
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let morph_names: Vec<String> = CANONICAL_EXPRESSIONS
            .iter()
            .map(|name| name.to_string())
            .collect();
        let morph_positions = morph_names
            .iter()
            .map(|_| vec![[0.0, 0.1, 0.0]; 3])
            .collect();
        PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices: vec![0, 1, 2],
            joints: None,
            weights: None,
            morph_names,
            morph_positions,
        }
    }

    #[test]
    fn carries_the_full_canonical_set() {
        let base = base_with_morphs();
        let correspondence = Correspondence {
            base_geometry_hash: "sha256:x".into(),
            target_geometry_hash: "sha256:y".into(),
            nearest_base_vertex: vec![0, 1, 2],
        };
        let (carried, records) = carry_morphs(&base, &correspondence).expect("carry");
        assert_eq!(carried.len(), 28);
        assert_eq!(records.len(), 28);
        assert_eq!(carried[13].name, "happy");
        assert_eq!(carried[13].deltas[1], [0.0, 0.1, 0.0]);
    }

    #[test]
    fn verbatim_carry_is_identity() {
        let base = base_with_morphs();
        let (carried, records) =
            carry_morphs_verbatim(&base, CANONICAL_EXPRESSIONS).expect("verbatim carry");
        assert_eq!(carried.len(), 28);
        assert_eq!(records.len(), 28);
        for (slot, morph) in carried.iter().enumerate() {
            assert_eq!(morph.name, CANONICAL_EXPRESSIONS[slot]);
            assert_eq!(
                morph.deltas, base.morph_positions[slot],
                "verbatim deltas must equal the source deltas exactly"
            );
        }
    }

    #[test]
    fn missing_expression_refuses() {
        let mut base = base_with_morphs();
        let slot = base
            .morph_names
            .iter()
            .position(|name| name == "wink")
            .expect("slot");
        base.morph_names.remove(slot);
        base.morph_positions.remove(slot);
        let correspondence = Correspondence {
            base_geometry_hash: "sha256:x".into(),
            target_geometry_hash: "sha256:y".into(),
            nearest_base_vertex: vec![0, 1, 2],
        };
        assert!(carry_morphs(&base, &correspondence).is_err());
    }
}
