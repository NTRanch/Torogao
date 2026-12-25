//! Schisma gate-position battery for the Maji_Iki title
//! embedding (evaluation of record 2026-12-19 §3, embedding
//! shape item 3a): the full prove registry evaluated at the S4
//! gate position, over the same fixture data the S4 gate verifies
//! (`MAJI_IKI_S1_DIR` / `MAJI_IKI_CSV_DIR` override the tracked
//! `tests/fixtures` defaults), with the frame
//! pack emitted at the render position and judged through the
//! ghostpop external probe when it is installed
//! (`MAJI_IKI_GHOSTPOP_HOME`).
//!
//! Without the probe the frame checks must come back ERROR by
//! name — never PASS — and the six title checks must PASS.
//! With the probe, all eight checks PASS over the title's own
//! emitted pack.

use std::path::PathBuf;

use torogao_maji_iki_core::prove::{Roots, emit_pack, run_prove};

fn seat_dir(env: &str, rel: &str) -> PathBuf {
    if let Ok(dir) = std::env::var(env) {
        return PathBuf::from(dir);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

#[test]
fn prove_gate_full_registry_at_s4_position() {
    let mut roots = Roots::from_env();
    roots.s1_dir = seat_dir("MAJI_IKI_S1_DIR", "tests/fixtures/s1-in");
    roots.csv_dir = seat_dir("MAJI_IKI_CSV_DIR", "tests/fixtures/csv");

    let scratch = std::env::temp_dir().join(format!("maji-iki-prove-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let pack_dir = scratch.join("pack-8602");
    emit_pack(&roots, 8602, &pack_dir).expect("pack emission at the S4 position");
    assert!(
        pack_dir.join("pack.json").is_file(),
        "pack manifest emitted"
    );
    assert!(pack_dir.join("zones.json").is_file(), "pack zones emitted");
    roots.pack_dir = pack_dir;

    let data_dir = scratch.join("proving");
    let report = run_prove(&roots, &data_dir).expect("proving run");
    let (pass, fail, error) = report.evaluation.counts();
    for result in &report.evaluation.results {
        println!(
            "prove-gate {}: {} (expected {}, observed {:?})",
            result.id,
            result.outcome.as_str(),
            result.expected,
            result.observed
        );
    }
    let by_id = |id: &str| {
        report
            .evaluation
            .results
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("check {id} registered"))
    };
    for id in [
        "spec-freeze-verdict",
        "asset-census-agree",
        "document-conformance",
        "replay-determinism",
        "assets-complete",
        "save-roundtrip",
    ] {
        assert_eq!(
            by_id(id).outcome,
            schisma::Outcome::Pass,
            "{id} must PASS at the gate position"
        );
    }
    if roots.probe_home.is_some() {
        assert_eq!(
            (pass, fail, error),
            (8, 0, 0),
            "with the ghostpop probe installed, all eight checks PASS"
        );
        assert_eq!(report.evaluation.verdict(), "PASS");
    } else {
        for id in ["frame-ghost-clean", "frame-pop-clean"] {
            let result = by_id(id);
            assert_eq!(
                result.outcome,
                schisma::Outcome::Error,
                "{id} without the probe is ERROR, never a silent PASS"
            );
            assert!(
                result
                    .note
                    .as_deref()
                    .unwrap_or("")
                    .contains("ghostpop probe absent"),
                "{id} names the absent probe: {:?}",
                result.note
            );
        }
    }
    assert!(
        report.verdict_record.is_file(),
        "verdict record written: {}",
        report.verdict_record.display()
    );
    let _ = std::fs::remove_dir_all(&scratch);
}
