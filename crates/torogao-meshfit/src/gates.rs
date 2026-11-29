//! S5 — the gate battery's record and judges (PIPELINE-DESIGN §6).
//!
//! Instruments measure (measure.rs); this module judges: each
//! gate M1–M5 gets an entry with a status — `pass`, `fail`, or
//! `not-run` with the reason stated. A gate that was not run is
//! never silently a pass: the record is the artefact a human
//! reads, and its honesty block is part of the format.
//!
//! M6 (the Owner's eye) is deliberately absent: no numeric gate
//! substitutes for it, and the verdict pack is a Phase 2
//! deliverable built on this record.

use serde::Serialize;
use serde_json::{Value, json};

use crate::geom;
use crate::glb::GlbDocument;
use crate::measure::{ChamferMeasurement, IdentityMeasurement, proposed_thresholds};
use crate::morphs::CANONICAL_EXPRESSIONS;
use crate::skeleton::CANONICAL_JOINTS;

/// One gate's entry in the record.
#[derive(Debug, Clone, Serialize)]
pub struct GateEntry {
    /// "pass" | "fail" | "not-run".
    pub status: &'static str,
    /// Human-readable basis: the numbers behind a pass/fail, or
    /// the reason a gate did not run.
    pub detail: String,
    /// Structured measurements, for machine readers.
    pub measurements: Value,
}

impl GateEntry {
    /// A passing gate.
    pub fn pass(detail: String, measurements: Value) -> GateEntry {
        GateEntry {
            status: "pass",
            detail,
            measurements,
        }
    }

    /// A failing gate.
    pub fn fail(detail: String, measurements: Value) -> GateEntry {
        GateEntry {
            status: "fail",
            detail,
            measurements,
        }
    }

    /// A gate that did not run, with its reason. Never a pass.
    pub fn not_run(reason: &str) -> GateEntry {
        GateEntry {
            status: "not-run",
            detail: reason.to_string(),
            measurements: json!({}),
        }
    }
}

/// The full S5 gate record for one exported artefact.
#[derive(Debug, Clone, Serialize)]
pub struct GateRecord {
    /// SHA-256 of the exported GLB the gates ran on.
    pub artefact_sha256: String,
    /// False while M1/M2 thresholds are the ◊ proposals in
    /// `measure::proposed_thresholds` rather than values set
    /// from the blockout proof's measured distribution.
    pub thresholds_from_measured_distribution: bool,
    /// M1 — identity/silhouette.
    pub m1_identity: GateEntry,
    /// M2 — shape fidelity to donor.
    pub m2_shape: GateEntry,
    /// M3 — deformation (A10.1 bend battery).
    pub m3_deformation: GateEntry,
    /// M4 — export census (A10.2).
    pub m4_export_census: GateEntry,
    /// M5 — determinism (twin-run).
    pub m5_determinism: GateEntry,
}

impl GateRecord {
    /// True only when every gate that ran passed AND no gate is
    /// `fail`. `not-run` gates do not block this reading — the
    /// caller decides which gates a given claim requires (the
    /// Phase-claim rules live in the pipeline and the skill, and
    /// the record shows exactly which gates stand where).
    pub fn no_failures(&self) -> bool {
        [
            &self.m1_identity,
            &self.m2_shape,
            &self.m3_deformation,
            &self.m4_export_census,
            &self.m5_determinism,
        ]
        .iter()
        .all(|entry| entry.status != "fail")
    }
}

/// Judge an M1 measurement against the (◊) thresholds.
pub fn judge_m1(measurement: &IdentityMeasurement) -> GateEntry {
    let worst_landmark = measurement
        .landmark_deltas
        .iter()
        .map(|delta| delta.delta_frac_of_height)
        .fold(0.0f32, f32::max);
    let passes = measurement.front_iou >= proposed_thresholds::IOU_FRONT_MIN
        && measurement.side_iou >= proposed_thresholds::IOU_SIDE_MIN
        && measurement.back_iou >= proposed_thresholds::IOU_BACK_MIN
        && worst_landmark <= proposed_thresholds::LANDMARK_DELTA_MAX_FRAC;
    let detail = format!(
        "IoU front {:.3} (min {:.2}), side {:.3} (min {:.2}), back {:.3} (min {:.2}); \
         worst landmark delta {:.4} of height (max {:.2})",
        measurement.front_iou,
        proposed_thresholds::IOU_FRONT_MIN,
        measurement.side_iou,
        proposed_thresholds::IOU_SIDE_MIN,
        measurement.back_iou,
        proposed_thresholds::IOU_BACK_MIN,
        worst_landmark,
        proposed_thresholds::LANDMARK_DELTA_MAX_FRAC,
    );
    let measurements = serde_json::to_value(measurement).unwrap_or(Value::Null);
    if passes {
        GateEntry::pass(detail, measurements)
    } else {
        GateEntry::fail(detail, measurements)
    }
}

/// Judge an M2 measurement; `p95_mm` is the measurement's p95
/// converted to millimetres at character scale by the caller
/// (the instrument works in donor units; the scale is a run
/// fact, not an instrument fact).
pub fn judge_m2(measurement: &ChamferMeasurement, p95_mm: f32) -> GateEntry {
    let detail = format!(
        "sampled Chamfer ({} pts/side): mean {:.4} units, p95 {:.4} units = {:.2} mm \
         (max {:.2} mm)",
        measurement.sample_count,
        measurement.mean,
        measurement.p95,
        p95_mm,
        proposed_thresholds::CHAMFER_P95_MAX_MM,
    );
    let measurements = serde_json::to_value(measurement).unwrap_or(Value::Null);
    if p95_mm <= proposed_thresholds::CHAMFER_P95_MAX_MM {
        GateEntry::pass(detail, measurements)
    } else {
        GateEntry::fail(detail, measurements)
    }
}

/// M4 — the A10.2 export census, run on the exported GLB itself
/// (never on the editor scene): bone census equals the canonical
/// skeleton exactly (names, in order), morph-target census
/// equals the canonical expression set exactly.
pub fn census_export(doc: &GlbDocument) -> GateEntry {
    let mut problems: Vec<String> = Vec::new();
    let skin = match geom::extract_skin(doc, 0) {
        Ok(skin) => skin,
        Err(err) => {
            return GateEntry::fail(format!("export carries no readable skin: {err}"), json!({}));
        }
    };
    let canonical_names: Vec<&str> = CANONICAL_JOINTS.iter().map(|(name, _)| *name).collect();
    let exported_names: Vec<&str> = skin.joint_names.iter().map(String::as_str).collect();
    if exported_names != canonical_names {
        let missing: Vec<&&str> = canonical_names
            .iter()
            .filter(|name| !exported_names.contains(name))
            .collect();
        let extra: Vec<&&str> = exported_names
            .iter()
            .filter(|name| !canonical_names.contains(name))
            .collect();
        problems.push(format!(
            "bone census differs: {} exported vs {} canonical; missing {missing:?}, extra {extra:?}",
            exported_names.len(),
            canonical_names.len()
        ));
    }
    let parts = match geom::extract_parts(doc) {
        Ok(parts) => parts,
        Err(err) => {
            return GateEntry::fail(format!("export geometry unreadable: {err}"), json!({}));
        }
    };
    let exported_morphs: Vec<&str> = parts
        .iter()
        .flat_map(|part| part.data.morph_names.iter().map(String::as_str))
        .collect();
    let canonical_morphs: Vec<&str> = CANONICAL_EXPRESSIONS.to_vec();
    if exported_morphs != canonical_morphs {
        problems.push(format!(
            "morph census differs: {} exported vs {} canonical",
            exported_morphs.len(),
            canonical_morphs.len()
        ));
    }
    let measurements = json!({
        "bone_count": exported_names.len(),
        "morph_count": exported_morphs.len(),
        "part_count": parts.len(),
    });
    if problems.is_empty() {
        GateEntry::pass(
            format!(
                "bone census {} = canonical {}; morph census {} = canonical {}",
                exported_names.len(),
                canonical_names.len(),
                exported_morphs.len(),
                canonical_morphs.len()
            ),
            measurements,
        )
    } else {
        GateEntry::fail(problems.join("; "), measurements)
    }
}
