//! M1-C — the donor ceiling diagnostic, formalized as a
//! mandatory pre-conform stage (Owner ruling, 2026-11-30).
//!
//! Before any conform runs, the donor body is placed in the
//! rig's frame — under its body-composition registration when
//! separated, under the bounds-min pre-alignment (Wrap W-2)
//! otherwise — and read against the rig body with the ALIGNED
//! identity instrument ([`crate::measure::measure_identity_aligned`]):
//! the candidate is not re-seated, so the read is the donor's
//! own best agreement with the rig — its ceiling. The result
//! is judged against the ratified S1 screen floors
//! ([`crate::regions`]: front/back ≥ 0.65, side ≥ 0.40) and
//! recorded as a [`CeilingRecord`] bound to the donor by the
//! geometry hash of the aligned donor body (the Wrap W-5
//! idiom: any edit to the geometry invalidates the record).
//!
//! The conform entry points ([`crate::conform`]) refuse to
//! run without a record that (a) binds to the exact donor
//! geometry they were handed and (b) accepted. This module is
//! the practice the Umbra RRS run executed by hand on
//! 2026-11-29 (ceiling diagnostic first, screen refusal at S1)
//! made into gate code.
//!
//! Provenance of the floors, per estate rule 4: the screen
//! floors derive from a single like-for-like sample (n=1,
//! Lana C3) and were ratified as derived on 2026-11-29; the
//! Umbra run supplied the second distribution (lower, with
//! the opposite divergence sign — scatter, not bias), and the
//! 2026-11-30 ruling kept the floors and moved them here.

use serde::{Deserialize, Serialize};

use crate::error::{MeshfitError, Result};
use crate::geom;
use crate::hash::geometry_hash;
use crate::measure::{self, IdentityMeasurement};
use crate::regions::{
    SCREEN_IOU_BACK_MIN, SCREEN_IOU_FRONT_MIN, SCREEN_IOU_SIDE_MIN, screen_donor,
};

/// The record format identifier.
pub const CEILING_FORMAT: &str = "meshfit-ceiling/1";

/// The M1-C record: one donor's ceiling diagnostic, frozen.
/// Serializable so a run's provenance can carry it (the CLI
/// writes it to a file; the conform and the pipeline read it
/// back and verify the binding before trusting it).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CeilingRecord {
    /// Record format identifier ([`CEILING_FORMAT`]).
    pub format: String,
    /// S0 freeze hash of the donor artefact the diagnostic
    /// was measured from.
    pub donor_sha256: String,
    /// S0 freeze hash of the rig (the admitted target) the
    /// donor was read against.
    pub rig_sha256: String,
    /// Geometry hash (Wrap W-5) of the donor body IN THE
    /// ALIGNED FRAME the diagnostic read — post-registration
    /// or post-bounds-min positions, with the donor body's
    /// own indices. The conform recomputes the same frame
    /// from the same inputs and refuses on any mismatch.
    pub donor_body_geometry_hash: String,
    /// The measurement basis, in plain words: which frame
    /// the donor body was read in.
    pub basis: String,
    /// Front-view aligned IoU (donor body vs rig body).
    pub front_iou: f32,
    /// Side-view aligned IoU.
    pub side_iou: f32,
    /// Back-view aligned IoU.
    pub back_iou: f32,
    /// The ratified screen floors the read was judged
    /// against (front / side / back), carried so a record
    /// never has to be re-derived to be audited.
    pub floor_front: f32,
    /// Side floor (see `floor_front`).
    pub floor_side: f32,
    /// Back floor (see `floor_front`).
    pub floor_back: f32,
    /// The screen verdict: true = the donor may be conformed;
    /// false = refused at M1-C, never conformed (the D-1
    /// rule).
    pub accepted: bool,
}

impl CeilingRecord {
    /// Measure the ceiling of an already-aligned donor body
    /// against the rig body and judge it. `aligned_donor_body`
    /// is the donor body's positions in the rig's frame (the
    /// caller applied the registration or the bounds-min
    /// pre-alignment); `basis` names that frame in plain
    /// words.
    pub fn measure(
        rig_body: (&[[f32; 3]], &[u32]),
        aligned_donor_body: (&[[f32; 3]], &[u32]),
        donor_sha256: &str,
        rig_sha256: &str,
        basis: String,
    ) -> CeilingRecord {
        let read: IdentityMeasurement =
            measure::measure_identity_aligned(aligned_donor_body, rig_body, &[]);
        let screen = screen_donor(read.front_iou, read.back_iou, read.side_iou);
        CeilingRecord {
            format: CEILING_FORMAT.to_string(),
            donor_sha256: donor_sha256.to_string(),
            rig_sha256: rig_sha256.to_string(),
            donor_body_geometry_hash: geometry_hash(aligned_donor_body.0, aligned_donor_body.1),
            basis,
            front_iou: read.front_iou,
            side_iou: read.side_iou,
            back_iou: read.back_iou,
            floor_front: SCREEN_IOU_FRONT_MIN,
            floor_side: SCREEN_IOU_SIDE_MIN,
            floor_back: SCREEN_IOU_BACK_MIN,
            accepted: screen.accepted,
        }
    }

    /// Measure on the legacy frame: the donor body under the
    /// bounds-min pre-alignment (Wrap W-2) — the same
    /// alignment [`crate::conform::proportion_locked_conform`]
    /// applies internally, so a record produced here binds to
    /// that conform by construction.
    pub fn measure_bounds_min(
        rig_body: (&[[f32; 3]], &[u32]),
        donor_body: (&[[f32; 3]], &[u32]),
        donor_sha256: &str,
        rig_sha256: &str,
    ) -> CeilingRecord {
        let (aligned, _scale) = align_bounds_min(rig_body, donor_body);
        CeilingRecord::measure(
            rig_body,
            (&aligned, donor_body.1),
            donor_sha256,
            rig_sha256,
            "donor body under bounds-min pre-alignment (Wrap W-2); aligned read — \
             candidate not re-seated"
                .to_string(),
        )
    }

    /// Measure on the Phase 4 frame: the donor body under its
    /// body-composition registration — the same alignment
    /// [`crate::conform::proportion_locked_conform_registered`]
    /// applies internally.
    pub fn measure_registered(
        rig_body: (&[[f32; 3]], &[u32]),
        donor_body: (&[[f32; 3]], &[u32]),
        registration: &crate::register::RegistrationRecord,
        donor_sha256: &str,
        rig_sha256: &str,
    ) -> CeilingRecord {
        let aligned: Vec<[f32; 3]> = donor_body
            .0
            .iter()
            .map(|point| registration.apply(*point))
            .collect();
        CeilingRecord::measure(
            rig_body,
            (&aligned, donor_body.1),
            donor_sha256,
            rig_sha256,
            format!(
                "registered donor body under {}; aligned read — candidate not re-seated",
                registration.method
            ),
        )
    }

    /// The conform gate: verify this record against the
    /// aligned donor body a conform entry point is about to
    /// consume. Refuses (typed, by name) when the record was
    /// measured on different geometry — the hash binding —
    /// or when the screen refused this donor.
    pub fn verify_for_conform(&self, aligned_donor_body: (&[[f32; 3]], &[u32])) -> Result<()> {
        let actual = geometry_hash(aligned_donor_body.0, aligned_donor_body.1);
        if actual != self.donor_body_geometry_hash {
            return Err(MeshfitError::CeilingMismatch {
                expected: self.donor_body_geometry_hash.clone(),
                actual,
            });
        }
        if !self.accepted {
            return Err(MeshfitError::CeilingRefused {
                front_iou: self.front_iou,
                side_iou: self.side_iou,
                back_iou: self.back_iou,
            });
        }
        Ok(())
    }

    /// The pipeline-entry binding: a record carried with a
    /// run must name that run's frozen donor and rig, and
    /// must have accepted — a screen-rejected donor never
    /// reaches S2–S6 through the pipeline either. (The
    /// geometry-hash binding is verified at the conform,
    /// where the aligned geometry exists.)
    pub fn verify_for_run(&self, donor_sha256: &str, rig_sha256: &str) -> Result<()> {
        if self.donor_sha256 != donor_sha256 || self.rig_sha256 != rig_sha256 {
            return Err(MeshfitError::CeilingMismatch {
                expected: format!("donor {} / rig {}", self.donor_sha256, self.rig_sha256),
                actual: format!("donor {donor_sha256} / rig {rig_sha256}"),
            });
        }
        if !self.accepted {
            return Err(MeshfitError::CeilingRefused {
                front_iou: self.front_iou,
                side_iou: self.side_iou,
                back_iou: self.back_iou,
            });
        }
        Ok(())
    }
}

/// The bounds-min pre-alignment (Wrap W-2): translate the
/// donor's bounds minimum onto the rig's and scale uniformly
/// by the height ratio. Returns the aligned positions and
/// the applied scale. This is the exact alignment the legacy
/// conform applies — one implementation, shared by the
/// diagnostic and the conform, so a record measured here
/// binds to the conform by construction.
pub fn align_bounds_min(
    rig_body: (&[[f32; 3]], &[u32]),
    donor_body: (&[[f32; 3]], &[u32]),
) -> (Vec<[f32; 3]>, f32) {
    let (rig_min, rig_max) = geom::bounds(rig_body.0);
    let rig_height = (rig_max[1] - rig_min[1]).max(1e-9);
    let (donor_min, donor_max) = geom::bounds(donor_body.0);
    let donor_height = (donor_max[1] - donor_min[1]).max(1e-9);
    let applied_scale = rig_height / donor_height;
    let aligned = donor_body
        .0
        .iter()
        .map(|point| {
            [
                rig_min[0] + (point[0] - donor_min[0]) * applied_scale,
                rig_min[1] + (point[1] - donor_min[1]) * applied_scale,
                rig_min[2] + (point[2] - donor_min[2]) * applied_scale,
            ]
        })
        .collect();
    (aligned, applied_scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::box_mesh;

    #[test]
    fn identical_donor_ceiling_is_accepted_and_verifies() {
        // Positive control (known-good synthetic): a donor
        // identical to the rig reads IoU 1.0 on every view,
        // the screen accepts, and the record verifies against
        // the aligned geometry the conform would consume.
        let (positions, indices) = box_mesh([0.5, 1.75, 0.3]);
        let record = CeilingRecord::measure_bounds_min(
            (&positions, &indices),
            (&positions, &indices),
            "sha256:donor",
            "sha256:rig",
        );
        assert!(record.front_iou > 0.999, "front {}", record.front_iou);
        assert!(record.side_iou > 0.999);
        assert!(record.back_iou > 0.999);
        assert!(record.accepted);
        let (aligned, _scale) = align_bounds_min((&positions, &indices), (&positions, &indices));
        record
            .verify_for_conform((&aligned, &indices))
            .expect("the record binds to its own donor");
    }

    #[test]
    fn narrow_donor_ceiling_is_refused_by_name() {
        // Positive control (known-bad ceiling): a donor at
        // ~52% of the rig's width and depth — the Umbra
        // donor's measured shape of failure (0.519 front) —
        // reads ~0.52 front/back, fails the 0.65 screen
        // floors, and the conform gate refuses it by name.
        let (rig, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (donor, _) = box_mesh([0.26, 1.75, 0.156]);
        let record = CeilingRecord::measure_bounds_min(
            (&rig, &indices),
            (&donor, &indices),
            "sha256:donor",
            "sha256:rig",
        );
        assert!(
            (record.front_iou - 0.52).abs() < 0.03,
            "front {} vs planted 0.52",
            record.front_iou
        );
        assert!(!record.accepted, "a 0.52 ceiling must not accept");
        let (aligned, _scale) = align_bounds_min((&rig, &indices), (&donor, &indices));
        let refused = record.verify_for_conform((&aligned, &indices)).err();
        assert!(
            matches!(refused, Some(MeshfitError::CeilingRefused { .. })),
            "the conform gate must refuse by name, got {refused:?}"
        );
    }

    #[test]
    fn record_for_another_donor_is_a_mismatch_not_a_pass() {
        // The hash binding: a record measured on donor A,
        // presented to a conform of donor B, refuses as a
        // mismatch — a good record never launders a
        // different donor.
        let (rig, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (donor_a, _) = box_mesh([0.5, 1.75, 0.3]);
        let (donor_b, _) = box_mesh([0.45, 1.75, 0.3]);
        let record = CeilingRecord::measure_bounds_min(
            (&rig, &indices),
            (&donor_a, &indices),
            "sha256:donor",
            "sha256:rig",
        );
        assert!(record.accepted);
        let (aligned_b, _scale) = align_bounds_min((&rig, &indices), (&donor_b, &indices));
        let refused = record.verify_for_conform((&aligned_b, &indices)).err();
        assert!(
            matches!(refused, Some(MeshfitError::CeilingMismatch { .. })),
            "a foreign record must mismatch, got {refused:?}"
        );
    }
}
