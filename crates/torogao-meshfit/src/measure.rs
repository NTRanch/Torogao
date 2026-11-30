//! Measurement instruments M1 (identity/silhouette) and M2
//! (shape fidelity to donor), per PIPELINE-DESIGN §6.
//!
//! Both instruments are pure functions of decoded geometry —
//! deterministic, GPU-free, and validated by synthetic positive
//! controls with planted, measured deviations (see the tests).
//! M1 rasterizes orthographic silhouettes by triangle projection
//! (no renderer in the loop), after rigid alignment only:
//! translation + uniform scale, exactly as the design specifies.

use serde::Serialize;

use crate::geom::distance;
use crate::spatial::PointGrid;

/// ◊ PROPOSED gate thresholds (PIPELINE-DESIGN §6).
///
/// These values are proposals until the blockout proof's
/// measured distribution files and replaces them. They live in
/// exactly this one module so the fold-in is a one-place change;
/// gate code must read them from here, never restate them.
pub mod proposed_thresholds {
    /// M1 silhouette IoU, front view.
    pub const IOU_FRONT_MIN: f32 = 0.90;
    /// M1 silhouette IoU, side view.
    pub const IOU_SIDE_MIN: f32 = 0.90;
    /// M1 silhouette IoU, back view.
    pub const IOU_BACK_MIN: f32 = 0.85;
    /// M1 landmark delta ceiling, as a fraction of height.
    pub const LANDMARK_DELTA_MAX_FRAC: f32 = 0.03;
    /// M2 Chamfer p95 ceiling on body regions, in millimetres at
    /// character scale (callers convert donor units via the run's
    /// declared scale).
    pub const CHAMFER_P95_MAX_MM: f32 = 5.0;
    /// Whether the values above have been replaced by the
    /// blockout proof's measured distribution. False = ◊
    /// proposals; the gate record carries this flag verbatim.
    pub const FROM_MEASURED_DISTRIBUTION: bool = false;
}

/// Silhouette raster resolution (pixels per axis). 256 keeps a
/// full three-view measurement in the millisecond range while
/// resolving sub-percent IoU differences.
pub const SILHOUETTE_RESOLUTION: usize = 256;

/// M2 surface sample count per side (the Hi3D probe's
/// instrument: 8,192 area-uniform points, seed-fixed).
pub const CHAMFER_SAMPLE_COUNT: usize = 8192;

/// Fixed seed for all measurement sampling: measurements are a
/// pure function of the geometry, so the seed is a constant of
/// the instrument, not a run parameter.
pub const MEASUREMENT_SEED: u64 = 0x5EED_2026_1129;

/// An orthographic view direction for silhouette projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Looking down −Z: plane axes (x, y).
    Front,
    /// Looking down −X: plane axes (z, y).
    Side,
    /// Looking down +Z: plane axes (−x, y) — mirrored so the
    /// silhouette reads as the character's back.
    Back,
}

fn project(view: View, point: [f32; 3]) -> [f32; 2] {
    match view {
        View::Front => [point[0], point[1]],
        View::Side => [point[2], point[1]],
        View::Back => [-point[0], point[1]],
    }
}

/// Rigid alignment per the design: translate the bounds minimum
/// to the origin and scale uniformly by height (Y extent). No
/// rotation, no non-uniform scale — a shape that needs more than
/// this to align is a shape that fails M1 honestly.
fn rigid_normalize(positions: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let (min, max) = crate::geom::bounds(positions);
    let height = (max[1] - min[1]).max(1e-9);
    positions
        .iter()
        .map(|point| {
            [
                (point[0] - min[0]) / height,
                (point[1] - min[1]) / height,
                (point[2] - min[2]) / height,
            ]
        })
        .collect()
}

/// Rasterize one view's silhouette into a `resolution`² occupancy
/// grid. `frame_extent` is the shared frame size (in
/// height-normalized units) for both meshes being compared.
fn rasterize(
    positions: &[[f32; 3]],
    indices: &[u32],
    view: View,
    resolution: usize,
    frame_extent: f32,
) -> Vec<bool> {
    rasterize_with_origin(
        positions,
        indices,
        view,
        resolution,
        frame_extent,
        [0.0, 0.0],
    )
}

/// Rasterize with a shared frame origin subtracted from the
/// projected coordinates. The Back view mirrors its axis
/// (−x), so after rigid normalization its projected values
/// are ≤ 0; without a shared origin the rasterizer's frame
/// clamp silently empties the grid and the IoU degenerates
/// (both-empty reads 1.0, one-empty reads 0.0 — neither is a
/// measurement). `measure_identity` passes the minimum
/// projected coordinate over BOTH geometries as the origin,
/// so the two silhouettes share one frame.
fn rasterize_with_origin(
    positions: &[[f32; 3]],
    indices: &[u32],
    view: View,
    resolution: usize,
    frame_extent: f32,
    origin: [f32; 2],
) -> Vec<bool> {
    let mut grid = vec![false; resolution * resolution];
    let scale = resolution as f32 / frame_extent;
    for face in indices.chunks_exact(3) {
        let tri = [
            project(view, positions[face[0] as usize]),
            project(view, positions[face[1] as usize]),
            project(view, positions[face[2] as usize]),
        ];
        let tri = [
            [tri[0][0] - origin[0], tri[0][1] - origin[1]],
            [tri[1][0] - origin[0], tri[1][1] - origin[1]],
            [tri[2][0] - origin[0], tri[2][1] - origin[1]],
        ];
        let min_x = tri.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_x = tri.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_y = tri.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_y = tri.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        let x0 = ((min_x * scale).floor() as i32).max(0);
        let x1 = ((max_x * scale).ceil() as i32).min(resolution as i32 - 1);
        let y0 = ((min_y * scale).floor() as i32).max(0);
        let y1 = ((max_y * scale).ceil() as i32).min(resolution as i32 - 1);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let center = [(px as f32 + 0.5) / scale, (py as f32 + 0.5) / scale];
                if point_in_triangle(center, tri) {
                    grid[py as usize * resolution + px as usize] = true;
                }
            }
        }
    }
    grid
}

fn point_in_triangle(point: [f32; 2], tri: [[f32; 2]; 3]) -> bool {
    let edge = |a: [f32; 2], b: [f32; 2], p: [f32; 2]| {
        (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
    };
    let d0 = edge(tri[0], tri[1], point);
    let d1 = edge(tri[1], tri[2], point);
    let d2 = edge(tri[2], tri[0], point);
    let any_negative = d0 < 0.0 || d1 < 0.0 || d2 < 0.0;
    let any_positive = d0 > 0.0 || d1 > 0.0 || d2 > 0.0;
    !(any_negative && any_positive)
}

fn silhouette_iou(a: &[bool], b: &[bool]) -> f32 {
    assert_eq!(a.len(), b.len(), "silhouette grids must share a resolution");
    let mut intersection = 0usize;
    let mut union = 0usize;
    for (x, y) in a.iter().zip(b.iter()) {
        if *x && *y {
            intersection += 1;
        }
        if *x || *y {
            union += 1;
        }
    }
    if union == 0 {
        return 1.0;
    }
    intersection as f32 / union as f32
}

/// One named-landmark proportion delta.
#[derive(Debug, Clone, Serialize)]
pub struct LandmarkDelta {
    /// Landmark name (shared vocabulary with the anchor sets).
    pub name: String,
    /// Distance between the candidate and reference landmarks,
    /// as a fraction of the candidate's height.
    pub delta_frac_of_height: f32,
}

/// The M1 measurement: per-view silhouette IoU plus landmark
/// deltas. Numbers only — the PASS/FAIL reading against the
/// thresholds happens in the gate record, not here.
#[derive(Debug, Clone, Serialize)]
pub struct IdentityMeasurement {
    /// Front-view silhouette IoU after rigid alignment.
    pub front_iou: f32,
    /// Side-view silhouette IoU.
    pub side_iou: f32,
    /// Back-view silhouette IoU.
    pub back_iou: f32,
    /// Landmark deltas, in caller-supplied order.
    pub landmark_deltas: Vec<LandmarkDelta>,
}

/// Measure M1 identity of a candidate mesh against a reference
/// mesh. Both are raw model-space position/index sets; each is
/// rigid-normalized independently. `landmarks` pairs
/// (name, candidate point, reference point) in model space.
pub fn measure_identity(
    candidate: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
    landmarks: &[(&str, [f32; 3], [f32; 3])],
) -> IdentityMeasurement {
    let candidate_norm = rigid_normalize(candidate.0);
    let reference_norm = rigid_normalize(reference.0);
    let candidate_height = {
        let (min, max) = crate::geom::bounds(candidate.0);
        (max[1] - min[1]).max(1e-9)
    };
    identity_from_normalized(
        (&candidate_norm, candidate.1),
        (&reference_norm, reference.1),
        landmarks,
        candidate_height,
    )
}

/// The Phase 4 ceiling diagnostic: the candidate already
/// stands in the reference's frame (a registered donor
/// body), so the normalisation derives from the REFERENCE
/// only and the candidate is mapped through it unchanged in
/// shape and placement. Unlike [`measure_identity`] this
/// does not re-seat the candidate onto the reference's
/// bounds — a mis-seated candidate reads as mis-seated,
/// which is exactly what the diagnostic exists to show.
pub fn measure_identity_aligned(
    candidate: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
    landmarks: &[(&str, [f32; 3], [f32; 3])],
) -> IdentityMeasurement {
    let (ref_min, ref_max) = crate::geom::bounds(reference.0);
    let ref_height = (ref_max[1] - ref_min[1]).max(1e-9);
    let reference_norm = rigid_normalize(reference.0);
    let candidate_norm: Vec<[f32; 3]> = candidate
        .0
        .iter()
        .map(|point| {
            [
                (point[0] - ref_min[0]) / ref_height,
                (point[1] - ref_min[1]) / ref_height,
                (point[2] - ref_min[2]) / ref_height,
            ]
        })
        .collect();
    identity_from_normalized(
        (&candidate_norm, candidate.1),
        (&reference_norm, reference.1),
        landmarks,
        ref_height,
    )
}

/// The shared IoU + landmark read over two normalised
/// position sets; landmark deltas are computed on the raw
/// model-space points against `landmark_height`.
fn identity_from_normalized(
    candidate: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
    landmarks: &[(&str, [f32; 3], [f32; 3])],
    landmark_height: f32,
) -> IdentityMeasurement {
    let candidate_norm = candidate.0;
    let reference_norm = reference.0;
    let iou_for = |view: View| {
        // Shared frame: extent spans the projected range of
        // BOTH geometries (the Back view's mirrored axis runs
        // negative), and the origin is the shared minimum, so
        // neither silhouette is clamped out of the frame.
        let range_for = |positions: &[[f32; 3]]| {
            positions
                .iter()
                .map(|p| project(view, *p)[0])
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), value| {
                    (lo.min(value), hi.max(value))
                })
        };
        let (candidate_lo, candidate_hi) = range_for(candidate_norm);
        let (reference_lo, reference_hi) = range_for(reference_norm);
        let origin_x = candidate_lo.min(reference_lo);
        let frame_extent = (candidate_hi.max(reference_hi) - origin_x).max(1.0);
        let a = rasterize_with_origin(
            candidate_norm,
            candidate.1,
            view,
            SILHOUETTE_RESOLUTION,
            frame_extent,
            [origin_x, 0.0],
        );
        let b = rasterize_with_origin(
            reference_norm,
            reference.1,
            view,
            SILHOUETTE_RESOLUTION,
            frame_extent,
            [origin_x, 0.0],
        );
        silhouette_iou(&a, &b)
    };
    let landmark_deltas = landmarks
        .iter()
        .map(|(name, candidate_point, reference_point)| LandmarkDelta {
            name: name.to_string(),
            delta_frac_of_height: distance(*candidate_point, *reference_point) / landmark_height,
        })
        .collect();
    IdentityMeasurement {
        front_iou: iou_for(View::Front),
        side_iou: iou_for(View::Side),
        back_iou: iou_for(View::Back),
        landmark_deltas,
    }
}

/// SplitMix64: a small deterministic PRNG for measurement
/// sampling. Not cryptographic; its only job is reproducibility.
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Seed the generator.
    pub fn new(seed: u64) -> SplitMix64 {
        SplitMix64 { state: seed }
    }

    /// Next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Next value in [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Area-uniform surface sampling: `count` points distributed
/// across triangles in proportion to area, barycentric within
/// each triangle. A pure function of (geometry, count, seed).
///
/// # Panics
/// On a zero-area surface. That is an internal-contract breach,
/// not bad luck: callers gate on the S0 census, and a fully
/// degenerate part is an S1 reject, never a measurement input.
pub fn sample_surface(
    positions: &[[f32; 3]],
    indices: &[u32],
    count: usize,
    seed: u64,
) -> Vec<[f32; 3]> {
    let mut cumulative: Vec<f32> = Vec::with_capacity(indices.len() / 3);
    let mut total = 0.0f32;
    for face in indices.chunks_exact(3) {
        let a = positions[face[0] as usize];
        let b = positions[face[1] as usize];
        let c = positions[face[2] as usize];
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        total += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
        cumulative.push(total);
    }
    assert!(total > 0.0, "cannot sample a zero-area surface");
    let mut rng = SplitMix64::new(seed);
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let pick = rng.next_f32() * total;
        let face_index = cumulative
            .partition_point(|boundary| *boundary < pick)
            .min(cumulative.len() - 1);
        let face = &indices[face_index * 3..face_index * 3 + 3];
        let a = positions[face[0] as usize];
        let b = positions[face[1] as usize];
        let c = positions[face[2] as usize];
        let r1 = rng.next_f32();
        let r2 = rng.next_f32();
        let sqrt_r1 = r1.sqrt();
        let w0 = 1.0 - sqrt_r1;
        let w1 = sqrt_r1 * (1.0 - r2);
        let w2 = sqrt_r1 * r2;
        samples.push([
            w0 * a[0] + w1 * b[0] + w2 * c[0],
            w0 * a[1] + w1 * b[1] + w2 * c[1],
            w0 * a[2] + w1 * b[2] + w2 * c[2],
        ]);
    }
    samples
}

/// The M2 measurement: symmetric sampled Chamfer between two
/// surfaces, in the meshes' own units (the gate layer converts
/// to millimetres via the run's declared scale).
#[derive(Debug, Clone, Serialize)]
pub struct ChamferMeasurement {
    /// Symmetric mean distance.
    pub mean: f32,
    /// Symmetric p95 distance (max of the two directional p95s,
    /// so one bad direction cannot hide inside an average).
    pub p95: f32,
    /// Candidate→reference mean.
    pub forward_mean: f32,
    /// Reference→candidate mean.
    pub reverse_mean: f32,
    /// Samples per side.
    pub sample_count: usize,
}

fn directional_distances(from: &[[f32; 3]], to_grid: &PointGrid) -> Vec<f32> {
    from.iter().map(|point| to_grid.nearest(*point).1).collect()
}

fn mean(values: &[f32]) -> f32 {
    values.iter().sum::<f32>() / values.len() as f32
}

fn percentile95(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let index = ((sorted.len() as f32 * 0.95).ceil() as usize).min(sorted.len()) - 1;
    sorted[index]
}

/// Measure M2 between a candidate surface and a reference
/// (donor) surface, using the instrument's fixed sample count
/// and seed.
pub fn measure_chamfer(
    candidate: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
) -> ChamferMeasurement {
    let candidate_samples = sample_surface(
        candidate.0,
        candidate.1,
        CHAMFER_SAMPLE_COUNT,
        MEASUREMENT_SEED,
    );
    let reference_samples = sample_surface(
        reference.0,
        reference.1,
        CHAMFER_SAMPLE_COUNT,
        MEASUREMENT_SEED,
    );
    let reference_grid = PointGrid::new(&reference_samples);
    let candidate_grid = PointGrid::new(&candidate_samples);
    let forward = directional_distances(&candidate_samples, &reference_grid);
    let reverse = directional_distances(&reference_samples, &candidate_grid);
    ChamferMeasurement {
        mean: (mean(&forward) + mean(&reverse)) / 2.0,
        p95: percentile95(&forward).max(percentile95(&reverse)),
        forward_mean: mean(&forward),
        reverse_mean: mean(&reverse),
        sample_count: CHAMFER_SAMPLE_COUNT,
    }
}

/// Joint height fractions the proportion instrument reads its
/// landmark bands at (from the destination rig's target set —
/// never from the candidate).
#[derive(Debug, Clone, Copy)]
pub struct JointFractions {
    /// Mean of the two shoulder joints' height fractions.
    pub shoulder: f32,
    /// Hips joint height fraction.
    pub hip: f32,
    /// Spine2 (bust) joint height fraction.
    pub bust: f32,
    /// Mean of the two hand joints' height fractions.
    pub hand: f32,
}

/// Front-view silhouette width profile: per raster row
/// (bottom → top), the silhouette width as a fraction of total
/// height. Ported from the blockout lane's `measure.py`
/// instrument (Phase 2 step 3, T-7): same construction —
/// rigid-normalize by height, rasterize the front projection,
/// width per row — re-implemented against this crate's
/// rasterizer so the numbers the disposition reads come from
/// in-tree code. Smoothed with the source instrument's box
/// kernel (9 rows) before any band is read.
pub fn front_width_profile(positions: &[[f32; 3]], indices: &[u32]) -> Vec<f32> {
    let normalized = rigid_normalize(positions);
    let frame_extent = normalized
        .iter()
        .map(|point| project(View::Front, *point)[0])
        .fold(0.0f32, f32::max)
        .max(1.0);
    let grid = rasterize(
        &normalized,
        indices,
        View::Front,
        SILHOUETTE_RESOLUTION,
        frame_extent,
    );
    let rows = SILHOUETTE_RESOLUTION;
    let mut profile = vec![0.0f32; rows];
    for row in 0..rows {
        let filled = grid[row * rows..(row + 1) * rows]
            .iter()
            .filter(|cell| **cell)
            .count();
        // Row width in height units: each cell spans
        // frame_extent/rows horizontally, and one height spans
        // rows/frame_extent cells vertically.
        profile[row] = filled as f32 * frame_extent / rows as f32;
    }
    smooth(&profile, 9)
}

fn smooth(values: &[f32], kernel: usize) -> Vec<f32> {
    assert!(kernel % 2 == 1 && kernel >= 1, "box kernel must be odd");
    let half = kernel / 2;
    let mut out = vec![0.0f32; values.len()];
    for (index, slot) in out.iter_mut().enumerate() {
        let start = index.saturating_sub(half);
        let end = (index + half + 1).min(values.len());
        *slot = values[start..end].iter().sum::<f32>() / (end - start) as f32;
    }
    out
}

fn band_max(profile: &[f32], low: f32, high: f32) -> f32 {
    let n = profile.len();
    let a = (low.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    let b = (high.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    profile[a..=b.min(n - 1)]
        .iter()
        .fold(0.0f32, |m, v| m.max(*v))
}

fn band_argmin_fraction(profile: &[f32], low: f32, high: f32) -> f32 {
    let n = profile.len();
    let a = (low.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    let b = (high.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    let mut best = a;
    for index in a..=b.min(n - 1) {
        if profile[index] < profile[best] {
            best = index;
        }
    }
    best as f32 / (n - 1) as f32
}

/// One proportion row: reference value, candidate value, delta.
#[derive(Debug, Clone, Serialize)]
pub struct ProportionDelta {
    /// Reference (rig) value.
    pub reference: f32,
    /// Candidate (donor) value.
    pub candidate: f32,
    /// candidate − reference, in the row's unit.
    pub delta: f32,
    /// Delta as a percentage of the reference (None when the
    /// reference is zero).
    pub delta_rel_pct: Option<f32>,
}

fn proportion(reference: f32, candidate: f32) -> ProportionDelta {
    ProportionDelta {
        reference,
        candidate,
        delta: candidate - reference,
        delta_rel_pct: (reference.abs() > 1e-9)
            .then(|| 100.0 * (candidate - reference) / reference),
    }
}

/// One named failure site's width-profile deviation band.
#[derive(Debug, Clone, Serialize)]
pub struct FailureSite {
    /// Mean of (candidate − reference) profile over the band.
    pub mean_delta: f32,
    /// Largest absolute deviation in the band.
    pub max_abs_delta: f32,
    /// Band, as height fractions [low, high].
    pub band: [f32; 2],
}

fn failure_site(reference: &[f32], candidate: &[f32], low: f32, high: f32) -> FailureSite {
    let n = reference.len().min(candidate.len());
    let a = (low.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    let b = (high.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize;
    let mut sum = 0.0f32;
    let mut max_abs = 0.0f32;
    for index in a..=b.min(n - 1) {
        // Profiles share the rasterizer's resolution in-tree;
        // index directly (the source instrument resampled
        // because its two masks could differ in height).
        let delta = candidate[index] - reference[index];
        sum += delta;
        max_abs = max_abs.max(delta.abs());
    }
    FailureSite {
        mean_delta: sum / (b.min(n - 1) - a + 1) as f32,
        max_abs_delta: max_abs,
        band: [low, high],
    }
}

/// The ported proportion measurement: the blockout instrument's
/// front-view landmark table + failure sites, computed in-tree.
/// Both meshes are full-character position/index sets (all
/// parts merged by the caller), rigid-normalized independently.
#[derive(Debug, Clone, Serialize)]
pub struct ProportionMeasurement {
    /// Shoulder silhouette width at the shoulder band (±0.02).
    pub shoulder_width: ProportionDelta,
    /// Hip silhouette width at the hip band (±0.03).
    pub hip_width: ProportionDelta,
    /// Bust silhouette width at the bust band (±0.04).
    pub bust_width: ProportionDelta,
    /// Waist height fraction: profile argmin in 0.50–0.75, the
    /// same instrument on both sides.
    pub waist_height_fraction: ProportionDelta,
    /// Total height in head-units (neckline = profile argmin
    /// in 0.80–0.94). Instrument-limited on donors whose front
    /// profile has no neckline — the row reports the artefact
    /// faithfully and the disposition layer excludes it.
    pub total_height_head_units: ProportionDelta,
    /// Neckline height fraction (profile instrument).
    pub neckline_fraction: ProportionDelta,
    /// Hair-mass band deviation (0.90–1.00).
    pub hair_mass: FailureSite,
    /// Bust band deviation (±0.05 around the bust fraction).
    pub bust_site: FailureSite,
    /// Hands band deviation (±0.05 around the hand fraction).
    pub hands_site: FailureSite,
    /// Feet band deviation (0.00–0.06).
    pub feet_site: FailureSite,
}

/// Measure the proportion table of a candidate against a
/// reference, reading landmark bands at the reference's joint
/// fractions.
pub fn measure_proportions(
    candidate: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
    fractions: &JointFractions,
) -> ProportionMeasurement {
    let candidate_profile = front_width_profile(candidate.0, candidate.1);
    let reference_profile = front_width_profile(reference.0, reference.1);
    let waist = |profile: &[f32]| band_argmin_fraction(profile, 0.50, 0.75);
    let neckline = |profile: &[f32]| band_argmin_fraction(profile, 0.80, 0.94);
    let head_units = |profile: &[f32]| 1.0 / (1.0 - neckline(profile)).max(1e-6);
    ProportionMeasurement {
        shoulder_width: proportion(
            band_max(
                &reference_profile,
                fractions.shoulder - 0.02,
                fractions.shoulder + 0.02,
            ),
            band_max(
                &candidate_profile,
                fractions.shoulder - 0.02,
                fractions.shoulder + 0.02,
            ),
        ),
        hip_width: proportion(
            band_max(
                &reference_profile,
                fractions.hip - 0.03,
                fractions.hip + 0.03,
            ),
            band_max(
                &candidate_profile,
                fractions.hip - 0.03,
                fractions.hip + 0.03,
            ),
        ),
        bust_width: proportion(
            band_max(
                &reference_profile,
                fractions.bust - 0.04,
                fractions.bust + 0.04,
            ),
            band_max(
                &candidate_profile,
                fractions.bust - 0.04,
                fractions.bust + 0.04,
            ),
        ),
        waist_height_fraction: proportion(waist(&reference_profile), waist(&candidate_profile)),
        total_height_head_units: proportion(
            head_units(&reference_profile),
            head_units(&candidate_profile),
        ),
        neckline_fraction: proportion(neckline(&reference_profile), neckline(&candidate_profile)),
        hair_mass: failure_site(&reference_profile, &candidate_profile, 0.90, 1.00),
        bust_site: failure_site(
            &reference_profile,
            &candidate_profile,
            fractions.bust - 0.05,
            fractions.bust + 0.05,
        ),
        hands_site: failure_site(
            &reference_profile,
            &candidate_profile,
            fractions.hand - 0.05,
            fractions.hand + 0.05,
        ),
        feet_site: failure_site(&reference_profile, &candidate_profile, 0.00, 0.06),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{box_mesh, translate};

    #[test]
    fn identical_meshes_have_unit_iou_and_zero_chamfer() {
        let (positions, indices) = box_mesh([0.5, 1.75, 0.3]);
        let identity = measure_identity((&positions, &indices), (&positions, &indices), &[]);
        assert!(identity.front_iou > 0.999, "front {}", identity.front_iou);
        assert!(identity.side_iou > 0.999);
        assert!(identity.back_iou > 0.999);
        let chamfer = measure_chamfer((&positions, &indices), (&positions, &indices));
        assert!(chamfer.mean < 1e-4, "mean {}", chamfer.mean);
        assert!(chamfer.p95 < 1e-3, "p95 {}", chamfer.p95);
    }

    #[test]
    fn aligned_measurement_does_not_reseat_the_candidate() {
        // The ceiling diagnostic's defining property: a
        // candidate translated within the reference frame
        // reads as displaced under the aligned read, while
        // the independent-normalisation read (measure_identity)
        // re-seats it and reads ~1. A +z shift of half the
        // depth must cost the side view ~1/3 of its IoU.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let candidate = translate(&reference, [0.0, 0.0, 0.15]);
        let aligned = measure_identity_aligned((&candidate, &indices), (&reference, &indices), &[]);
        assert!(
            aligned.side_iou < 0.75,
            "aligned side {} must register the shift",
            aligned.side_iou
        );
        assert!(
            aligned.front_iou > 0.99,
            "front {} unaffected by a z shift",
            aligned.front_iou
        );
        let reseated = measure_identity((&candidate, &indices), (&reference, &indices), &[]);
        assert!(
            reseated.side_iou > 0.99,
            "independent read re-seats: side {}",
            reseated.side_iou
        );
        let identical =
            measure_identity_aligned((&reference, &indices), (&reference, &indices), &[]);
        assert!(identical.side_iou > 0.999 && identical.front_iou > 0.999);
    }

    #[test]
    fn planted_widening_drops_iou_by_the_planted_amount() {
        // Positive control: widening the box 10% in X must drop
        // the front IoU to ~1/1.1 (the reference covers 10/11 of
        // the union width) while side IoU stays ~1.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (candidate, _) = box_mesh([0.55, 1.75, 0.3]);
        let identity = measure_identity((&candidate, &indices), (&reference, &indices), &[]);
        assert!(
            (identity.front_iou - 0.909).abs() < 0.02,
            "front IoU {} vs planted 0.909",
            identity.front_iou
        );
        assert!(identity.side_iou > 0.99, "side {}", identity.side_iou);
    }

    #[test]
    fn back_view_is_a_real_measurement_not_a_frame_artefact() {
        // Regression control for the mirrored-axis frame bug:
        // a candidate widened in X must lose back IoU by the
        // same planted amount as front IoU (mirror symmetry),
        // and a shifted candidate must read back < 1. Before
        // the shared-origin fix the back grid silently emptied
        // and read 1.0 (both empty) or 0.0 (one empty).
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (candidate, _) = box_mesh([0.55, 1.75, 0.3]);
        let identity = measure_identity((&candidate, &indices), (&reference, &indices), &[]);
        assert!(
            (identity.back_iou - identity.front_iou).abs() < 0.02,
            "back {} vs front {} must agree under mirroring",
            identity.back_iou,
            identity.front_iou
        );
        assert!(
            identity.back_iou < 0.99,
            "back {} must register the widening",
            identity.back_iou
        );
    }

    #[test]
    fn planted_translation_is_recovered_by_chamfer() {
        // Positive control: a rigid 0.02-unit shift must read
        // back as a Chamfer mean of ~0.02 (point-sampled surfaces
        // of an axis-aligned box shifted along X sit exactly
        // 0.02 from the original on the ±X faces and less on
        // others; the mean must land in (0.005, 0.02]).
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let candidate = translate(&reference, [0.02, 0.0, 0.0]);
        let chamfer = measure_chamfer((&candidate, &indices), (&reference, &indices));
        assert!(
            chamfer.mean > 0.004 && chamfer.mean <= 0.0205,
            "mean {} outside the planted band",
            chamfer.mean
        );
        assert!(chamfer.p95 > 0.01, "p95 {}", chamfer.p95);
    }

    #[test]
    fn proportions_of_identical_meshes_are_zero() {
        // Positive control for the ported instrument: a mesh
        // against itself reads exactly zero on every row (the
        // like-for-like lane's rig-vs-itself control, in-tree).
        let (positions, indices) = box_mesh([0.5, 1.75, 0.3]);
        let fractions = JointFractions {
            shoulder: 0.82,
            hip: 0.54,
            bust: 0.72,
            hand: 0.51,
        };
        let measured =
            measure_proportions((&positions, &indices), (&positions, &indices), &fractions);
        assert_eq!(measured.shoulder_width.delta, 0.0);
        assert_eq!(measured.hip_width.delta, 0.0);
        assert_eq!(measured.bust_width.delta, 0.0);
        assert_eq!(measured.waist_height_fraction.delta, 0.0);
        assert_eq!(measured.hair_mass.max_abs_delta, 0.0);
        assert_eq!(measured.feet_site.max_abs_delta, 0.0);
    }

    #[test]
    fn proportions_read_a_planted_widening() {
        // Positive control: a candidate 20% wider reads back as
        // a positive width delta at the shoulder band and a
        // positive bust failure-site deviation.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (candidate, _) = box_mesh([0.6, 1.75, 0.3]);
        let fractions = JointFractions {
            shoulder: 0.82,
            hip: 0.54,
            bust: 0.72,
            hand: 0.51,
        };
        let measured =
            measure_proportions((&candidate, &indices), (&reference, &indices), &fractions);
        // Planted: +0.10 width on 1.75 height = +0.057 of height.
        assert!(
            (measured.shoulder_width.delta - 0.057).abs() < 0.01,
            "shoulder delta {} vs planted 0.057",
            measured.shoulder_width.delta
        );
        assert!(measured.bust_site.mean_delta > 0.04);
    }

    #[test]
    fn landmark_delta_reports_fraction_of_height() {
        let (positions, indices) = box_mesh([0.5, 1.75, 0.3]);
        let landmarks = [("top", [0.0, 1.75, 0.0], [0.0, 1.70, 0.0])];
        let identity = measure_identity((&positions, &indices), (&positions, &indices), &landmarks);
        assert_eq!(identity.landmark_deltas.len(), 1);
        assert!((identity.landmark_deltas[0].delta_frac_of_height - 0.05 / 1.75).abs() < 1e-5);
    }
}
