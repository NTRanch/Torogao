//! Proportion-locked conform (Phase 2 step 4, T-3;
//! transfer replaced in Phase 3).
//!
//! The conform the backwards chain demands: the shipped
//! topology is the admitted rig's body; its shape is pulled
//! toward the donor ONLY where the donor is allowed to
//! speak. Vertices in regions the D-1 disposition made a
//! dimension source — and unbanded volume vertices — move
//! to the donor surface; vertices in locked or
//! instrument-excluded regions keep the rig's positions
//! exactly (bit-identical), so identity dimensions come
//! from the lock, never from the donor. Pre-alignment is
//! numeric and recorded (Wrap W-2): the donor is translated
//! to the rig's bounds origin and uniformly scaled to the
//! rig's height before any vertex moves.
//!
//! Transfer (Phase 3): each movable vertex projects to the
//! closest point on the donor's actual triangle surface
//! whose patch orientation is compatible with the rig
//! vertex's own normal ([`crate::surface`]). The Phase 2
//! form snapped to the nearest donor *vertex* with no
//! orientation test; on thin limbs whose donor stance is
//! displaced by more than the limb radius, both walls of
//! the limb snapped to the same donor wall and the
//! cross-section collapsed (thin-limb control, measured:
//! thickness 34% of the donor's, ring area 62%, ring torn
//! to 2.06× the donor's width across the midline).
//! Orientation cannot come from the
//! donor's winding — TRELLIS-class exports are unoriented
//! (face normals point outward on ~47% of sampled C3 donor
//! faces) — so the surface module estimates outward
//! direction from the local point distribution. A vertex
//! with no compatible surface point inside the search
//! radius is NOT snapped to anything: it keeps the rig's
//! position and is counted, per region, in the conform
//! record. Degradation is reported, never silent.
//!
//! Execution form: this in-crate implementation is the
//! crate's conform for per-character runs (the Blender stage
//! remains the canonical route's). Normals are carried from
//! the rig unchanged (recorded — a downstream stage that
//! needs exact normals recomputes them; the gate battery
//! measures positions, silhouettes, and deformation, none of
//! which read the stored normals).

use serde::Serialize;

use crate::ceiling::CeilingRecord;
use crate::error::Result;
use crate::geom::{self, PrimitiveData};
use crate::regions::{Region, RegionDisposition, RegionSource};
use crate::surface::{FIELD_CELL_M, NormalField, SurfaceIndex};
use crate::targetset::TargetSet;

/// Height-fraction half-band for the shoulder region.
pub const SHOULDER_BAND_H: f32 = 0.03;
/// Height-fraction half-band for the bust region.
pub const BUST_BAND_H: f32 = 0.05;
/// Height-fraction half-band for the hip region.
pub const HIP_BAND_H: f32 = 0.06;
/// Height-fraction half-band for the waist region.
pub const WAIST_BAND_H: f32 = 0.05;

/// Search radius for a movable vertex's projection, as a
/// fraction of the rig's height. Provenance: 1.5× the
/// largest legitimate move the Phase 2 proof recorded on an
/// admitted donor (0.284 m on the 1.6899 m rig = 0.168 H),
/// rounded up. A vertex whose compatible surface lies
/// farther is reported unprojected rather than dragged
/// across the body.
pub const SEARCH_RADIUS_H: f32 = 0.25;

/// Minimum cosine between a donor patch's estimated outward
/// normal and the rig vertex's normal for the patch to be a
/// projection target (cos 45°). Provenance: deformation-
/// transfer correspondence practice rejects opposing-sheet
/// matches by normal cone (the usual range is 45–60°); the
/// tight end is chosen because the wide end measurably lets
/// ±50° shoulder patches steal equator vertices on the
/// thin-limb control (ring area ratio 0.764 at cos 60° vs
/// 0.874 at cos 45°, Phase 3 record) — a design-time choice
/// on the synthetic control, not a per-donor tuning.
pub const MIN_NORMAL_DOT: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Per-vertex budget of surface triangles tested before the
/// search gives up and reports the vertex unprojected.
/// Bounds worst-case query cost on pathological donors;
/// the budget stopping a search is counted in the record.
pub const CANDIDATE_TEST_BUDGET: usize = 4096;

/// Unprojected vertices counted against one region label.
#[derive(Debug, Clone, Serialize)]
pub struct RegionCount {
    /// Region label (the disposition vocabulary), or
    /// `unbanded` for volume outside every band.
    pub region: String,
    /// Vertices that kept the rig position because no
    /// compatible projection existed.
    pub count: usize,
}

/// The conform's measured record.
#[derive(Debug, Clone, Serialize)]
pub struct ConformRecord {
    /// Transfer mechanism identifier.
    pub transfer: String,
    /// Pre-alignment scale applied to the donor.
    pub applied_scale: f32,
    /// Registration that produced the pre-alignment:
    /// "bounds-min (Wrap W-2)" on the legacy path, or the
    /// body-composition method identifier (Phase 4) when the
    /// donor body arrived separated with its registration.
    pub registration_method: String,
    /// The M1-C ceiling reads this conform was gated on
    /// (front aligned IoU of the donor body vs the rig body).
    /// The conform ran only because the record carrying
    /// these reads accepted and bound to this donor.
    pub ceiling_front_iou: f32,
    /// M1-C ceiling side read (see `ceiling_front_iou`).
    pub ceiling_side_iou: f32,
    /// M1-C ceiling back read (see `ceiling_front_iou`).
    pub ceiling_back_iou: f32,
    /// Donor vertices (the full set feeds the surface index
    /// and the normal field; nothing is decimated).
    pub donor_vertices: usize,
    /// Donor triangles in the surface index.
    pub surface_triangles: usize,
    /// Donor triangles excluded from the index (zero-area
    /// or out-of-range), counted at build.
    pub surface_triangles_excluded: usize,
    /// Search radius applied, in rig units.
    pub search_radius: f32,
    /// Normal-compatibility threshold applied.
    pub min_normal_dot: f32,
    /// Vertices that moved to the donor surface.
    pub projected_vertices: usize,
    /// Projected vertices whose patch normal was undefined
    /// at field scale (accepted on distance alone).
    pub field_fallback_vertices: usize,
    /// Vertices held at the rig's positions by the lock.
    pub locked_vertices: usize,
    /// Movable vertices that kept the rig's position
    /// because no compatible projection existed inside the
    /// search radius — reported, never silently snapped.
    pub unprojected_vertices: usize,
    /// The unprojected count split by region.
    pub unprojected_by_region: Vec<RegionCount>,
    /// Unprojected vertices whose search stopped on the
    /// candidate budget rather than exhausting the radius.
    pub budget_exhausted_vertices: usize,
    /// Movable vertices with no usable query normal
    /// (degenerate authored normal and no incident faces):
    /// a subset of the unprojected count.
    pub unnormaled_vertices: usize,
    /// Movable vertices whose query normal came from the
    /// geometric fallback (no usable authored normal).
    pub geometric_normal_vertices: usize,
    /// Mean move distance over projected vertices (rig
    /// units).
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

fn region_label(region: Option<Region>) -> &'static str {
    match region {
        Some(Region::Head) => "head",
        Some(Region::Shoulder) => "shoulder",
        Some(Region::Bust) => "bust",
        Some(Region::WaistHeight) => "waist-height",
        Some(Region::Hip) => "hip",
        None => "unbanded",
    }
}

/// Query normals for the rig body: the authored normal when
/// it is present and non-degenerate, else the area-weighted
/// geometric normal from incident faces (accumulated in
/// document order, so the fallback is deterministic), else
/// `None` — the vertex cannot be projected and is reported.
/// Returns the normals and the count that used the
/// geometric fallback.
fn query_normals(rig_body: &PrimitiveData) -> (Vec<Option<[f32; 3]>>, usize) {
    let count = rig_body.positions.len();
    let mut geometric = vec![[0.0f64; 3]; count];
    for tri in rig_body.indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= count || i1 >= count || i2 >= count {
            continue;
        }
        let (a, b, c) = (
            rig_body.positions[i0],
            rig_body.positions[i1],
            rig_body.positions[i2],
        );
        let u = [
            f64::from(b[0] - a[0]),
            f64::from(b[1] - a[1]),
            f64::from(b[2] - a[2]),
        ];
        let v = [
            f64::from(c[0] - a[0]),
            f64::from(c[1] - a[1]),
            f64::from(c[2] - a[2]),
        ];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for index in [i0, i1, i2] {
            for axis in 0..3 {
                geometric[index][axis] += n[axis];
            }
        }
    }
    let normalize = |raw: [f64; 3]| -> Option<[f32; 3]> {
        let length = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
        if length > 0.0 {
            Some([
                (raw[0] / length) as f32,
                (raw[1] / length) as f32,
                (raw[2] / length) as f32,
            ])
        } else {
            None
        }
    };
    let mut normals = Vec::with_capacity(count);
    let mut fallback_count = 0usize;
    for (index, geo) in geometric.iter().enumerate() {
        let authored = rig_body
            .normals
            .as_ref()
            .and_then(|all| all.get(index))
            .copied()
            .and_then(|n| normalize([f64::from(n[0]), f64::from(n[1]), f64::from(n[2])]));
        match authored {
            Some(normal) => normals.push(Some(normal)),
            None => {
                let fallback = normalize(*geo);
                if fallback.is_some() {
                    fallback_count += 1;
                }
                normals.push(fallback);
            }
        }
    }
    (normals, fallback_count)
}

/// Run the proportion-locked conform: rig body topology and
/// locked dimensions, donor volume where permitted.
///
/// `donor` is the donor's body part in its native space; it
/// is pre-aligned onto the rig's bounds internally (W-2) and
/// the applied scale is returned in the record.
///
/// M1-C gate (mandatory, 2026-11-30): the conform refuses to
/// run without a [`CeilingRecord`] that binds to this donor's
/// aligned geometry and accepted — a screen-rejected donor
/// is never conformed, and the refusal is typed
/// ([`crate::error::MeshfitError::CeilingRefused`] /
/// `CeilingMismatch`).
pub fn proportion_locked_conform(
    rig_body: &PrimitiveData,
    donor: &PrimitiveData,
    set: &TargetSet,
    regions: &[RegionDisposition],
    ceiling: &CeilingRecord,
) -> Result<(PrimitiveData, ConformRecord)> {
    let (aligned, applied_scale) = crate::ceiling::align_bounds_min(
        (&rig_body.positions, &rig_body.indices),
        (&donor.positions, &donor.indices),
    );
    ceiling.verify_for_conform((&aligned, &donor.indices))?;
    let (data, mut record) = conform_aligned(
        rig_body,
        donor,
        aligned,
        set,
        regions,
        applied_scale,
        "bounds-min (Wrap W-2)",
    );
    record.ceiling_front_iou = ceiling.front_iou;
    record.ceiling_side_iou = ceiling.side_iou;
    record.ceiling_back_iou = ceiling.back_iou;
    Ok((data, record))
}

/// The Phase 4 conform: the donor body arrives separated
/// ([`crate::separate`]) with its body-composition
/// registration ([`crate::register`]); the pre-alignment is
/// that registration, not bounds-min. Everything downstream
/// of the alignment — the lock, the surface projection, the
/// record — is the same core as the legacy path, so the two
/// paths differ in exactly the registration and nothing else.
///
/// M1-C gate (mandatory, 2026-11-30): as the legacy path —
/// `ceiling` must bind to this donor body under this
/// registration and have accepted, or the conform refuses.
pub fn proportion_locked_conform_registered(
    rig_body: &PrimitiveData,
    donor_body: &PrimitiveData,
    set: &TargetSet,
    regions: &[RegionDisposition],
    registration: &crate::register::RegistrationRecord,
    ceiling: &CeilingRecord,
) -> Result<(PrimitiveData, ConformRecord)> {
    let aligned: Vec<[f32; 3]> = donor_body
        .positions
        .iter()
        .map(|point| registration.apply(*point))
        .collect();
    ceiling.verify_for_conform((&aligned, &donor_body.indices))?;
    let (data, mut record) = conform_aligned(
        rig_body,
        donor_body,
        aligned,
        set,
        regions,
        registration.scale,
        &registration.method.clone(),
    );
    record.ceiling_front_iou = ceiling.front_iou;
    record.ceiling_side_iou = ceiling.side_iou;
    record.ceiling_back_iou = ceiling.back_iou;
    Ok((data, record))
}

/// The conform core over an already-aligned donor: rig body
/// topology and locked dimensions, donor surface where the
/// disposition permits.
fn conform_aligned(
    rig_body: &PrimitiveData,
    donor: &PrimitiveData,
    aligned: Vec<[f32; 3]>,
    set: &TargetSet,
    regions: &[RegionDisposition],
    applied_scale: f32,
    registration_method: &str,
) -> (PrimitiveData, ConformRecord) {
    let (rig_min, rig_max) = geom::bounds(&rig_body.positions);
    let rig_height = (rig_max[1] - rig_min[1]).max(1e-9);
    // The full donor surface is indexed — no decimation.
    // The normal field aggregates the same aligned points.
    let field = NormalField::new(&aligned, FIELD_CELL_M);
    let surface = SurfaceIndex::new(aligned, &donor.indices);
    let (normals, geometric_normal_vertices) = query_normals(rig_body);
    let search_radius = SEARCH_RADIUS_H * rig_height;

    // Fixed bucket order for the per-region report.
    const REGION_BUCKETS: [Option<Region>; 6] = [
        Some(Region::Head),
        Some(Region::Shoulder),
        Some(Region::Bust),
        Some(Region::WaistHeight),
        Some(Region::Hip),
        None,
    ];
    let mut unprojected_counts = [0usize; REGION_BUCKETS.len()];

    let mut positions = Vec::with_capacity(rig_body.positions.len());
    let mut projected = 0usize;
    let mut field_fallback = 0usize;
    let mut locked = 0usize;
    let mut unprojected = 0usize;
    let mut budget_exhausted = 0usize;
    let mut unnormaled = 0usize;
    let mut move_sum = 0.0f32;
    let mut move_max = 0.0f32;
    for (index, vertex) in rig_body.positions.iter().enumerate() {
        let fraction = (vertex[1] - rig_min[1]) / rig_height;
        let region = region_at(fraction, set);
        let follows_donor = match region {
            None => true, // unbanded volume: the donor speaks
            Some(region) => source_for(regions, region) == RegionSource::DimensionSource,
        };
        if !follows_donor {
            positions.push(*vertex);
            locked += 1;
            continue;
        }
        let Some(normal) = normals[index] else {
            unnormaled += 1;
            unprojected += 1;
            let bucket = REGION_BUCKETS
                .iter()
                .position(|&b| b == region)
                .expect("bucket list covers every region");
            unprojected_counts[bucket] += 1;
            positions.push(*vertex);
            continue;
        };
        let (hit, _tested, exhausted) = surface.closest_compatible(
            &field,
            *vertex,
            normal,
            MIN_NORMAL_DOT,
            search_radius,
            CANDIDATE_TEST_BUDGET,
        );
        if exhausted {
            budget_exhausted += 1;
        }
        match hit {
            Some(hit) => {
                positions.push(hit.point);
                projected += 1;
                if !hit.field_defined {
                    field_fallback += 1;
                }
                move_sum += hit.distance;
                move_max = move_max.max(hit.distance);
            }
            None => {
                unprojected += 1;
                let bucket = REGION_BUCKETS
                    .iter()
                    .position(|&b| b == region)
                    .expect("bucket list covers every region");
                unprojected_counts[bucket] += 1;
                positions.push(*vertex);
            }
        }
    }
    let record = ConformRecord {
        transfer: "surface-projection/1".to_string(),
        applied_scale,
        registration_method: registration_method.to_string(),
        // The M1-C ceiling reads stay at their defaults in
        // this core; the entry points fill them from the
        // verified ceiling record after the core returns.
        ceiling_front_iou: 0.0,
        ceiling_side_iou: 0.0,
        ceiling_back_iou: 0.0,
        donor_vertices: donor.positions.len(),
        surface_triangles: surface.triangle_count(),
        surface_triangles_excluded: surface.excluded_triangles(),
        search_radius,
        min_normal_dot: MIN_NORMAL_DOT,
        projected_vertices: projected,
        field_fallback_vertices: field_fallback,
        locked_vertices: locked,
        unprojected_vertices: unprojected,
        unprojected_by_region: REGION_BUCKETS
            .iter()
            .zip(unprojected_counts.iter())
            .filter(|pair| *pair.1 > 0)
            .map(|(&region, &count)| RegionCount {
                region: region_label(region).to_string(),
                count,
            })
            .collect(),
        budget_exhausted_vertices: budget_exhausted,
        unnormaled_vertices: unnormaled,
        geometric_normal_vertices,
        mean_move_distance: if projected > 0 {
            move_sum / projected as f32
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
    use crate::test_fixtures::{ring_box, ring_cross_section, tube_pair};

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

    /// Bind a ceiling record to a fixture donor by its REAL
    /// aligned-geometry hash, with the verdict bit set. The
    /// mechanics tests below isolate the conform core, so the
    /// record's hash binding is genuinely exercised while its
    /// verdict is fixture data; the screen's own verdicts are
    /// gated in `ceiling.rs`'s tests and in
    /// `conform_refuses_a_screen_rejected_donor` below.
    fn ceiling_for(rig: &PrimitiveData, donor: &PrimitiveData) -> CeilingRecord {
        let (aligned, _scale) = crate::ceiling::align_bounds_min(
            (&rig.positions, &rig.indices),
            (&donor.positions, &donor.indices),
        );
        CeilingRecord {
            format: crate::ceiling::CEILING_FORMAT.to_string(),
            donor_sha256: "sha256:test-donor".to_string(),
            rig_sha256: "sha256:test-rig".to_string(),
            donor_body_geometry_hash: crate::hash::geometry_hash(&aligned, &donor.indices),
            basis: "test fixture (bounds-min frame)".to_string(),
            front_iou: 1.0,
            side_iou: 1.0,
            back_iou: 1.0,
            floor_front: crate::regions::SCREEN_IOU_FRONT_MIN,
            floor_side: crate::regions::SCREEN_IOU_SIDE_MIN,
            floor_back: crate::regions::SCREEN_IOU_BACK_MIN,
            accepted: true,
        }
    }

    #[test]
    fn conform_refuses_a_screen_rejected_donor() {
        // The M1-C gate at the conform entry point, with a
        // MEASURED record: a donor at ~52% of the rig's width
        // (the Umbra donor's shape of failure) reads a ceiling
        // below the screen floors, and the conform refuses by
        // name before any vertex moves.
        let (rig_positions, rig_indices) = ring_box(0.40, 1.75, 0.25, 9);
        let (donor_positions, donor_indices) = ring_box(0.21, 1.75, 0.13, 9);
        let rig = PrimitiveData {
            positions: rig_positions,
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
        let ceiling = CeilingRecord::measure_bounds_min(
            (&rig.positions, &rig.indices),
            (&donor.positions, &donor.indices),
            "sha256:test-donor",
            "sha256:test-rig",
        );
        assert!(
            !ceiling.accepted,
            "the narrow donor's ceiling must fail the screen: {ceiling:?}"
        );
        let refused =
            proportion_locked_conform(&rig, &donor, &set_with_bands(), &[], &ceiling).err();
        assert!(
            matches!(
                refused,
                Some(crate::error::MeshfitError::CeilingRefused { .. })
            ),
            "the conform must refuse by name, got {refused:?}"
        );
    }

    #[test]
    fn locked_regions_hold_and_source_regions_move() {
        // Rig: narrow ring box. Donor: same height, 50%
        // wider and deeper (no donor face plane coincides
        // with a rig face plane, so every movable vertex has
        // a genuine surface to project to).
        let (rig_positions, rig_indices) = ring_box(0.40, 1.75, 0.25, 9);
        let (donor_positions, donor_indices) = ring_box(0.60, 1.75, 0.35, 9);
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
        let (conformed, record) = proportion_locked_conform(
            &rig,
            &donor,
            &set_with_bands(),
            &regions,
            &ceiling_for(&rig, &donor),
        )
        .expect("ceiling-bound conform runs");
        assert!(
            record.projected_vertices > 0,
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
        // A bust-band vertex on the +x/+z corner follows the
        // donor: its closest donor surface is the donor's
        // deeper front face (0.10 away, vs 0.20 for the side
        // face), so it moves outward in +z onto that face.
        let bust_moved =
            rig_positions
                .iter()
                .zip(conformed.positions.iter())
                .any(|(before, after)| {
                    let fraction = before[1] / 1.75;
                    (fraction - 0.72).abs() <= BUST_BAND_H
                        && before[0] > 0.19
                        && before[2] > 0.12
                        && after[2] > before[2] + 0.05
                });
        assert!(bust_moved, "bust-band vertices must follow the donor");
    }

    /// A target set whose bands all sit above fraction 1.0,
    /// so every vertex is unbanded volume.
    fn high_set() -> TargetSet {
        let joint = |name: &str| crate::targetset::TargetJoint {
            name: name.to_string(),
            parent: None,
            world_position: [0.0, 1.2, 0.0],
            height_fraction: 1.2,
        };
        TargetSet {
            name: "thin-limb-control".to_string(),
            source_sha256: "sha256:test".to_string(),
            positions_measured: true,
            joint_name_prefix: None,
            joints: vec![
                joint("Hips"),
                joint("Spine"),
                joint("Spine2"),
                joint("LeftShoulder"),
                joint("RightShoulder"),
                joint("Neck"),
            ],
            morph_parts: Vec::new(),
            height: 1.0,
            bounds_min: [0.0, 0.0, 0.0],
        }
    }

    fn tube_primitive(
        positions: Vec<[f32; 3]>,
        normals: Option<Vec<[f32; 3]>>,
        indices: Vec<u32>,
    ) -> PrimitiveData {
        PrimitiveData {
            positions,
            normals,
            uvs: None,
            indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    #[test]
    fn thin_limb_cross_section_survives_projection() {
        // The Phase 3 positive control. Rig legs at ±0.09,
        // radius 0.045; donor legs at ±0.15, radius 0.05 —
        // the stance displacement exceeds the rig radius.
        // The fixture's tessellation matches the donor class
        // (dense generator mesh), because the normal field's
        // window must contain a genuine 2-D patch. The
        // Phase 2 nearest-vertex snap, measured on this
        // fixture with the Phase 2 code before the
        // replacement (build log, Phase 3): ring area ratio
        // 0.623, x-extent 0.2060 (2.06× the donor's — torn
        // across the midline), z-extent 0.0336 (thickness
        // collapsed to 34%). The surface projection,
        // measured: area 0.874, x-extent 0.854, z-extent
        // 1.000. Assertions sit below the measured values
        // with margin.
        let (rings, segments) = (129usize, 64usize);
        let (rig_positions, rig_normals, rig_indices) =
            tube_pair(0.09, 0.045, 1.0, rings, segments);
        let (donor_positions, _donor_normals, donor_indices) =
            tube_pair(0.15, 0.05, 1.0, rings, segments);
        let rig = tube_primitive(rig_positions, Some(rig_normals), rig_indices);
        let donor = tube_primitive(donor_positions.clone(), None, donor_indices);
        let (conformed, record) =
            proportion_locked_conform(&rig, &donor, &high_set(), &[], &ceiling_for(&rig, &donor))
                .expect("ceiling-bound conform runs");
        assert_eq!(record.unprojected_vertices, 0, "every tube vertex projects");
        // Right tube (tube 1), mid-height ring.
        let start = (rings + rings / 2) * segments;
        let (area, x_extent, z_extent) = ring_cross_section(&conformed.positions, start, segments);
        let (donor_area, donor_x, donor_z) = ring_cross_section(&donor_positions, start, segments);
        assert!(
            area / donor_area > 0.80,
            "ring area ratio {:.3} must stay near the donor's (nearest-vertex: 0.623)",
            area / donor_area
        );
        assert!(
            z_extent / donor_z > 0.85,
            "ring thickness ratio {:.3} must hold (nearest-vertex: 0.336)",
            z_extent / donor_z
        );
        assert!(
            x_extent / donor_x > 0.75 && x_extent / donor_x < 1.2,
            "ring width ratio {:.3} must match the donor, not tear (nearest-vertex: 2.060)",
            x_extent / donor_x
        );
        // No right-tube vertex crossed the midline.
        for (index, position) in conformed.positions.iter().enumerate() {
            if index >= rings * segments {
                assert!(
                    position[0] > 0.0,
                    "right-tube vertex {index} crossed the midline: {position:?}"
                );
            }
        }
    }

    #[test]
    fn unprojectable_donor_is_reported_not_snapped() {
        // A donor with no triangles at all (an upstream
        // census would reject it, but the conform must still
        // degrade honestly): nothing can project, every
        // movable vertex keeps the rig position
        // bit-identically, and the record reports all of
        // them — none is silently snapped.
        let (rings, segments) = (9usize, 16usize);
        let (rig_positions, rig_normals, rig_indices) =
            tube_pair(0.09, 0.045, 1.0, rings, segments);
        let (donor_positions, _donor_normals, _donor_indices) =
            tube_pair(0.15, 0.05, 1.0, rings, segments);
        let rig = tube_primitive(rig_positions.clone(), Some(rig_normals), rig_indices);
        let donor = tube_primitive(donor_positions, None, Vec::new());
        let (conformed, record) =
            proportion_locked_conform(&rig, &donor, &high_set(), &[], &ceiling_for(&rig, &donor))
                .expect("ceiling-bound conform runs");
        assert_eq!(record.projected_vertices, 0);
        assert_eq!(record.surface_triangles, 0);
        assert_eq!(
            record.unprojected_vertices,
            rig_positions.len(),
            "every vertex is reported unprojected"
        );
        assert_eq!(
            record.unprojected_by_region.len(),
            1,
            "one region bucket carries the report"
        );
        assert_eq!(record.unprojected_by_region[0].region, "unbanded");
        assert_eq!(record.unprojected_by_region[0].count, rig_positions.len());
        assert_eq!(conformed.positions, rig_positions);
    }
}
