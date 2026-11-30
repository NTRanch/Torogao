//! Per-region donor disposition (Phase 2 step 4) under the
//! RATIFIED D-1 floors (Owner, 2026-11-29 15:13 PT; derivation
//! in the like-for-like record, `LIKE-FOR-LIKE.md`).
//!
//! Two questions, kept separate so a weak donor can never
//! launder a weak model:
//! 1. The whole-silhouette **screen**: may this donor be used
//!    at all? Front/back IoU ≥ 0.65, side IoU ≥ 0.40 (donor vs
//!    destination rig, best rigid alignment).
//! 2. The **two-stage per-region rule**: a region may serve as
//!    a *dimension source* in the conform only if (stage 1) the
//!    intake view's own fraction at that region is within
//!    0.03 H of the rig's AND (stage 2) the donor's fraction is
//!    within the region's floor of the rig's — shoulder
//!    |Δ| ≤ 0.05 H, bust |Δ| ≤ 0.04 H. Hip carries NO floor and
//!    is rejected as a dimension source outright (the C3 intake
//!    view itself diverges there); waist-height and head-units
//!    are instrument-excluded (no floor, never a source).
//!
//! Provenance, recorded beside the numbers per rule 4: the
//! floors derive from a single like-for-like sample (n=1) and
//! were ratified as derived; re-derivation is owed when a
//! second donor distribution exists. A region with no stage-1
//! evidence is LockOnly — absence of evidence is not a pass.

use serde::{Deserialize, Serialize};

use crate::measure::ProportionMeasurement;

/// Ratified whole-silhouette screen: front IoU floor.
pub const SCREEN_IOU_FRONT_MIN: f32 = 0.65;
/// Ratified whole-silhouette screen: back IoU floor.
pub const SCREEN_IOU_BACK_MIN: f32 = 0.65;
/// Ratified whole-silhouette screen: side IoU floor.
pub const SCREEN_IOU_SIDE_MIN: f32 = 0.40;
/// Ratified stage-1 tolerance: intake view vs rig, in height
/// fractions.
pub const STAGE1_TOLERANCE_H: f32 = 0.03;
/// Ratified stage-2 floor for the shoulder region, in H.
pub const SHOULDER_FLOOR_H: f32 = 0.05;
/// Ratified stage-2 floor for the bust region, in H.
pub const BUST_FLOOR_H: f32 = 0.04;

/// A body region the disposition rules on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Region {
    /// Shoulder width band.
    Shoulder,
    /// Bust width band.
    Bust,
    /// Hip width band.
    Hip,
    /// Waist height.
    WaistHeight,
    /// Head / head-units.
    Head,
}

/// Whether a region's dimensions may come from the donor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RegionSource {
    /// The donor passed both stages: its dimensions at this
    /// region may drive the conform.
    DimensionSource,
    /// Dimensions come from the identity lock / rig under
    /// proportion-locked conform.
    LockOnly,
    /// The instrument cannot separate signal at this region on
    /// this donor class; the region is never a source.
    InstrumentExcluded,
}

/// One region's disposition, with its evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionDisposition {
    /// The region.
    pub region: Region,
    /// The ruling.
    pub source: RegionSource,
    /// Stage-1 delta (intake view vs rig, H), when measured.
    pub stage1_delta_h: Option<f32>,
    /// Stage-2 delta (donor vs rig, H), when measured.
    pub stage2_delta_h: Option<f32>,
    /// The basis, in plain words.
    pub basis: String,
}

/// Stage-1 evidence: the intake view's own per-region deltas
/// against the rig (H). `None` = not measured for that region.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewStage1 {
    /// Shoulder stage-1 delta.
    pub shoulder: Option<f32>,
    /// Bust stage-1 delta.
    pub bust: Option<f32>,
    /// Hip stage-1 delta.
    pub hip: Option<f32>,
}

/// The whole-silhouette donor screen result.
#[derive(Debug, Clone, Serialize)]
pub struct DonorScreen {
    /// Front IoU (donor vs rig).
    pub front_iou: f32,
    /// Back IoU.
    pub back_iou: f32,
    /// Side IoU.
    pub side_iou: f32,
    /// True when every view clears its ratified floor.
    pub accepted: bool,
}

/// Judge the whole-silhouette screen against the ratified
/// floors.
pub fn screen_donor(front_iou: f32, back_iou: f32, side_iou: f32) -> DonorScreen {
    DonorScreen {
        front_iou,
        back_iou,
        side_iou,
        accepted: front_iou >= SCREEN_IOU_FRONT_MIN
            && back_iou >= SCREEN_IOU_BACK_MIN
            && side_iou >= SCREEN_IOU_SIDE_MIN,
    }
}

fn two_stage(
    region: Region,
    stage1: Option<f32>,
    stage2: Option<f32>,
    floor_h: f32,
) -> RegionDisposition {
    let stage2_delta = stage2;
    match (stage1, stage2) {
        (Some(view), Some(donor)) => {
            if view.abs() > STAGE1_TOLERANCE_H {
                RegionDisposition {
                    region,
                    source: RegionSource::LockOnly,
                    stage1_delta_h: stage1,
                    stage2_delta_h: stage2_delta,
                    basis: format!(
                        "stage 1 fails: intake view diverges {view:+.3} H at this \
                         region (tolerance {:.2} H); dimensions come from the lock",
                        STAGE1_TOLERANCE_H
                    ),
                }
            } else if donor.abs() > floor_h {
                RegionDisposition {
                    region,
                    source: RegionSource::LockOnly,
                    stage1_delta_h: stage1,
                    stage2_delta_h: stage2_delta,
                    basis: format!(
                        "stage 2 fails: donor diverges {donor:+.3} H at this region \
                         (floor {floor_h:.2} H); dimensions come from the lock"
                    ),
                }
            } else {
                RegionDisposition {
                    region,
                    source: RegionSource::DimensionSource,
                    stage1_delta_h: stage1,
                    stage2_delta_h: stage2_delta,
                    basis: format!(
                        "both stages pass (view {view:+.3} H within {:.2}; donor \
                         {donor:+.3} H within floor {floor_h:.2})",
                        STAGE1_TOLERANCE_H
                    ),
                }
            }
        }
        _ => RegionDisposition {
            region,
            source: RegionSource::LockOnly,
            stage1_delta_h: stage1,
            stage2_delta_h: stage2_delta,
            basis: "stage-1 or stage-2 evidence missing; absence of evidence is \
                    not a pass — dimensions come from the lock"
                .to_string(),
        },
    }
}

/// Rule on every region for one donor, from its measured
/// proportion table and the intake view's stage-1 evidence.
pub fn disposition_regions(
    proportions: &ProportionMeasurement,
    stage1: &ViewStage1,
) -> Vec<RegionDisposition> {
    vec![
        two_stage(
            Region::Shoulder,
            stage1.shoulder,
            Some(proportions.shoulder_width.delta),
            SHOULDER_FLOOR_H,
        ),
        two_stage(
            Region::Bust,
            stage1.bust,
            Some(proportions.bust_width.delta),
            BUST_FLOOR_H,
        ),
        RegionDisposition {
            region: Region::Hip,
            source: RegionSource::LockOnly,
            stage1_delta_h: stage1.hip,
            stage2_delta_h: Some(proportions.hip_width.delta),
            basis: "no floor ratified: hip is rejected as a dimension source \
                    outright — the intake view itself diverges at stage 1; hip \
                    dimensions come from the lock/rig under proportion-locked \
                    conform"
                .to_string(),
        },
        RegionDisposition {
            region: Region::WaistHeight,
            source: RegionSource::InstrumentExcluded,
            stage1_delta_h: None,
            stage2_delta_h: Some(proportions.waist_height_fraction.delta),
            basis: "instrument-excluded by the ratified rule: the waist argmin \
                    cannot separate signal on TRELLIS donors"
                .to_string(),
        },
        RegionDisposition {
            region: Region::Head,
            source: RegionSource::InstrumentExcluded,
            stage1_delta_h: None,
            stage2_delta_h: Some(proportions.total_height_head_units.delta),
            basis: "instrument-excluded by the ratified rule: the donor front \
                    profile carries no neckline, so head-units are an artefact"
                .to_string(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{FailureSite, ProportionDelta};

    fn proportions(shoulder: f32, bust: f32, hip: f32) -> ProportionMeasurement {
        let delta = |d: f32| ProportionDelta {
            reference: 0.3,
            candidate: 0.3 + d,
            delta: d,
            delta_rel_pct: None,
        };
        let site = FailureSite {
            mean_delta: 0.0,
            max_abs_delta: 0.0,
            band: [0.0, 0.1],
        };
        ProportionMeasurement {
            shoulder_width: delta(shoulder),
            hip_width: delta(hip),
            bust_width: delta(bust),
            waist_height_fraction: delta(0.08),
            total_height_head_units: delta(7.0),
            neckline_fraction: delta(0.09),
            hair_mass: site.clone(),
            bust_site: site.clone(),
            hands_site: site.clone(),
            feet_site: site,
        }
    }

    #[test]
    fn c3_donor_dispositions_match_the_ratified_reading() {
        // The like-for-like record's own numbers: view stage-1
        // shoulder +0.002 / bust +0.082 / hip +0.114; donor
        // stage-2 shoulder -0.032 / bust +0.023 / hip +0.114.
        let stage1 = ViewStage1 {
            shoulder: Some(0.002),
            bust: Some(0.082),
            hip: Some(0.114),
        };
        let rows = disposition_regions(&proportions(-0.032, 0.023, 0.114), &stage1);
        let by = |region: Region| rows.iter().find(|row| row.region == region).unwrap().source;
        assert_eq!(by(Region::Shoulder), RegionSource::DimensionSource);
        // Bust passes stage 2 but its VIEW fails stage 1 — the
        // ratified rule rejects it as a source for C3 donors.
        assert_eq!(by(Region::Bust), RegionSource::LockOnly);
        assert_eq!(by(Region::Hip), RegionSource::LockOnly);
        assert_eq!(by(Region::WaistHeight), RegionSource::InstrumentExcluded);
        assert_eq!(by(Region::Head), RegionSource::InstrumentExcluded);
    }

    #[test]
    fn missing_stage1_evidence_locks_the_region() {
        let rows = disposition_regions(&proportions(0.0, 0.0, 0.0), &ViewStage1::default());
        let shoulder = rows
            .iter()
            .find(|row| row.region == Region::Shoulder)
            .unwrap();
        assert_eq!(shoulder.source, RegionSource::LockOnly);
    }

    #[test]
    fn screen_uses_the_ratified_floors() {
        // The C3 donor's measured screen: 0.697 / 0.697 / 0.457.
        assert!(screen_donor(0.697, 0.697, 0.457).accepted);
        // The first (posed-panel) donor: 0.565 / 0.565 / 0.5075.
        assert!(!screen_donor(0.565, 0.565, 0.5075).accepted);
    }
}
