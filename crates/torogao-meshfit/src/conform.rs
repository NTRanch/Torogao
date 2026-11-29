//! Proportion-locked conform (Phase 2 step 4, T-3).
//!
//! The conform the backwards chain demands: the shipped
//! topology is the admitted rig's body; its shape is pulled
//! toward the donor ONLY where the donor is allowed to speak.
//! Vertices in regions the D-1 disposition made a dimension
//! source — and unbanded volume vertices — move to the donor's
//! nearest surface point; vertices in locked or
//! instrument-excluded regions keep the rig's positions
//! exactly, so identity dimensions come from the lock, never
//! from the donor. Pre-alignment is numeric and recorded
//! (Wrap W-2): the donor is translated to the rig's bounds
//! origin and uniformly scaled to the rig's height before any
//! vertex moves.
//!
//! Execution form: this in-crate implementation is the
//! crate's conform for per-character runs (the Blender stage
//! remains the canonical route's). The donor is a dense
//! generator mesh (millions of vertices), so nearest-*vertex*
//! on a deterministically decimated donor set approximates
//! nearest-surface well; the decimation stride is recorded in
//! the conform record, never hidden. Normals are carried from
//! the rig unchanged (recorded — a downstream stage that
//! needs exact normals recomputes them; the gate battery
//! measures positions, silhouettes, and deformation, none of
//! which read the stored normals).

use serde::Serialize;

use crate::geom::{self, PrimitiveData};
use crate::regions::{Region, RegionDisposition, RegionSource};
use crate::spatial::{POINT_COUNT_MAX, PointGrid};
use crate::targetset::TargetSet;

/// Height-fraction half-band for the shoulder region.
pub const SHOULDER_BAND_H: f32 = 0.03;
/// Height-fraction half-band for the bust region.
pub const BUST_BAND_H: f32 = 0.05;
/// Height-fraction half-band for the hip region.
pub const HIP_BAND_H: f32 = 0.06;
/// Height-fraction half-band for the waist region.
pub const WAIST_BAND_H: f32 = 0.05;

/// The conform's measured record.
#[derive(Debug, Clone, Serialize)]
pub struct ConformRecord {
    /// W-2 pre-alignment scale applied to the donor.
    pub applied_scale: f32,
    /// Donor vertices before decimation.
    pub donor_vertices: usize,
    /// Decimation stride applied to the donor point set (1 =
    /// none). The set is capped at the spatial budget.
    pub donor_stride: usize,
    /// Vertices that moved to the donor surface.
    pub moved_vertices: usize,
    /// Vertices held at the rig's positions by the lock.
    pub locked_vertices: usize,
    /// Mean move distance over moved vertices (rig units).
    pub mean_move_distance: f32,
    /// Largest move distance (rig units).
    pub max_move_distance: f32,
}

fn joint_fraction(set: &TargetSet, suffix: &str) -> Option<f32> {
    set.joints
        .iter()
        .find(|joint| joint.name == suffix || joint.name.ends_with(&format!(":{suffix}")))
        .map(|joint| joint.height_fraction)
}

/// The region a height fraction falls in, by band priority
/// (head > hip > bust > shoulder > waist — the most
/// identity-critical band wins an overlap). `None` = unbanded
/// volume.
fn region_at(fraction: f32, set: &TargetSet) -> Option<Region> {
    let within = |centre: Option<f32>, half_band: f32| {
        centre.is_some_and(|c| (fraction - c).abs() <= half_band)
    };
    if joint_fraction(set, "Neck").is_some_and(|neck| fraction >= neck) {
        return Some(Region::Head);
    }
    if within(joint_fraction(set, "Hips"), HIP_BAND_H) {
        return Some(Region::Hip);
    }
    if within(joint_fraction(set, "Spine2"), BUST_BAND_H) {
        return Some(Region::Bust);
    }
    let shoulder = match (
        joint_fraction(set, "LeftShoulder"),
        joint_fraction(set, "RightShoulder"),
    ) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if within(shoulder, SHOULDER_BAND_H) {
        return Some(Region::Shoulder);
    }
    if within(joint_fraction(set, "Spine"), WAIST_BAND_H) {
        return Some(Region::WaistHeight);
    }
    None
}

fn source_for(regions: &[RegionDisposition], region: Region) -> RegionSource {
    regions
        .iter()
        .find(|row| row.region == region)
        .map(|row| row.source)
        .unwrap_or(RegionSource::LockOnly)
}

/// Run the proportion-locked conform: rig body topology and
/// locked dimensions, donor volume where permitted.
///
/// `donor` is the donor's body part in its native space; it is
/// pre-aligned onto the rig's bounds internally (W-2) and the
/// applied scale is returned in the record.
pub fn proportion_locked_conform(
    rig_body: &PrimitiveData,
    donor: &PrimitiveData,
    set: &TargetSet,
    regions: &[RegionDisposition],
) -> (PrimitiveData, ConformRecord) {
    let (rig_min, rig_max) = geom::bounds(&rig_body.positions);
    let rig_height = (rig_max[1] - rig_min[1]).max(1e-9);
    let (donor_min, donor_max) = geom::bounds(&donor.positions);
    let donor_height = (donor_max[1] - donor_min[1]).max(1e-9);
    let applied_scale = rig_height / donor_height;
    let aligned: Vec<[f32; 3]> = donor
        .positions
        .iter()
        .map(|point| {
            [
                rig_min[0] + (point[0] - donor_min[0]) * applied_scale,
                rig_min[1] + (point[1] - donor_min[1]) * applied_scale,
                rig_min[2] + (point[2] - donor_min[2]) * applied_scale,
            ]
        })
        .collect();
    // Deterministic decimation to the spatial budget: a fixed
    // stride over document order (no sampling randomness — the
    // twin-run must see the same set).
    let donor_stride = donor.positions.len().div_ceil(POINT_COUNT_MAX).max(1);
    let point_set: Vec<[f32; 3]> = aligned.iter().step_by(donor_stride).copied().collect();
    let grid = PointGrid::new(&point_set);

    let mut positions = Vec::with_capacity(rig_body.positions.len());
    let mut moved = 0usize;
    let mut locked = 0usize;
    let mut move_sum = 0.0f32;
    let mut move_max = 0.0f32;
    for vertex in &rig_body.positions {
        let fraction = (vertex[1] - rig_min[1]) / rig_height;
        let follows_donor = match region_at(fraction, set) {
            None => true, // unbanded volume: the donor speaks
            Some(region) => source_for(regions, region) == RegionSource::DimensionSource,
        };
        if follows_donor {
            let (index, distance) = grid.nearest(*vertex);
            positions.push(point_set[index as usize]);
            moved += 1;
            move_sum += distance;
            move_max = move_max.max(distance);
        } else {
            positions.push(*vertex);
            locked += 1;
        }
    }
    let record = ConformRecord {
        applied_scale,
        donor_vertices: donor.positions.len(),
        donor_stride,
        moved_vertices: moved,
        locked_vertices: locked,
        mean_move_distance: if moved > 0 {
            move_sum / moved as f32
        } else {
            0.0
        },
        max_move_distance: move_max,
    };
    let conformed = PrimitiveData {
        positions,
        normals: rig_body.normals.clone(),
        uvs: rig_body.uvs.clone(),
        indices: rig_body.indices.clone(),
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    (conformed, record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regions::RegionSource;
    use crate::targetset::TargetSet;
    use crate::test_fixtures::ring_box;

    fn set_with_bands() -> TargetSet {
        // Fractions chosen so the ring box's rings land in
        // known bands: hips 0.54, spine 0.58, spine2 0.72,
        // neck 0.84, shoulders 0.82.
        let joint = |name: &str, fraction: f32| crate::targetset::TargetJoint {
            name: name.to_string(),
            parent: None,
            world_position: [0.0, fraction * 1.75, 0.0],
            height_fraction: fraction,
        };
        TargetSet {
            name: "test".to_string(),
            source_sha256: "sha256:test".to_string(),
            positions_measured: true,
            joint_name_prefix: None,
            joints: vec![
                joint("Hips", 0.54),
                joint("Spine", 0.58),
                joint("Spine2", 0.72),
                joint("LeftShoulder", 0.82),
                joint("RightShoulder", 0.82),
                joint("Neck", 0.84),
            ],
            morph_parts: Vec::new(),
            height: 1.75,
            bounds_min: [0.0, 0.0, 0.0],
        }
    }

    fn disposition(region: Region, source: RegionSource) -> RegionDisposition {
        RegionDisposition {
            region,
            source,
            stage1_delta_h: None,
            stage2_delta_h: None,
            basis: "test".to_string(),
        }
    }

    #[test]
    fn locked_regions_hold_and_source_regions_move() {
        // Rig: narrow ring box. Donor: same height, 50% wider.
        let (rig_positions, rig_indices) = ring_box(0.40, 1.75, 0.25, 9);
        let (donor_positions, donor_indices) = ring_box(0.60, 1.75, 0.25, 9);
        let rig = PrimitiveData {
            positions: rig_positions.clone(),
            normals: None,
            uvs: None,
            indices: rig_indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        let donor = PrimitiveData {
            positions: donor_positions,
            normals: None,
            uvs: None,
            indices: donor_indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        };
        // Bust is a dimension source; hip is locked.
        let regions = vec![
            disposition(Region::Bust, RegionSource::DimensionSource),
            disposition(Region::Hip, RegionSource::LockOnly),
            disposition(Region::Shoulder, RegionSource::LockOnly),
            disposition(Region::WaistHeight, RegionSource::LockOnly),
            disposition(Region::Head, RegionSource::LockOnly),
        ];
        let (conformed, record) =
            proportion_locked_conform(&rig, &donor, &set_with_bands(), &regions);
        assert!(
            record.moved_vertices > 0,
            "some vertices must follow the donor"
        );
        assert!(
            record.locked_vertices > 0,
            "some vertices must hold the lock"
        );
        // A vertex at the hip band (ring at y = 0.54*1.75 =
        // ring 4 of 8 intervals... rings sit at k/8*1.75; the
        // ring nearest the hip fraction keeps its rig x.
        for (before, after) in rig_positions.iter().zip(conformed.positions.iter()) {
            let fraction = before[1] / 1.75;
            if (fraction - 0.54).abs() <= HIP_BAND_H && fraction < 0.58 - WAIST_BAND_H {
                assert_eq!(before, after, "hip-band vertex at {fraction} must not move");
            }
        }
        // A bust-band vertex on the +x face moves outward
        // toward the wider donor.
        let bust_moved =
            rig_positions
                .iter()
                .zip(conformed.positions.iter())
                .any(|(before, after)| {
                    let fraction = before[1] / 1.75;
                    (fraction - 0.72).abs() <= BUST_BAND_H
                        && before[0] > 0.19
                        && after[0] > before[0] + 0.05
                });
        assert!(bust_moved, "bust-band vertices must follow the donor");
    }
}
