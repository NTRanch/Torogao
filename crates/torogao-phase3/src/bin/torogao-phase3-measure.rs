//! The Step 3 + Step 4 gate measurement binary:
//! prints one JSON report per mode. `step3` runs the
//! gate-(a) head sculpt (symmetry, manifoldness,
//! replay at the working size), the gate-(b) retopo
//! chain with this tree's A10-class head legs, and
//! the gate-(c) UV legs on the retopo output and on
//! the ZZZ Class A proxy (the bench sphere at the
//! 18,000 gate size, standing in for a Class A
//! reference mesh — named a proxy in the ledger).
//! Measurements only — the verdicts are computed from
//! the measured values against the bars named in
//! SPEC §8.

#![forbid(unsafe_code)]

use torogao_phase3::bench::{
    head_uv_seams, run_head_sculpt, run_retopo, run_uv_task, run_viewport_report, sphere_doc,
    sphere_uv_seams,
};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    match mode.as_str() {
        "step3" => step3(),
        "step4" => step4(),
        _ => {
            eprintln!("usage: torogao-phase3-measure step3|step4 [still.bmp]");
            std::process::exit(2);
        }
    }
}

/// `step4 [still.bmp]`: the gate-(d) viewport legs.
/// With a path argument, the §8(a) fixture-class
/// still of the sculpted head is written there.
fn step4() {
    let still = std::env::args().nth(2);
    let report = match run_viewport_report(still.as_deref().map(std::path::Path::new)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("viewport report failed: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
}

fn step3() {
    let (mut stack, head) = match run_head_sculpt() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("head sculpt failed: {e}");
            std::process::exit(1);
        }
    };
    let (retopo_doc, retopo) = match run_retopo(&mut stack) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("retopo failed: {e}");
            std::process::exit(1);
        }
    };
    let uv_head = match run_uv_task(&retopo_doc, &head_uv_seams()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("uv head task failed: {e}");
            std::process::exit(1);
        }
    };
    let proxy = sphere_doc(18_000, "zzz-class-a-proxy");
    let uv_proxy = match run_uv_task(&proxy, &sphere_uv_seams(&proxy)) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("uv proxy task failed: {e}");
            std::process::exit(1);
        }
    };
    let uv_json = |u: &torogao_phase3::bench::UvReport| {
        serde_json::json!({
            "charts": u.charts,
            "face_density_px_per_mm": u.face_density,
            "min_density_px_per_mm": u.min_density,
            "density_ratio": u.density_ratio,
            "face_density_region_px_per_mm": u.face_density_region,
            "min_density_region_px_per_mm": u.min_density_region,
            "density_ratio_region": u.density_ratio_region,
            "distortion_mean": u.distortion_mean,
            "distortion_p95": u.distortion_p95,
            "flipped_faces": u.flipped_faces,
            "overlapping_pairs": u.overlapping_pairs,
            "occupancy": u.occupancy,
            "occupancy_by_region": u.occupancy_by_region,
            "atlases": u.atlases,
            "uv_hash": u.uv_hash,
            "repair_fixes_handed": u.repair_fixes,
            "feedback_rounds": u.feedback_rounds,
            "feedback_splits": u.feedback_splits,
            "feedback_defective_charts": u.feedback_defective_charts,
            "feedback_returned_round": u.feedback_returned_round,
        })
    };
    let report = serde_json::json!({
        "gate_a_head": {
            "cage_vertices": head.cage_vertices,
            "cage_faces": head.cage_faces,
            "cage_hash": head.cage_hash,
            "working_vertices": head.working_vertices,
            "working_faces": head.working_faces,
            "strokes": head.strokes,
            "sculpt_hash": head.sculpt_hash,
            "replay_identical": head.replay_identical,
            "replays": head.replays,
            "symmetry_max_divergence": head.symmetry_max_divergence,
            "head_width": head.head_width,
            "symmetry_budget_abs": head.symmetry_budget,
            "symmetry_pass": head.symmetry_max_divergence <= head.symmetry_budget,
            "manifold_bad_edges": head.manifold_bad_edges,
            "degenerate_faces": head.degenerate_faces,
            "vertex_count_unchanged": head.vertex_count_unchanged,
        },
        "gate_b_retopo": {
            "vertices": retopo.vertices,
            "faces": retopo.faces,
            "quads": retopo.quads,
            "quad_ratio": retopo.quad_ratio,
            "manifold_bad_edges": retopo.manifold_bad_edges,
            "degenerate_faces": retopo.degenerate_faces,
            "a10_bone_census_diff": retopo.a10_bone_census_diff,
            "a10_max_angle_error_deg": retopo.a10_max_angle_error_deg,
            "a10_leak_fraction": retopo.a10_leak_fraction,
            "a10_leak_source_carried": retopo.a10_leak_source_carried,
            "a10_leak_transfer_introduced": retopo.a10_leak_transfer_introduced,
            "a10_leak_carried_donor_below": retopo.a10_leak_carried_donor_below,
            "a10_leak_carried_donor_above": retopo.a10_leak_carried_donor_above,
        },
        "gate_c_uv_head": uv_json(&uv_head),
        "gate_c_uv_proxy": uv_json(&uv_proxy),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
}
