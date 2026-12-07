//! Trial runner for the blink conformance gate (GAP-10 /
//! T6): runs the gate over a real clip against a facestate
//! recipe table's blink declaration, then over two planted
//! controls built from the same clip in memory — the blink
//! pulses removed (must TRIP `blink_events_occur`) and the
//! pulses re-spaced outside the declared band (must TRIP
//! `blink_spacing_band`) — and a twin run for determinism.
//!
//! Usage: blink_gate_trial <clip.json> <recipes.json>

use std::process::ExitCode;

use torogao_format::{
    BlinkReport, SubGateStatus, parse_clip2, parse_recipe_table, verify_blink_conformance,
};

fn print_report(label: &str, report: &BlinkReport) {
    let m = &report.measurement;
    println!("== {label}");
    println!(
        "channel {} rest {:.4} range {:.4} pulses {}",
        m.channel,
        m.rest_value,
        m.channel_range,
        m.pulses.len()
    );
    for (i, pulse) in m.pulses.iter().enumerate() {
        println!(
            "pulse {} centre_frame {:.2} centre_seconds {:.4} peak_frame {} peak {:.4} half_depth_width_seconds {:.4}",
            i + 1,
            pulse.centre_frame,
            pulse.centre_seconds,
            pulse.peak_frame,
            pulse.peak_value,
            pulse.half_depth_width_seconds
        );
    }
    println!("gaps_seconds {:?}", m.gaps_seconds);
    println!("leading_gap_seconds {:?}", m.leading_gap_seconds);
    println!("trailing_gap_seconds {:?}", m.trailing_gap_seconds);
    for gate in &report.sub_gates {
        let status = match gate.status {
            SubGateStatus::Pass => "PASS",
            SubGateStatus::Tripped => "TRIPPED",
            SubGateStatus::HeldUntested => "HELD-UNTESTED",
        };
        println!("sub_gate {} {}", gate.name, status);
        for problem in &gate.problems {
            println!("  problem: {problem}");
        }
    }
    println!("verdict {}", if report.passed() { "PASS" } else { "FAIL" });
}

fn variant_without_blink(bytes: &[u8]) -> Vec<u8> {
    let mut doc: serde_json::Value = serde_json::from_slice(bytes).expect("clip is JSON");
    for channel in doc["channels"].as_array_mut().expect("channels array") {
        if channel["target"]["name"] == "Blink" {
            channel["keys"] = serde_json::json!([
                {"frame": 0, "interp": "linear", "value": 1.0},
                {"frame": 504, "interp": "linear", "value": 1.0}
            ]);
        }
    }
    serde_json::to_vec(&doc).expect("serializes")
}

fn variant_respaced(bytes: &[u8]) -> Vec<u8> {
    let mut doc: serde_json::Value = serde_json::from_slice(bytes).expect("clip is JSON");
    let mut keys = Vec::new();
    for centre in [96_i64, 480] {
        for (frame, value) in [(centre - 3, 1.0), (centre, 0.0), (centre + 3, 1.0)] {
            keys.push(serde_json::json!({"frame": frame, "interp": "linear", "value": value}));
        }
    }
    for channel in doc["channels"].as_array_mut().expect("channels array") {
        if channel["target"]["name"] == "Blink" {
            channel["keys"] = serde_json::Value::Array(keys.clone());
        }
    }
    serde_json::to_vec(&doc).expect("serializes")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: blink_gate_trial <clip.json> <recipes.json>");
        return ExitCode::from(2);
    }
    let raw_bytes = std::fs::read(&args[1]).expect("read clip");
    // The Pell finished-class clip is a proof-harness document
    // in the /2 channel shape (its own document_kind says so):
    // it carries no `rig` binding, which parse_clip2 requires.
    // Inject a placeholder rig name into the in-memory copy
    // only; the file on disk is untouched, and rig binding is
    // the freeze pipeline's gate, not this gate's.
    let clip_bytes = {
        let mut doc: serde_json::Value = serde_json::from_slice(&raw_bytes).expect("clip is JSON");
        if doc.get("rig").is_none() {
            println!("note: clip carries no rig field; injecting placeholder rig name in memory");
            doc["rig"] = serde_json::json!("pell-proof-harness");
        }
        // The harness shape also writes `loop` as a bare
        // boolean; the /2 parser wants the loop range object
        // (or null). `true` over the full range is the
        // harness's meaning (its range is 0..=504 and the
        // finished lane verified loop closure f504 == f0).
        if doc.get("loop").and_then(serde_json::Value::as_bool) == Some(true) {
            println!("note: clip loop is a bare boolean; expanding to the full range in memory");
            doc["loop"] = doc["range"].clone();
        }
        serde_json::to_vec(&doc).expect("serializes")
    };
    let recipes_text = std::fs::read_to_string(&args[2]).expect("read recipes");
    let table = parse_recipe_table(&recipes_text).expect("parse recipe table");
    let declaration = &table.blink;
    println!(
        "declaration interval {:?} duration {} suppress_when {:?}",
        declaration.interval_seconds,
        declaration.duration_seconds,
        declaration
            .suppress_when
            .iter()
            .map(|r| format!("{}>{}", r.channel, r.gt))
            .collect::<Vec<_>>()
    );

    let clip = parse_clip2(&clip_bytes).expect("parse trial clip");
    let report = verify_blink_conformance(&clip, declaration, "Blink").expect("gate runs");
    print_report("trial: pell_idle_long", &report);

    let twin = verify_blink_conformance(&clip, declaration, "Blink").expect("gate runs");
    println!("twin_run_identical {}", twin == report);

    let stripped = parse_clip2(&variant_without_blink(&clip_bytes)).expect("parse control A");
    let report_a = verify_blink_conformance(&stripped, declaration, "Blink").expect("gate runs");
    print_report("planted control A: blink pulses removed", &report_a);

    let respaced = parse_clip2(&variant_respaced(&clip_bytes)).expect("parse control B");
    let report_b = verify_blink_conformance(&respaced, declaration, "Blink").expect("gate runs");
    print_report("planted control B: spacing outside band", &report_b);

    ExitCode::SUCCESS
}
