//! The Step 1 replay and interactive-rate gates
//! (SPEC §8(a), Step 1 scope): stroke-log replay
//! reproduces geometry byte-identically 5/5 at the
//! 18k, 34k and 249,836-class fixtures, and stroke
//! commands on the 34k fixture meet the 60 commands/s
//! bar. Run in release — the gate of record is
//! `cargo test --release`.

use torogao_phase3::bench::{GATE_SIZES, run_rate, run_replay};

#[test]
fn replay_byte_identical_5of5_at_all_gate_sizes() {
    for target in GATE_SIZES {
        let strokes = if target > 100_000 { 10 } else { 40 };
        let report = run_replay(target, strokes).unwrap();
        assert_eq!(
            report.replay_identical, 5,
            "replay at target {target} ({} verts): {}/5 identical, hash {}",
            report.vertices, report.replay_identical, report.hash
        );
    }
}

#[test]
fn interactive_rate_on_34k_fixture() {
    let report = run_rate(200).unwrap();
    assert!(
        report.interactive_pass,
        "mean {} µs/command ({} commands/s) against the {} µs bar on {} verts",
        report.mean_command_us,
        report.commands_per_sec,
        report.interactive_bar_us,
        report.vertices
    );
}
