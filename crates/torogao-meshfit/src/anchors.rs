//! Anchor derivation for skinned parts (TG-4 cure).
//!
//! An [`AnchorSet`] is an authored input to the S2 fit: each
//! anchor pins one canonical joint to a landmark measured on the
//! frozen donor shape. Until this module, the only derivation
//! the estate had was a lane script (factory-line Vela run,
//! 2026-11-29): the **skin-weight centroid** of each joint's
//! vertices. A centroid is a mass centre, not a pivot — on a
//! posed donor it sits mid-segment, and the M1 landmark
//! instrument correctly reads it as a failure (Vela: worst
//! landmark delta 0.805 H; bone-ratio residuals to 6.13). That
//! is TG-4: no pivot-grade anchor derivation for posed donors.
//!
//! The pivot-grade derivation here uses the blend zone between
//! a joint and its parent. Under linear blend skinning, the
//! vertices whose weights split between parent P and joint J
//! are the vertices that wrap J's rotation centre — the crease
//! at the joint. The product w_P · w_J peaks exactly on that
//! zone, so its mass centroid estimates the pivot:
//!
//! ```text
//! pivot(J) = Σ_v v · w_P(v) · w_J(v)  /  Σ_v w_P(v) · w_J(v)
//! ```
//!
//! Fallbacks are named per joint in the derivation record,
//! never silent: a joint with no blend zone against its parent
//! (rigid weight boundary) falls back to its weight centroid
//! with the source saying so; a joint with no weight mass at
//! all gets no anchor and a record row naming it bind-carried
//! (the fit's own fallback, as in the Vela run). The root joint
//! has no parent blend and always takes the centroid.
//!
//! The centroid derivation is kept as [`AnchorMethod::Centroid`]
//! — it is the before-state of record, and the ground-truth
//! tests in this module measure both against known pivots.

use serde::Serialize;

use crate::error::{MeshfitError, Result};
use crate::geom::PrimitiveData;
use crate::skeleton::{Anchor, AnchorSet, CANONICAL_JOINTS};

/// Which derivation to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorMethod {
    /// Skin-weight centroid per joint (the pre-TG-4 stand-in).
    Centroid,
    /// Blend-product pivot per joint (the TG-4 cure).
    Pivot,
}

impl AnchorMethod {
    /// The method string the derivation record carries.
    pub fn record_method(self) -> &'static str {
        match self {
            AnchorMethod::Centroid => {
                "skin-weight centroid of skinned vertices under JOINTS_0/WEIGHTS_0"
            }
            AnchorMethod::Pivot => {
                "blend-product centroid (w_parent · w_joint) over skinned vertices under \
                 JOINTS_0/WEIGHTS_0; skin-weight centroid where no blend zone exists"
            }
        }
    }
}

/// One row of the derivation record: how one joint's anchor
/// was produced. The shape follows the factory-line record of
/// record (`anchors-derivation.json`, 2026-11-29) so the two
/// are diffable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DerivationRow {
    /// Canonical joint name.
    pub joint: String,
    /// How this joint's anchor was derived (or why it has none).
    pub source: String,
    /// Total skin weight mass for the joint over the part.
    pub weight_mass: f64,
    /// Total blend-product mass against the parent (pivot
    /// method; 0.0 for the centroid method and for roots).
    pub blend_mass: f64,
}

/// The derivation record: method + per-joint rows, bound to
/// the geometry the anchors were measured on (W-5).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DerivationRecord {
    /// Human-readable method statement.
    pub method: String,
    /// W-5 geometry hash of the part measured.
    pub geometry_hash: String,
    /// One row per joint in the hierarchy, in hierarchy order.
    pub rows: Vec<DerivationRow>,
}

/// A derived anchor set plus its derivation record.
#[derive(Debug, Clone)]
pub struct AnchorDerivation {
    /// The anchor set, ready to hand to the S2 fit.
    pub anchor_set: AnchorSet,
    /// How each anchor was produced.
    pub record: DerivationRecord,
}

/// The canonical joint hierarchy as (name, parent name) pairs,
/// from [`CANONICAL_JOINTS`].
pub fn canonical_parents() -> Vec<(String, Option<String>)> {
    CANONICAL_JOINTS
        .iter()
        .map(|(name, parent)| {
            (
                (*name).to_string(),
                parent.map(|index| CANONICAL_JOINTS[index].0.to_string()),
            )
        })
        .collect()
}

/// Mass below this is treated as no mass (weights are f32
/// blends; a joint's real mass over a part is O(1)–O(100)).
const MASS_EPSILON: f64 = 1e-6;

/// Per-joint accumulated statistics over one skinned part.
struct JointStats {
    /// Σ w_J — the joint's total weight mass.
    mass: f64,
    /// Σ w_J · v — the weight-centroid numerator.
    weighted: [f64; 3],
    /// Σ w_parent · w_J — the blend-product mass.
    blend_mass: f64,
    /// Σ w_parent · w_J · v — the blend-product numerator.
    blend_weighted: [f64; 3],
}

impl JointStats {
    fn new() -> Self {
        JointStats {
            mass: 0.0,
            weighted: [0.0; 3],
            blend_mass: 0.0,
            blend_weighted: [0.0; 3],
        }
    }

    fn centroid(&self) -> [f32; 3] {
        [
            (self.weighted[0] / self.mass) as f32,
            (self.weighted[1] / self.mass) as f32,
            (self.weighted[2] / self.mass) as f32,
        ]
    }

    fn blend_centroid(&self) -> [f32; 3] {
        [
            (self.blend_weighted[0] / self.blend_mass) as f32,
            (self.blend_weighted[1] / self.blend_mass) as f32,
            (self.blend_weighted[2] / self.blend_mass) as f32,
        ]
    }
}

/// Derive an anchor set from one skinned part.
///
/// `joint_names` names the part's skin slots in slot order
/// (the GLB skin's joint node names). `hierarchy` is the
/// (joint, parent) list the anchors are derived for, in the
/// order the record's rows should follow; joints named there
/// but absent from the skin are recorded as having no mass.
/// A slot named in the skin but absent from the hierarchy is
/// a structure refusal — the derivation never silently drops
/// a skinned joint.
pub fn derive_anchors(
    data: &PrimitiveData,
    joint_names: &[String],
    hierarchy: &[(String, Option<String>)],
    method: AnchorMethod,
    set_name: &str,
    geometry_hash: &str,
) -> Result<AnchorDerivation> {
    let (joints, weights) = match (&data.joints, &data.weights) {
        (Some(joints), Some(weights)) => (joints, weights),
        _ => {
            return Err(MeshfitError::GlbStructure {
                detail: "anchor derivation requires a skinned part (JOINTS_0 + WEIGHTS_0)"
                    .to_string(),
            });
        }
    };
    if joints.len() != data.positions.len() || weights.len() != data.positions.len() {
        return Err(MeshfitError::GlbStructure {
            detail: "JOINTS_0/WEIGHTS_0 rows do not parallel POSITION".to_string(),
        });
    }
    let slot_of: std::collections::HashMap<&str, usize> = joint_names
        .iter()
        .enumerate()
        .map(|(slot, name)| (name.as_str(), slot))
        .collect();
    for name in joint_names {
        if !hierarchy.iter().any(|(joint, _)| joint == name) {
            return Err(MeshfitError::GlbStructure {
                detail: format!(
                    "skin joint {name:?} is not in the derivation hierarchy; \
                     refusing to drop it silently"
                ),
            });
        }
    }
    let parent_slot: Vec<Option<usize>> = hierarchy
        .iter()
        .map(|(_, parent)| {
            parent
                .as_ref()
                .and_then(|name| slot_of.get(name.as_str()).copied())
        })
        .collect();
    let mut stats: Vec<JointStats> = joint_names.iter().map(|_| JointStats::new()).collect();
    // Slot index per hierarchy row, resolved once.
    let row_slot: Vec<Option<usize>> = hierarchy
        .iter()
        .map(|(joint, _)| slot_of.get(joint.as_str()).copied())
        .collect();
    for (vertex, (joint_row, weight_row)) in
        data.positions.iter().zip(joints.iter().zip(weights.iter()))
    {
        // Accumulate per slot: stats are kept per slot, and
        // hierarchy rows read them by slot below.
        let mut per_slot: Vec<f64> = vec![0.0; joint_names.len()];
        for k in 0..4 {
            let slot = joint_row[k] as usize;
            if slot >= joint_names.len() {
                return Err(MeshfitError::GlbStructure {
                    detail: format!(
                        "JOINTS_0 names slot {slot}, beyond the skin's {} joints",
                        joint_names.len()
                    ),
                });
            }
            per_slot[slot] += f64::from(weight_row[k]);
        }
        for (slot, weight) in per_slot.iter().enumerate() {
            if *weight == 0.0 {
                continue;
            }
            let stat = &mut stats[slot];
            stat.mass += weight;
            for axis in 0..3 {
                stat.weighted[axis] += weight * f64::from(vertex[axis]);
            }
        }
        // Blend products: for each hierarchy row whose joint
        // and parent both carry weight at this vertex.
        for (row, _) in hierarchy.iter().enumerate() {
            let (Some(slot), Some(parent)) = (row_slot[row], parent_slot[row]) else {
                continue;
            };
            let product = per_slot[slot] * per_slot[parent];
            if product == 0.0 {
                continue;
            }
            let stat = &mut stats[slot];
            stat.blend_mass += product;
            for axis in 0..3 {
                stat.blend_weighted[axis] += product * f64::from(vertex[axis]);
            }
        }
    }

    let mut anchors: Vec<Anchor> = Vec::new();
    let mut rows: Vec<DerivationRow> = Vec::with_capacity(hierarchy.len());
    for (row, (joint, parent)) in hierarchy.iter().enumerate() {
        let Some(slot) = row_slot[row] else {
            rows.push(DerivationRow {
                joint: joint.clone(),
                source: "not in the part's skin — no anchor".to_string(),
                weight_mass: 0.0,
                blend_mass: 0.0,
            });
            continue;
        };
        let stat = &stats[slot];
        if stat.mass <= MASS_EPSILON {
            rows.push(DerivationRow {
                joint: joint.clone(),
                source: "no weight mass — bind-carried at fit".to_string(),
                weight_mass: stat.mass,
                blend_mass: stat.blend_mass,
            });
            continue;
        }
        let (position, source) = match method {
            AnchorMethod::Centroid => (stat.centroid(), "skin-weight centroid".to_string()),
            AnchorMethod::Pivot => match parent {
                None => (
                    stat.centroid(),
                    "root joint — skin-weight centroid (no parent blend)".to_string(),
                ),
                Some(parent_name) => {
                    if stat.blend_mass > MASS_EPSILON {
                        (
                            stat.blend_centroid(),
                            format!(
                                "blend-product centroid with parent {parent_name} (TG-4 pivot-grade)"
                            ),
                        )
                    } else {
                        (
                            stat.centroid(),
                            format!(
                                "skin-weight centroid (no blend zone with parent {parent_name})"
                            ),
                        )
                    }
                }
            },
        };
        anchors.push(Anchor {
            joint: joint.clone(),
            position,
        });
        rows.push(DerivationRow {
            joint: joint.clone(),
            source,
            weight_mass: stat.mass,
            blend_mass: stat.blend_mass,
        });
    }

    Ok(AnchorDerivation {
        anchor_set: AnchorSet {
            name: set_name.to_string(),
            geometry_hash: geometry_hash.to_string(),
            anchors,
        },
        record: DerivationRecord {
            method: method.record_method().to_string(),
            geometry_hash: geometry_hash.to_string(),
            rows,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A three-joint arm chain with known ground-truth pivots.
    /// Arc length s runs 0 (shoulder) → 1 (elbow) → 2 (wrist)
    /// → 2.6 (tip). Bent: the forearm turns 90° at the elbow.
    /// Weights are linear blends with a ±0.25 blend half-width
    /// at each joint — the shape real skinning carries.
    type ArmFixture = (PrimitiveData, Vec<String>, Vec<(String, Option<String>)>);

    fn arm_fixture(bent: bool) -> ArmFixture {
        let chain: Vec<[f32; 3]> = (0..=26)
            .map(|i| {
                let s = i as f32 / 10.0;
                if s <= 1.0 {
                    [0.0, s, 0.0]
                } else if bent {
                    [s - 1.0, 1.0, 0.0]
                } else {
                    [0.0, s, 0.0]
                }
            })
            .collect();
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut joints: Vec<[u16; 4]> = Vec::new();
        let mut weights: Vec<[f32; 4]> = Vec::new();
        for (i, centre) in chain.iter().enumerate() {
            let s = i as f32 / 10.0;
            let w_shoulder = if s <= 0.75 {
                1.0
            } else if s < 1.25 {
                (1.25 - s) / 0.5
            } else {
                0.0
            };
            let w_elbow = if s <= 0.75 {
                0.0
            } else if s < 1.25 {
                (s - 0.75) / 0.5
            } else if s <= 1.75 {
                1.0
            } else if s < 2.25 {
                (2.25 - s) / 0.5
            } else {
                0.0
            };
            let w_wrist = if s <= 1.75 {
                0.0
            } else if s < 2.25 {
                (s - 1.75) / 0.5
            } else {
                1.0
            };
            // A square ring of four vertices around the chain
            // point; symmetric, so ring radius cancels in every
            // centroid the derivations compute.
            for (dx, dz) in [(0.05, 0.0), (-0.05, 0.0), (0.0, 0.05), (0.0, -0.05)] {
                positions.push([centre[0] + dx, centre[1], centre[2] + dz]);
                joints.push([0, 1, 2, 0]);
                weights.push([w_shoulder, w_elbow, w_wrist, 0.0]);
            }
        }
        let data = PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices: Vec::new(),
            joints: Some(joints),
            weights: Some(weights),
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        let names = vec![
            "Shoulder".to_string(),
            "Elbow".to_string(),
            "Wrist".to_string(),
        ];
        let hierarchy = vec![
            ("Shoulder".to_string(), None),
            ("Elbow".to_string(), Some("Shoulder".to_string())),
            ("Wrist".to_string(), Some("Elbow".to_string())),
        ];
        (data, names, hierarchy)
    }

    fn anchor_of(derivation: &AnchorDerivation, joint: &str) -> [f32; 3] {
        derivation
            .anchor_set
            .anchors
            .iter()
            .find(|anchor| anchor.joint == joint)
            .unwrap_or_else(|| panic!("no anchor for {joint}"))
            .position
    }

    fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// Fixture height for landmark-fraction reads: the chain's
    /// full arc length.
    const FIXTURE_HEIGHT: f32 = 2.6;
    /// The M1 landmark ceiling the estate gates on (0.03 H).
    const LANDMARK_MAX_FRAC: f32 = 0.03;

    #[test]
    fn pivot_derivation_finds_bent_elbow_and_wrist() {
        let (data, names, hierarchy) = arm_fixture(true);
        let derived = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Pivot,
            "fixture",
            "sha256:test",
        )
        .expect("derivation runs");
        let elbow_error = distance(anchor_of(&derived, "Elbow"), [0.0, 1.0, 0.0]);
        let wrist_error = distance(anchor_of(&derived, "Wrist"), [1.0, 1.0, 0.0]);
        assert!(
            elbow_error / FIXTURE_HEIGHT <= LANDMARK_MAX_FRAC,
            "elbow pivot error {elbow_error} exceeds the 0.03 H landmark ceiling"
        );
        assert!(
            wrist_error / FIXTURE_HEIGHT <= LANDMARK_MAX_FRAC,
            "wrist pivot error {wrist_error} exceeds the 0.03 H landmark ceiling"
        );
        let row = derived
            .record
            .rows
            .iter()
            .find(|row| row.joint == "Elbow")
            .expect("elbow row");
        assert!(row.source.contains("blend-product"), "row: {}", row.source);
    }

    #[test]
    fn centroid_derivation_misses_the_same_pivots() {
        // The before-state, measured in the same session: the
        // centroid of the elbow's mass sits mid-forearm on the
        // bent fixture — the TG-4 failure shape.
        let (data, names, hierarchy) = arm_fixture(true);
        let centroid = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Centroid,
            "fixture",
            "sha256:test",
        )
        .expect("derivation runs");
        let pivot = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Pivot,
            "fixture",
            "sha256:test",
        )
        .expect("derivation runs");
        let centroid_error = distance(anchor_of(&centroid, "Elbow"), [0.0, 1.0, 0.0]);
        let pivot_error = distance(anchor_of(&pivot, "Elbow"), [0.0, 1.0, 0.0]);
        assert!(
            centroid_error / FIXTURE_HEIGHT > LANDMARK_MAX_FRAC,
            "centroid error {centroid_error} should fail the landmark ceiling — \
             the fixture no longer reproduces TG-4"
        );
        assert!(
            centroid_error > 4.0 * pivot_error,
            "centroid error {centroid_error} vs pivot error {pivot_error}: \
             the cure must improve the read by a wide margin, not a hair"
        );
    }

    #[test]
    fn pivot_derivation_holds_on_a_straight_arm() {
        let (data, names, hierarchy) = arm_fixture(false);
        let derived = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Pivot,
            "fixture",
            "sha256:test",
        )
        .expect("derivation runs");
        let elbow_error = distance(anchor_of(&derived, "Elbow"), [0.0, 1.0, 0.0]);
        let wrist_error = distance(anchor_of(&derived, "Wrist"), [0.0, 2.0, 0.0]);
        assert!(elbow_error / FIXTURE_HEIGHT <= LANDMARK_MAX_FRAC);
        assert!(wrist_error / FIXTURE_HEIGHT <= LANDMARK_MAX_FRAC);
    }

    #[test]
    fn zero_mass_joint_gets_no_anchor_and_a_named_row() {
        let (mut data, names, mut hierarchy) = arm_fixture(true);
        // A fourth joint in the hierarchy that the skin never
        // weights: it must be named bind-carried, not anchored.
        hierarchy.push(("Fingers".to_string(), Some("Wrist".to_string())));
        if let Some(weights) = &mut data.weights {
            for row in weights.iter_mut() {
                row[3] = 0.0;
            }
        }
        let derived = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Pivot,
            "fixture",
            "sha256:test",
        )
        .expect("derivation runs");
        assert!(
            derived
                .anchor_set
                .anchors
                .iter()
                .all(|anchor| anchor.joint != "Fingers"),
            "a zero-mass joint must not be anchored"
        );
        let row = derived
            .record
            .rows
            .iter()
            .find(|row| row.joint == "Fingers")
            .expect("fingers row");
        assert!(
            row.source.contains("not in the part's skin"),
            "row: {}",
            row.source
        );
    }

    #[test]
    fn unskinned_part_refuses_by_name() {
        let (mut data, names, hierarchy) = arm_fixture(true);
        data.joints = None;
        data.weights = None;
        let err = derive_anchors(
            &data,
            &names,
            &hierarchy,
            AnchorMethod::Pivot,
            "fixture",
            "sha256:test",
        )
        .expect_err("unskinned part must refuse");
        assert!(
            format!("{err}").contains("skinned"),
            "refusal must name the cause: {err}"
        );
    }
}
