//! The Step 1 gate measurement binary: the replay leg
//! (stroke-log replay byte-identical 5/5 at the three
//! gate sizes) and the interactive-rate leg (stroke
//! commands on the 34k fixture against the 16,667 µs
//! bar), printed as one JSON report. Measurements only
//! — the verdicts are computed from the measured
//! values against the bars named in SPEC §8(a).

#![forbid(unsafe_code)]

use torogao_phase3::bench::{GATE_SIZES, run_rate, run_replay};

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
    let report = serde_json::json!({
        "replay": replay,
        "rate": {
            "commands": rate.commands,
            "vertices": rate.vertices,
            "elapsed_us": rate.elapsed_us,
            "mean_command_us": rate.mean_command_us,
            "commands_per_sec": rate.commands_per_sec,
            "interactive_bar_us": rate.interactive_bar_us,
            "interactive_pass": rate.interactive_pass,
        }
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
}
