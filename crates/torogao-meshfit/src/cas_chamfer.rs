//! M2-CAS — the CAS Chamfer, an independent comparison
//! instrument reported beside the M2 gate (Owner ruling
//! 2026-12-08). It is **not a gate**: nothing in this module
//! judges, and the gate record carries its readout as a
//! report-only entry that contributes no verdict in either
//! direction (see [`crate::gates::report_m2_cas_comparison`]).
//!
//! The instrument is the measuring stick of the Code Any
//! Shape work (Dyfcalid), implemented here from the estate's
//! re-derivation record — `METRICS.md` in
//! `~/workspace/code-any-shape-space-20261208/` — which pinned
//! the metric's semantics from the publisher's shipped code
//! and outputs and reproduced all 25 published example scores
//! bit-identically with that code. This implementation is
//! written from that description, not from the publisher's
//! source; its sampling chain is the estate's own
//! ([`crate::measure::sample_surface`] over a fixed seed), so
//! its numbers sit in the independent-implementation class the
//! re-derivation measured: within ~0.3% (worst component) of
//! the published values on the cross-checked example, the
//! difference being sampling noise, not semantics.
//!
//! Semantics, exactly as re-derived:
//!
//! - Each mesh is normalised **independently** ("canon1"):
//!   translated so its own bounding-box midpoint sits at the
//!   origin, then uniformly scaled by 1/(its own longest
//!   bounding-box side), so the longest side spans exactly 1.
//!   A degenerate (zero-extent) longest side falls back to a
//!   scale of 1.0. There is **no alignment** beyond this —
//!   no rotation, no registration: the frame is whatever the
//!   two meshes arrive in.
//! - Per mesh, two area-weighted surface sample sets: a
//!   **query** set of 8,192 points and a **target** set of
//!   262,144 points, drawn in the fixed order prediction
//!   query, reference query, prediction target, reference
//!   target, each from the instrument's fixed seed.
//! - Each query point's distance is its Euclidean
//!   nearest-neighbour distance to the *other* mesh's target
//!   set. Two documented quirks ride with the stick and are
//!   stated wherever its number is reported:
//!   1. The publisher's docstring calls this
//!      "point-to-surface", but as implemented — there and
//!      here — it is **point-to-dense-point-cloud**: the
//!      262,144-sample cloud stands in for the surface, so
//!      every distance is biased slightly upward (nearest
//!      sampled point ≥ nearest surface point), shrinking as
//!      density grows.
//!   2. Independent per-mesh normalisation **erases absolute
//!      scale error entirely** (a prediction uniformly twice
//!      too large scores identically) and partially shrinks
//!      non-uniform proportion error, because each mesh's
//!      longest side is forced to 1 on its own.
//! - `chamfer` is the symmetric mean of the two directional
//!   mean distances. The readout also carries the one-sided
//!   p95 (reference→prediction only, linear-interpolation
//!   percentile) and the τ = 0.02 precision/recall/F-score
//!   (fraction of query distances **strictly below** τ in
//!   each direction; F = their harmonic mean). The F-score is
//!   a demo addition in the source work, not a paper metric;
//!   it is carried here so the readout's shape matches the
//!   published `result.json` keys the positive control
//!   compares against.
//!
//! **Non-commensurability, carried verbatim in substance from
//! the re-derivation record:** this Chamfer (mean,
//! unit-edge-normalised, unaligned, threshold 0.02) is **not
//! commensurate** with the estate's M2 bar (Chamfer p95 ≤
//! 5 mm in estate frame after per-segment alignment). Quote
//! them side by side, never as each other. The CAS 0.02
//! success criterion is a *relative* tolerance in the
//! normalised frame; it is never applied, converted, or
//! quoted against the estate bar anywhere in this crate —
//! the readout exists so that two independent instruments
//! reading the same pair can be compared, and any divergence
//! between them is a finding about one of the instruments.

use serde::Serialize;

use crate::geom::bounds;
use crate::measure::{CandidatePart, sample_surface};
use crate::spatial::PointGrid;

/// CAS query samples per side (the published instrument's
/// 8,192).
pub const CAS_QUERY_SAMPLE_COUNT: usize = 8_192;

/// CAS target samples per side (the published instrument's
/// 8,192 × 32 = 262,144 — the dense cloud of quirk 1).
pub const CAS_TARGET_SAMPLE_COUNT: usize = 262_144;

/// The τ of the precision/recall read: 2% of the normalised
/// longest side. A relative tolerance in the normalised
/// frame — recorded here because the readout's shape carries
/// it, **never** as a bar anything is judged against (see
/// the module doc's non-commensurability statement).
pub const CAS_TAU: f32 = 0.02;

/// Fixed seed for the CAS instrument's sampling streams. A
/// constant of the instrument, not a run parameter: the
/// readout is a pure function of the two meshes. The four
/// streams draw in the published order (prediction query,
/// reference query, prediction target, reference target) at
/// seed, seed+1, seed+2, seed+3.
pub const CAS_MEASUREMENT_SEED: u64 = 0xCA5_2026_1208;

/// The CAS Chamfer readout for one (prediction, reference)
/// pair. Numbers only — no verdict exists to take.
#[derive(Debug, Clone, Serialize)]
pub struct CasChamferMeasurement {
    /// Symmetric mean distance, in the normalised frame:
    /// (mean_pred_to_ref + mean_ref_to_pred) / 2.
    pub chamfer: f32,
    /// Mean distance, prediction queries → reference cloud.
    pub mean_pred_to_ref: f32,
    /// Mean distance, reference queries → prediction cloud.
    pub mean_ref_to_pred: f32,
    /// 95th percentile of the reference→prediction distances
    /// (one direction only, as published).
    pub p95_ref_to_pred: f32,
    /// Fraction of prediction→reference query distances
    /// strictly below [`CAS_TAU`].
    pub precision: f32,
    /// Fraction of reference→prediction query distances
    /// strictly below [`CAS_TAU`].
    pub recall: f32,
    /// Harmonic mean of precision and recall (0 when both
    /// are 0). A demo addition in the source work, not a
    /// paper metric; carried for readout-shape parity.
    pub fscore: f32,
    /// Query samples per side.
    pub query_count: usize,
    /// Target samples per side.
    pub target_count: usize,
}

/// Canon1 normalisation: centre on the bounding-box
/// midpoint, scale by 1/(longest bounding-box side), with
/// the published degenerate fallback (a zero longest side
/// scales by 1.0).
fn canon1_normalize(positions: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let (min, max) = bounds(positions);
    let midpoint = [
        (min[0] + max[0]) / 2.0,
        (min[1] + max[1]) / 2.0,
        (min[2] + max[2]) / 2.0,
    ];
    let longest = (max[0] - min[0]).max(max[1] - min[1]).max(max[2] - min[2]);
    let scale = if longest > 0.0 { 1.0 / longest } else { 1.0 };
    positions
        .iter()
        .map(|point| {
            [
                (point[0] - midpoint[0]) * scale,
                (point[1] - midpoint[1]) * scale,
                (point[2] - midpoint[2]) * scale,
            ]
        })
        .collect()
}

/// Linear-interpolation percentile (the numpy default the
/// published instrument's p95 rides on): rank
/// p/100 · (n − 1) into the sorted values, interpolated
/// between its neighbours.
fn percentile_linear(values: &[f32], p: f32) -> f32 {
    assert!(!values.is_empty(), "percentile of an empty set");
    let mut sorted: Vec<f64> = values.iter().map(|value| *value as f64).collect();
    sorted.sort_by(f64::total_cmp);
    let rank = (p as f64 / 100.0) * (sorted.len() - 1) as f64;
    let lower = rank.floor() as usize;
    let upper = (lower + 1).min(sorted.len() - 1);
    let frac = rank - lower as f64;
    (sorted[lower] * (1.0 - frac) + sorted[upper] * frac) as f32
}

fn mean_f32(values: &[f32]) -> f32 {
    let total: f64 = values.iter().map(|value| *value as f64).sum();
    (total / values.len() as f64) as f32
}

fn fraction_below(values: &[f32], tau: f32) -> f32 {
    let below = values.iter().filter(|value| **value < tau).count();
    below as f32 / values.len() as f32
}

fn directional_distances(from: &[[f32; 3]], to_grid: &PointGrid) -> Vec<f32> {
    from.iter().map(|point| to_grid.nearest(*point).1).collect()
}

/// Measure the CAS Chamfer of a prediction mesh against a
/// reference mesh. Both are raw position/index sets in any
/// frame and any units — the instrument normalises each
/// independently (quirk 2) and aligns nothing. A pure
/// function of the two meshes (fixed seeds, fixed sample
/// counts), so twin runs are byte-identical.
///
/// # Panics
/// On a zero-area surface, through [`sample_surface`] — the
/// same internal contract as the estate M2 instrument: a
/// fully degenerate mesh is an intake reject, never a
/// measurement input.
pub fn measure_cas_chamfer(
    prediction: (&[[f32; 3]], &[u32]),
    reference: (&[[f32; 3]], &[u32]),
) -> CasChamferMeasurement {
    let pred_norm = canon1_normalize(prediction.0);
    let ref_norm = canon1_normalize(reference.0);
    // The four sampling streams, in the published draw order.
    let pred_query = sample_surface(
        &pred_norm,
        prediction.1,
        CAS_QUERY_SAMPLE_COUNT,
        CAS_MEASUREMENT_SEED,
    );
    let ref_query = sample_surface(
        &ref_norm,
        reference.1,
        CAS_QUERY_SAMPLE_COUNT,
        CAS_MEASUREMENT_SEED.wrapping_add(1),
    );
    let pred_target = sample_surface(
        &pred_norm,
        prediction.1,
        CAS_TARGET_SAMPLE_COUNT,
        CAS_MEASUREMENT_SEED.wrapping_add(2),
    );
    let ref_target = sample_surface(
        &ref_norm,
        reference.1,
        CAS_TARGET_SAMPLE_COUNT,
        CAS_MEASUREMENT_SEED.wrapping_add(3),
    );
    let ref_grid = PointGrid::new(&ref_target);
    let pred_grid = PointGrid::new(&pred_target);
    let pred_to_ref = directional_distances(&pred_query, &ref_grid);
    let ref_to_pred = directional_distances(&ref_query, &pred_grid);
    let mean_pred_to_ref = mean_f32(&pred_to_ref);
    let mean_ref_to_pred = mean_f32(&ref_to_pred);
    let precision = fraction_below(&pred_to_ref, CAS_TAU);
    let recall = fraction_below(&ref_to_pred, CAS_TAU);
    let fscore = if precision + recall > 0.0 {
        2.0 * precision * recall / (precision + recall)
    } else {
        0.0
    };
    CasChamferMeasurement {
        chamfer: (mean_pred_to_ref + mean_ref_to_pred) / 2.0,
        mean_pred_to_ref,
        mean_ref_to_pred,
        p95_ref_to_pred: percentile_linear(&ref_to_pred, 95.0),
        precision,
        recall,
        fscore,
        query_count: CAS_QUERY_SAMPLE_COUNT,
        target_count: CAS_TARGET_SAMPLE_COUNT,
    }
}

/// Concatenate position/index sets into one geometry
/// (indices offset per set). The CAS instrument reads a
/// whole mesh; callers holding parts merge through here so
/// the merge is the instrument's own, stated once.
pub fn merged_geometry(sets: &[(&[[f32; 3]], &[u32])]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for (set_positions, set_indices) in sets {
        let offset = positions.len() as u32;
        positions.extend_from_slice(set_positions);
        indices.extend(set_indices.iter().map(|index| index + offset));
    }
    (positions, indices)
}

/// [`merged_geometry`] over M2 candidate parts.
pub fn merged_parts_geometry(parts: &[CandidatePart]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let sets: Vec<(&[[f32; 3]], &[u32])> = parts
        .iter()
        .map(|part| (part.positions, part.indices))
        .collect();
    merged_geometry(&sets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{box_mesh, translate};

    #[test]
    fn identical_meshes_read_at_the_cloud_floor() {
        // A mesh against itself cannot read exactly 0.0 —
        // quirk 1: queries are measured against a sampled
        // cloud, not the surface — but at 262,144 targets the
        // floor is ~1e-3 in the normalised frame, an order
        // below every planted signal in this module.
        let (positions, indices) = box_mesh([0.5, 1.75, 0.3]);
        let read = measure_cas_chamfer((&positions, &indices), (&positions, &indices));
        assert!(read.chamfer > 0.0, "cloud read must not be exact-zero");
        assert!(read.chamfer < 0.003, "chamfer {} above the floor", read.chamfer);
        assert_eq!(read.query_count, CAS_QUERY_SAMPLE_COUNT);
        assert_eq!(read.target_count, CAS_TARGET_SAMPLE_COUNT);
    }

    #[test]
    fn twin_runs_are_byte_identical() {
        // Determinism control: the readout is a pure function
        // of the two meshes — two runs serialize identically.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let candidate = translate(&reference, [0.02, 0.0, 0.0]);
        let first = measure_cas_chamfer((&candidate, &indices), (&reference, &indices));
        let second = measure_cas_chamfer((&candidate, &indices), (&reference, &indices));
        assert_eq!(
            serde_json::to_string(&first).expect("serializes"),
            serde_json::to_string(&second).expect("serializes"),
        );
    }

    #[test]
    fn normalisation_erases_uniform_scale_and_translation() {
        // Quirk 2, pinned: a prediction uniformly scaled and
        // translated reads identically (to float rounding) —
        // the stick cannot see absolute scale error, and the
        // test keeps that limitation explicit rather than
        // letting a future reader assume otherwise.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let (candidate, _) = box_mesh([0.55, 1.75, 0.3]);
        let base = measure_cas_chamfer((&candidate, &indices), (&reference, &indices));
        let moved: Vec<[f32; 3]> = candidate
            .iter()
            .map(|point| {
                [
                    point[0] * 3.0 + 10.0,
                    point[1] * 3.0 - 4.0,
                    point[2] * 3.0 + 7.0,
                ]
            })
            .collect();
        let reread = measure_cas_chamfer((&moved, &indices), (&reference, &indices));
        assert!(
            (reread.chamfer - base.chamfer).abs() < 1e-5,
            "scaled+translated read {} vs base {}",
            reread.chamfer,
            base.chamfer
        );
    }

    #[test]
    fn planted_widening_moves_the_readout_materially() {
        // Planted control: widening the candidate box 60% in
        // X (longest side unchanged, so normalisation cannot
        // shrink it away) must move the CAS read well clear
        // of the identical-mesh floor.
        let (reference, indices) = box_mesh([0.5, 1.75, 0.3]);
        let floor = measure_cas_chamfer((&reference, &indices), (&reference, &indices));
        let (candidate, _) = box_mesh([0.8, 1.75, 0.3]);
        let degraded = measure_cas_chamfer((&candidate, &indices), (&reference, &indices));
        assert!(
            degraded.chamfer > 0.01,
            "degraded chamfer {} not material",
            degraded.chamfer
        );
        assert!(
            degraded.chamfer > 5.0 * floor.chamfer,
            "degraded {} vs floor {}",
            degraded.chamfer,
            floor.chamfer
        );
        assert!(
            degraded.p95_ref_to_pred > floor.p95_ref_to_pred,
            "the one-sided p95 must move too"
        );
    }
}
