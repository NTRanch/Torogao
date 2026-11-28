//! The garment catalogue (DESIGN §5 G-2, tranche T6):
//! the estate's garments as cross-medium catalogue data.
//!
//! A garment entry is data, not assets: it names the
//! garment, its slot, its spec of record where one exists,
//! and — per medium — whether an authored asset exists, a
//! procedural default stands in, or the combination is a
//! typed gap an emitter must refuse rather than approximate.
//! Per-garment asset creation is follow-on work, not part
//! of this programme.
//!
//! **Relief-vs-surface (Tripo adaptation ruling, Owner
//! 2026-11-28 06:48 PT, ADAPTATION A4):** every entry
//! carries a REQUIRED `detail_class` field. `relief` means
//! the garment's detail has actual depth and earns a
//! geometry budget; `surface` means its detail lives in
//! texture/finish and the mesh stays light. It is a field,
//! not a convention note, because emitters branch on it
//! mechanically — a convention cannot be validated or
//! hashed. An entry without the field does not exist in
//! this data model, and the catalogue document test holds
//! every entry to carrying it.

use serde_json::{Value, json};

/// Where a garment's detail lives (the A4 rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailClass {
    /// Detail has actual depth: geometry budget.
    Relief,
    /// Detail is print/finish: texture budget, light mesh.
    Surface,
}

impl DetailClass {
    /// The catalogue-document spelling.
    pub fn as_str(&self) -> &'static str {
        match self {
            DetailClass::Relief => "relief",
            DetailClass::Surface => "surface",
        }
    }
}

/// A garment's asset coverage in one medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// An authored asset exists for this medium.
    Authored,
    /// The emitter's procedural default stands in (the
    /// E3 emitter's drawn default outfit).
    ProceduralDefault,
    /// No asset: the emitter refuses this combination
    /// with the stated reason (a typed gap).
    Gap(&'static str),
}

impl Coverage {
    /// The catalogue-document form.
    pub fn document(&self) -> Value {
        match self {
            Coverage::Authored => json!({"status": "authored"}),
            Coverage::ProceduralDefault => json!({"status": "procedural-default"}),
            Coverage::Gap(reason) => json!({"status": "gap", "reason": reason}),
        }
    }
}

/// One garment-library entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Garment {
    /// Garment id (what a record's outfit slots name).
    pub id: &'static str,
    /// Slot: `top`, `bottom`, `footwear`, `full`,
    /// `accessory`.
    pub slot: &'static str,
    /// Relief-vs-surface classification (required, A4).
    pub detail_class: DetailClass,
    /// The garment spec of record, where one exists.
    pub spec_ref: Option<&'static str>,
    /// E1 (3D) coverage.
    pub coverage_e1: Coverage,
    /// E2 (Live2D-style) coverage.
    pub coverage_e2: Coverage,
    /// E3 (sprite) coverage.
    pub coverage_e3: Coverage,
}

/// The E1 gap every seed garment carries in v1.
const E1_GAP: Coverage =
    Coverage::Gap("no E1 garment mesh authored; per-garment asset work is follow-on (DESIGN G-2)");
/// The garment library. v1 seeds exactly the design's
/// named outfit defaults; the estate's garments still live
/// as per-girl builder specs, so coverage is honestly
/// procedural-default on E3 (whose emitter draws this
/// outfit) and on E2 (whose emitter stacks slot garments
/// as layers; the per-part artwork stays fenced under
/// DESIGN G-3), and a typed gap on E1 (no garment meshes).
pub const GARMENTS: &[Garment] = &[
    Garment {
        id: "academy_blouse",
        slot: "top",
        detail_class: DetailClass::Surface,
        spec_ref: None,
        coverage_e1: E1_GAP,
        coverage_e2: Coverage::ProceduralDefault,
        coverage_e3: Coverage::ProceduralDefault,
    },
    Garment {
        id: "academy_skirt",
        slot: "bottom",
        detail_class: DetailClass::Surface,
        spec_ref: None,
        coverage_e1: E1_GAP,
        coverage_e2: Coverage::ProceduralDefault,
        coverage_e3: Coverage::ProceduralDefault,
    },
    Garment {
        id: "loafers",
        slot: "footwear",
        detail_class: DetailClass::Surface,
        spec_ref: None,
        coverage_e1: E1_GAP,
        coverage_e2: Coverage::ProceduralDefault,
        coverage_e3: Coverage::ProceduralDefault,
    },
];

/// Outfit slot defaults of record (DESIGN §1.1).
pub const OUTFIT_DEFAULT_TOP: &str = "academy_blouse";
/// See [`OUTFIT_DEFAULT_TOP`].
pub const OUTFIT_DEFAULT_BOTTOM: &str = "academy_skirt";
/// See [`OUTFIT_DEFAULT_TOP`].
pub const OUTFIT_DEFAULT_FOOTWEAR: &str = "loafers";

/// Look a garment up by id.
pub fn garment(id: &str) -> Option<&'static Garment> {
    GARMENTS.iter().find(|g| g.id == id)
}

/// The garment library as a catalogue-document fragment.
pub fn garments_document() -> Value {
    Value::Array(
        GARMENTS
            .iter()
            .map(|g| {
                json!({
                    "id": g.id,
                    "slot": g.slot,
                    "detail_class": g.detail_class.as_str(),
                    "spec_ref": g.spec_ref,
                    "coverage": {
                        "vrm_glb": g.coverage_e1.document(),
                        "live2d": g.coverage_e2.document(),
                        "sprite": g.coverage_e3.document(),
                    },
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_defaults_are_in_the_library() {
        for id in [
            OUTFIT_DEFAULT_TOP,
            OUTFIT_DEFAULT_BOTTOM,
            OUTFIT_DEFAULT_FOOTWEAR,
        ] {
            assert!(garment(id).is_some(), "missing default garment {id}");
        }
        assert_eq!(garment(OUTFIT_DEFAULT_TOP).unwrap().slot, "top");
        assert_eq!(garment(OUTFIT_DEFAULT_BOTTOM).unwrap().slot, "bottom");
        assert_eq!(garment(OUTFIT_DEFAULT_FOOTWEAR).unwrap().slot, "footwear");
    }

    #[test]
    fn every_entry_carries_a_detail_class() {
        // The A4 ruling as a gate: the field is present on
        // every catalogue entry, with a lawful value.
        let doc = garments_document();
        for entry in doc.as_array().unwrap() {
            let class = entry["detail_class"].as_str().unwrap_or("");
            assert!(
                class == "relief" || class == "surface",
                "garment {} lacks a lawful detail_class",
                entry["id"]
            );
        }
    }

    #[test]
    fn unknown_garments_have_no_entry() {
        assert!(garment("plaid_miniskirt").is_none());
        assert!(garment("").is_none());
    }
}
