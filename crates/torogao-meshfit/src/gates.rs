//! S5 — the gate battery's record and judges (PIPELINE-DESIGN §6).
//!
//! Instruments measure (measure.rs); this module judges: each
//! gate gets an entry with a status — `pass`, `fail`, or
//! `not-run` with the reason stated. A gate that was not run is
//! never silently a pass: the record is the artefact a human
//! reads, and its honesty block is part of the format.
//!
//! Gate vocabulary since the 2026-11-30 split (Owner ruling):
//! M1 is two gates — M1-C, the pre-conform donor ceiling
//! (judged in [`crate::ceiling`], carried here), and M1-F, the
//! post-conform fidelity read against the admitted target.
//! M2 is two components — M2-Cov, pose-corrected coverage
//! against the ratified Chamfer bar, and M2-Pose, the pose
//! residual: a ratified report-only diagnostic (Owner ruling
//! 2026-11-30), measured and recorded always, never judged.
//! Its entry is `not-run` carrying the measurement, because
//! the record's three statuses have no honest fourth for
//! "measured, not judged" and inventing one silently would
//! be worse.
//!
//! M2-CAS (Owner ruling 2026-12-08) is not a gate at all:
//! the CAS Chamfer comparison readout
//! ([`crate::cas_chamfer`]), measured whenever M2 runs and
//! reported beside it — an independent instrument's number,
//! recorded so divergence between the two instruments is
//! visible, never judged against the M2 bar (the two are
//! not commensurate; see the instrument's module doc). Its
//! entry is `not-run` like M2-Pose's, and it is also
//! deliberately absent from [`GateRecord::no_failures`]:
//! a comparison readout contributes no verdict in either
//! direction, by construction.
//!
//! M6 (the Owner's eye) is deliberately absent: no numeric gate
//! substitutes for it, and the verdict pack is a Phase 2
//! deliverable built on this record.

use serde::Serialize;
use serde_json::{Value, json};

use crate::cas_chamfer::CasChamferMeasurement;
use crate::ceiling::CeilingRecord;
use crate::geom;
use crate::glb::GlbDocument;
use crate::measure::{ChamferSplitMeasurement, IdentityMeasurement, proposed_thresholds};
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

/// One-import correspondence provenance for a run record
/// (D1 item T5): the correspondence version the run imported
/// through, named by the operator via `--correspondence`
/// (with an optional `--correspondence-sha256`), or explicitly
/// not named. The version is recorded verbatim — the pipeline
/// never supplies a default, so an unnamed correspondence
/// stays visibly unnamed: it serializes as the string
/// `not-named`, never as an omitted field and never as a
/// version the operator did not supply. A named correspondence
/// serializes as `{version, sha256?}` with the version (and
/// the hash, when supplied) exactly as given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrespondenceProvenance {
    /// No `--correspondence` flag was supplied for this run.
    NotNamed,
    /// The operator named the correspondence version.
    Named {
        /// The correspondence version, verbatim as supplied.
        version: String,
        /// SHA-256 of the correspondence table, when supplied.
        sha256: Option<String>,
    },
}

impl CorrespondenceProvenance {
    /// The serialized form of an unnamed correspondence.
    pub const NOT_NAMED: &'static str = "not-named";

    /// Provenance for a run that did not name a correspondence.
    pub fn not_named() -> CorrespondenceProvenance {
        CorrespondenceProvenance::NotNamed
    }

    /// Provenance naming `version` (and optionally its SHA-256),
    /// recorded verbatim.
    pub fn named(version: impl Into<String>, sha256: Option<String>) -> CorrespondenceProvenance {
        CorrespondenceProvenance::Named {
            version: version.into(),
            sha256,
        }
    }

    /// True when a correspondence version was named.
    pub fn is_named(&self) -> bool {
        matches!(self, CorrespondenceProvenance::Named { .. })
    }

    /// The named version, verbatim; `None` when not named.
    pub fn version(&self) -> Option<&str> {
        match self {
            CorrespondenceProvenance::NotNamed => None,
            CorrespondenceProvenance::Named { version, .. } => Some(version),
        }
    }
}

impl Default for CorrespondenceProvenance {
    fn default() -> CorrespondenceProvenance {
        CorrespondenceProvenance::NotNamed
    }
}

impl Serialize for CorrespondenceProvenance {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            CorrespondenceProvenance::NotNamed => {
                serializer.serialize_str(CorrespondenceProvenance::NOT_NAMED)
            }
            CorrespondenceProvenance::Named { version, sha256 } => {
                let mut map = serializer.serialize_map(None)?;
                map.serialize_entry("version", version)?;
                if let Some(sha256) = sha256 {
                    map.serialize_entry("sha256", sha256)?;
                }
                map.end()
            }
        }
    }
}

/// The full S5 gate record for one exported artefact.
#[derive(Debug, Clone, Serialize)]
pub struct GateRecord {
    /// SHA-256 of the exported GLB the gates ran on.
    pub artefact_sha256: String,
    /// One-import correspondence provenance: the version named
    /// for this run, or `not-named` stated explicitly.
    pub correspondence: CorrespondenceProvenance,
    /// False while M1/M2 thresholds are the ◊ proposals in
    /// `measure::proposed_thresholds` rather than values set
    /// from the blockout proof's measured distribution.
    pub thresholds_from_measured_distribution: bool,
    /// M0 — invariant certificates (B1): every part's
    /// `meshfit-cert/1` state judged by
    /// [`crate::cert::judge_certificates`] when certificates
    /// are carried with the run; `not-run` otherwise.
    pub m0_certificates: GateEntry,
    /// M1-C — donor ceiling (pre-conform screen), carried
    /// from the run's [`CeilingRecord`] when one is supplied.
    pub m1_ceiling: GateEntry,
    /// M1-F — post-conform fidelity to the admitted target.
    pub m1_fidelity: GateEntry,
    /// M2-Cov — pose-corrected coverage vs the donor.
    pub m2_coverage: GateEntry,
    /// M2-Pose — pose residual (report-only diagnostic,
    /// ratified 2026-11-30: measured always, never judged).
    pub m2_pose: GateEntry,
    /// M2-CAS — CAS Chamfer comparison readout (report-only,
    /// Owner ruling 2026-12-08): measured whenever M2 runs,
    /// never judged, and no part of any verdict — see
    /// [`report_m2_cas_comparison`].
    pub m2_cas_comparison: GateEntry,
    /// M3 — deformation (A10.1 bend battery).
    pub m3_deformation: GateEntry,
    /// M3-W — weight refinement (S3b Pose-Midpoint Refinement):
    /// CW proxy + held-out midpoint residual improvement with
    /// regression and motion-preservation guards. `not-run`
    /// when the run requested no refinement.
    pub m3w_weight_refinement: GateEntry,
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
    ///
    /// `m2_cas_comparison` is deliberately NOT in the array
    /// below (Owner ruling 2026-12-08): it is a comparison
    /// readout, not a gate, and contributes no verdict in
    /// either direction — a record is never passed or failed
    /// by an instrument that was only reported beside the
    /// gate. (M2-Pose is in the array because its entry is a
    /// gate-record citizen whose status is `not-run` by
    /// design; the CAS entry's exclusion is the stronger
    /// statement, made on purpose.)
    pub fn no_failures(&self) -> bool {
        [
            &self.m0_certificates,
            &self.m1_ceiling,
            &self.m1_fidelity,
            &self.m2_coverage,
            &self.m2_pose,
            &self.m3_deformation,
            &self.m3w_weight_refinement,
            &self.m4_export_census,
            &self.m5_determinism,
        ]
        .iter()
        .all(|entry| entry.status != "fail")
    }
}

/// Carry an M1-C ceiling record into the gate record. The
/// verdict itself is taken where the record is produced
/// ([`crate::ceiling`]) and enforced at the conform; this
/// entry is the run record's copy of that verdict, so a
/// reader of one run sees the whole battery. No record
/// carried = `not-run`, with the reason stated — the
/// enforcement point is the conform stage, not this record.
pub fn judge_m1_ceiling(record: Option<&CeilingRecord>) -> GateEntry {
    match record {
        None => GateEntry::not_run(
            "no M1-C ceiling record carried with this run; the conform stage \
             refuses without one, so a conformed artefact implies a record \
             exists in the run's provenance — this record does not carry it",
        ),
        Some(record) => {
            let detail = format!(
                "M1-C ceiling ({}): aligned IoU front {:.3} (floor {:.2}), \
                 side {:.3} (floor {:.2}), back {:.3} (floor {:.2})",
                record.basis,
                record.front_iou,
                record.floor_front,
                record.side_iou,
                record.floor_side,
                record.back_iou,
                record.floor_back,
            );
            let measurements = serde_json::to_value(record).unwrap_or(Value::Null);
            if record.accepted {
                GateEntry::pass(detail, measurements)
            } else {
                GateEntry::fail(detail, measurements)
            }
        }
    }
}

/// Judge an M1-F measurement (post-conform fidelity against
/// the admitted target) against the D-3 thresholds.
pub fn judge_m1_fidelity(measurement: &IdentityMeasurement) -> GateEntry {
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

/// Judge the M2-Cov component of a split measurement;
/// `cov_p95_mm` is the coverage p95 converted to millimetres
/// at character scale by the caller (the instrument works in
/// donor units; the scale is a run fact, not an instrument
/// fact). The bar is the ratified Chamfer p95 — unchanged by
/// the split; what changed is that pose no longer pollutes
/// the number it judges.
pub fn judge_m2_coverage(measurement: &ChamferSplitMeasurement, cov_p95_mm: f32) -> GateEntry {
    let coverage = &measurement.coverage;
    let detail = format!(
        "pose-corrected Chamfer ({} pts/side): mean {:.4} units, p95 {:.4} units = {:.2} mm \
         (max {:.2} mm); pose component reported separately as M2-Pose",
        coverage.sample_count,
        coverage.mean,
        coverage.p95,
        cov_p95_mm,
        proposed_thresholds::CHAMFER_P95_MAX_MM,
    );
    let measurements = serde_json::to_value(measurement).unwrap_or(Value::Null);
    if cov_p95_mm <= proposed_thresholds::CHAMFER_P95_MAX_MM {
        GateEntry::pass(detail, measurements)
    } else {
        GateEntry::fail(detail, measurements)
    }
}

/// Report the M2-Pose component. Report-only by ratified
/// design (Owner ruling 2026-11-30): the pose residual is a
/// mandatory diagnostic, never a verdict gate — no bar
/// applies at any magnitude, so the entry is `not-run` and
/// carries the measured numbers (the record's statuses are
/// pass/fail/not-run; "measured, not judged" is stated in
/// the detail rather than given an invented fourth status).
/// The millimetre values are the caller's conversions, as
/// in [`judge_m2_coverage`].
pub fn judge_m2_pose(
    measurement: &ChamferSplitMeasurement,
    pose_rms_mm: f32,
    pose_max_segment_rms_mm: f32,
) -> GateEntry {
    let detail = format!(
        "REPORT-ONLY (ratified 2026-11-30) — pose residual RMS {pose_rms_mm:.2} mm \
         (largest segment {pose_max_segment_rms_mm:.2} mm, {} segment(s)); \
         measured and recorded as a diagnostic, no verdict taken by design",
        measurement.segments.len(),
    );
    let measurements = json!({
        "pose_rms_mm": pose_rms_mm,
        "pose_max_segment_rms_mm": pose_max_segment_rms_mm,
        "segments": serde_json::to_value(&measurement.segments).unwrap_or(Value::Null),
    });
    GateEntry {
        status: "not-run",
        detail,
        measurements,
    }
}

/// Report the M2-CAS comparison readout (Owner ruling
/// 2026-12-08). Report-only in the strongest sense this
/// record has: the entry is `not-run`, its detail names it
/// a comparison in its first words, and the field is
/// excluded from [`GateRecord::no_failures`] by
/// construction, so the CAS number can neither pass nor
/// fail anything at any magnitude. It is reported beside
/// the M2 gate so a reader sees both instruments' numbers
/// on the same pair — the estate M2 read (judged, in the
/// detail of `m2_coverage`) and this independent stick's
/// read (unjudged, here) — with the separation stated, not
/// implied.
///
/// The non-commensurability caution rides in the detail
/// itself, not only in the instrument's docs, because the
/// record is the artefact a human reads: this Chamfer
/// (mean, unit-edge-normalised, unaligned) and the estate
/// M2 bar (Chamfer p95 at character scale, estate frame,
/// pose-corrected) measure different quantities, and the
/// CAS 0.02 criterion is a relative tolerance in the
/// normalised frame that is never applied, converted, or
/// quoted against the estate bar.
pub fn report_m2_cas_comparison(measurement: &CasChamferMeasurement) -> GateEntry {
    let detail = format!(
        "COMPARISON ONLY (Owner ruling 2026-12-08) — CAS Chamfer {:.6} \
         (pred->ref mean {:.6}, ref->pred mean {:.6}, ref->pred p95 {:.6}; \
         unit-edge-normalised, unaligned, point-to-dense-cloud): an \
         independent instrument's readout beside the M2 gate, never \
         judged against it — the CAS number and the estate M2 bar \
         (Chamfer p95 <= 5 mm at character scale, estate frame, \
         pose-corrected) are not commensurate, and no CAS threshold \
         is applied here",
        measurement.chamfer,
        measurement.mean_pred_to_ref,
        measurement.mean_ref_to_pred,
        measurement.p95_ref_to_pred,
    );
    let mut measurements = serde_json::to_value(measurement).unwrap_or(Value::Null);
    if let Value::Object(map) = &mut measurements {
        map.insert(
            "role".to_string(),
            Value::String("comparison-not-a-gate".to_string()),
        );
    }
    GateEntry {
        status: "not-run",
        detail,
        measurements,
    }
}

/// M4 — the A10.2 export census, run on the exported GLB itself
/// (never on the editor scene): bone census equals the target
/// skeleton exactly (names, in order), morph-target census
/// equals the target morph set exactly. The canonical form
/// judges against the compiled 65/28 set; the Phase 2 form
/// judges against the character's own [`TargetSet`].
pub fn census_export(doc: &GlbDocument) -> GateEntry {
    census_export_against(
        doc,
        &CANONICAL_JOINTS
            .iter()
            .map(|(name, _)| name.to_string())
            .collect::<Vec<_>>(),
        &CANONICAL_EXPRESSIONS
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>(),
        "canonical",
    )
}

/// M4 against a rig-derived target set: bone census equals the
/// set's joints in order; morph census equals
/// `expected_morph_names` — the names the export carries across
/// all of its parts, in export order (TG-3: each part carries
/// its own morphs; for a single-part rig this is the morph
/// part's set, exactly as before).
pub fn census_export_for_set(
    doc: &GlbDocument,
    set: &crate::targetset::TargetSet,
    expected_morph_names: &[String],
) -> GateEntry {
    census_export_against(
        doc,
        &set.joints
            .iter()
            .map(|joint| joint.name.clone())
            .collect::<Vec<_>>(),
        expected_morph_names,
        &set.name,
    )
}

fn census_export_against(
    doc: &GlbDocument,
    expected_joint_names: &[String],
    expected_morph_names: &[String],
    set_label: &str,
) -> GateEntry {
    let mut problems: Vec<String> = Vec::new();
    let skin = match geom::extract_skin(doc, 0) {
        Ok(skin) => skin,
        Err(err) => {
            return GateEntry::fail(format!("export carries no readable skin: {err}"), json!({}));
        }
    };
    let expected_names: Vec<&str> = expected_joint_names.iter().map(String::as_str).collect();
    let exported_names: Vec<&str> = skin.joint_names.iter().map(String::as_str).collect();
    if exported_names != expected_names {
        let missing: Vec<&&str> = expected_names
            .iter()
            .filter(|name| !exported_names.contains(name))
            .collect();
        let extra: Vec<&&str> = exported_names
            .iter()
            .filter(|name| !expected_names.contains(name))
            .collect();
        problems.push(format!(
            "bone census differs: {} exported vs {} expected ({set_label}); \
             missing {missing:?}, extra {extra:?}",
            exported_names.len(),
            expected_names.len()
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
    let expected_morphs: Vec<&str> = expected_morph_names.iter().map(String::as_str).collect();
    if exported_morphs != expected_morphs {
        problems.push(format!(
            "morph census differs: {} exported vs {} expected ({set_label})",
            exported_morphs.len(),
            expected_morphs.len()
        ));
    }
    let measurements = json!({
        "bone_count": exported_names.len(),
        "morph_count": exported_morphs.len(),
        "part_count": parts.len(),
        "target_set": set_label,
    });
    if problems.is_empty() {
        GateEntry::pass(
            format!(
                "bone census {} = target {}; morph census {} = target {}",
                exported_names.len(),
                expected_names.len(),
                exported_morphs.len(),
                expected_morphs.len()
            ),
            measurements,
        )
    } else {
        GateEntry::fail(problems.join("; "), measurements)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{ChamferMeasurement, SegmentPose};

    /// Report-only control (Owner ruling 2026-11-30): an
    /// extreme pose read — far beyond any bar one might have
    /// proposed — still takes no verdict. The entry is
    /// `not-run`, its detail states the ratified report-only
    /// design (and never the superseded BAR-PROPOSED framing),
    /// and a record whose every judged gate passed still
    /// reads `no_failures` with this entry in it: the
    /// diagnostic never contributes a verdict at any
    /// magnitude.
    #[test]
    fn m2_pose_report_only_at_any_magnitude() {
        let measurement = ChamferSplitMeasurement {
            coverage: ChamferMeasurement {
                mean: 0.0,
                p95: 0.0,
                forward_mean: 0.0,
                reverse_mean: 0.0,
                sample_count: 0,
            },
            pose_rms: 10.0,
            pose_max_segment_rms: 10.0,
            segments: vec![SegmentPose {
                part_index: 0,
                joint: Some(0),
                vertex_count: 8,
                rms_displacement: 10.0,
                max_displacement: 10.0,
            }],
        };
        // 10,000 mm RMS — metres of pose error, deliberately
        // absurd: report-only must hold at ANY magnitude.
        let entry = judge_m2_pose(&measurement, 10_000.0, 10_000.0);
        assert_eq!(entry.status, "not-run");
        assert!(
            entry.detail.contains("REPORT-ONLY (ratified 2026-11-30)"),
            "detail must state the ratified design: {}",
            entry.detail
        );
        assert!(
            !entry.detail.contains("BAR-PROPOSED"),
            "detail must not read as pending: {}",
            entry.detail
        );
        let record = GateRecord {
            artefact_sha256: "control".to_string(),
            correspondence: CorrespondenceProvenance::not_named(),
            thresholds_from_measured_distribution: true,
            m0_certificates: GateEntry::not_run("control"),
            m1_ceiling: GateEntry::pass("control".to_string(), json!({})),
            m1_fidelity: GateEntry::pass("control".to_string(), json!({})),
            m2_coverage: GateEntry::pass("control".to_string(), json!({})),
            m2_pose: entry,
            m2_cas_comparison: GateEntry::not_run("control"),
            m3_deformation: GateEntry::pass("control".to_string(), json!({})),
            m3w_weight_refinement: GateEntry::not_run("control"),
            m4_export_census: GateEntry::pass("control".to_string(), json!({})),
            m5_determinism: GateEntry::pass("control".to_string(), json!({})),
        };
        assert!(
            record.no_failures(),
            "a huge M2-Pose read must never trip no_failures"
        );
    }

    /// Hard-law control (Owner ruling 2026-12-08): the CAS
    /// comparison readout contributes no verdict in either
    /// direction, at any magnitude. An absurd CAS read on a
    /// record whose judged gates all pass leaves the record
    /// passing; a perfect CAS read on a record whose M2-Cov
    /// gate failed leaves it failed. The entry itself is
    /// `not-run`, names itself a comparison in its first
    /// words, and its measurements carry the
    /// comparison-not-a-gate role marker.
    #[test]
    fn m2_cas_comparison_never_contributes_a_verdict() {
        let absurd = CasChamferMeasurement {
            chamfer: 0.9,
            mean_pred_to_ref: 0.9,
            mean_ref_to_pred: 0.9,
            p95_ref_to_pred: 1.4,
            precision: 0.0,
            recall: 0.0,
            fscore: 0.0,
            query_count: 8192,
            target_count: 262_144,
        };
        let entry = report_m2_cas_comparison(&absurd);
        assert_eq!(entry.status, "not-run");
        assert!(
            entry.detail.starts_with("COMPARISON ONLY"),
            "detail must name the separation first: {}",
            entry.detail
        );
        assert!(
            entry.detail.contains("not commensurate"),
            "detail must carry the caution: {}",
            entry.detail
        );
        assert_eq!(
            entry.measurements.get("role").and_then(Value::as_str),
            Some("comparison-not-a-gate")
        );
        let record_with = |m2_coverage: GateEntry| GateRecord {
            artefact_sha256: "control".to_string(),
            correspondence: CorrespondenceProvenance::not_named(),
            thresholds_from_measured_distribution: true,
            m0_certificates: GateEntry::not_run("control"),
            m1_ceiling: GateEntry::pass("control".to_string(), json!({})),
            m1_fidelity: GateEntry::pass("control".to_string(), json!({})),
            m2_coverage,
            m2_pose: GateEntry::not_run("control"),
            m2_cas_comparison: report_m2_cas_comparison(&absurd),
            m3_deformation: GateEntry::pass("control".to_string(), json!({})),
            m3w_weight_refinement: GateEntry::not_run("control"),
            m4_export_census: GateEntry::pass("control".to_string(), json!({})),
            m5_determinism: GateEntry::pass("control".to_string(), json!({})),
        };
        assert!(
            record_with(GateEntry::pass("control".to_string(), json!({}))).no_failures(),
            "an absurd CAS read must not fail a passing record"
        );
        assert!(
            !record_with(GateEntry::fail("control".to_string(), json!({}))).no_failures(),
            "a CAS read must not rescue a failing M2-Cov gate"
        );
    }
}
