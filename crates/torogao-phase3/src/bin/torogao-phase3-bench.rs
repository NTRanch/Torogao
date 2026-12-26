//! The Step 1 + Step 2 gate measurement binary: the
//! replay leg (stroke-log replay byte-identical 5/5 at
//! the three gate sizes), the interactive-rate leg
//! (stroke commands on the 34k fixture against the
//! 16,667 µs bar), and the Step 2 legs — split
//! determinism (5/5 at the working sizes), cross-level
//! replay (set_level + strokes at two levels, 5/5 at
//! 18k / 34k and at the subdivided stress case: level 1
//! built on the 249,836-class base), and the
//! interactive rate at level 1 on the subdivided 34k
//! fixture. Printed as one JSON report. Measurements
//! only — the verdicts are computed from the measured
//! values against the bars named in SPEC §8(a).

#![forbid(unsafe_code)]

use torogao_phase3::bench::{
    GATE_SIZES, run_multires_replay, run_rate, run_rate_at_level, run_replay,
    run_split_determinism, run_subdivided_stress,
};

fn rate_json(r: &torogao_phase3::bench::RateReport) -> serde_json::Value {
    serde_json::json!({
        "commands": r.commands,
        "vertices": r.vertices,
        "elapsed_us": r.elapsed_us,
        "mean_command_us": r.mean_command_us,
        "commands_per_sec": r.commands_per_sec,
        "interactive_bar_us": r.interactive_bar_us,
        "interactive_pass": r.interactive_pass,
    })
}

fn multires_json(r: &torogao_phase3::bench::MultiresReplayReport) -> serde_json::Value {
    serde_json::json!({
        "target": r.target,
        "base_vertices": r.base_vertices,
        "level1_vertices": r.level1_vertices,
        "commands": r.commands,
        "hash": r.hash,
        "replay_identical": r.replay_identical,
        "replays": r.replays,
    })
}

fn main() {
    let strokes_for = |target: usize| if target > 100_000 { 10 } else { 40 };
    let mut replay = Vec::new();
    for target in GATE_SIZES {
        match run_replay(target, strokes_for(target)) {
            Ok(report) => replay.push(serde_json::json!({
                "target": report.target,
                "vertices": report.vertices,
                "strokes": report.strokes,
                "hash": report.hash,
                "replay_identical": report.replay_identical,
                "replays": report.replays,
            })),
            Err(e) => {
                eprintln!("replay leg failed at target {target}: {e}");
                std::process::exit(1);
            }
        }
    }
    let rate = match run_rate(200) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rate leg failed: {e}");
            std::process::exit(1);
        }
    };
    let mut split = Vec::new();
    for target in [18_000usize, 34_000] {
        match run_split_determinism(target) {
            Ok(report) => split.push(serde_json::json!({
                "target": report.target,
                "base_vertices": report.base_vertices,
                "level1_vertices": report.level1_vertices,
                "level1_faces": report.level1_faces,
                "hash": report.hash,
                "identical": report.identical,
                "replays": report.replays,
            })),
            Err(e) => {
                eprintln!("split leg failed at target {target}: {e}");
                std::process::exit(1);
            }
        }
    }
    let mut multires = Vec::new();
    for target in [18_000usize, 34_000] {
        match run_multires_replay(target, 14) {
            Ok(report) => multires.push(multires_json(&report)),
            Err(e) => {
                eprintln!("multires replay leg failed at target {target}: {e}");
                std::process::exit(1);
            }
        }
    }
    let stress = match run_subdivided_stress() {
        Ok(report) => multires_json(&report),
        Err(e) => {
            eprintln!("subdivided stress leg failed: {e}");
            std::process::exit(1);
        }
    };
    let rate_level = match run_rate_at_level(200) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("rate-at-level leg failed: {e}");
            std::process::exit(1);
        }
    };
    let report = serde_json::json!({
        "replay": replay,
        "rate": rate_json(&rate),
        "step2": {
            "split": split,
            "multires_replay": multires,
            "subdivided_stress": stress,
            "rate_at_level1": rate_json(&rate_level),
        }
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
}
