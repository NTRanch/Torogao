//! Schisma gate-position battery for the Hypnosis Master title
//! embedding (evaluation of record 2026-12-19 §3): the full
//! six-check registry evaluated over the title's data tree of
//! record (the sibling title crate's `data/`, or
//! `HYPNOSIS_DATA_DIR`).

use std::path::PathBuf;

use torogao_hypnosis_core::prove::{Roots, run_prove};

#[test]
fn prove_gate_full_registry() {
    let data_root = std::env::var_os("HYPNOSIS_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../torogao-hypnosis/data")
        });
    let roots = Roots { data_root };
    let scratch = std::env::temp_dir().join(format!("hypnosis-prove-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let report = run_prove(&roots, &scratch.join("proving")).expect("proving run");
    for result in &report.evaluation.results {
        println!(
            "prove-gate {}: {} (expected {}, observed {:?})",
            result.id,
            result.outcome.as_str(),
            result.expected,
            result.observed
        );
    }
    assert_eq!(
        report.evaluation.counts(),
        (6, 0, 0),
        "all six checks PASS at the gate position"
    );
    assert_eq!(report.evaluation.verdict(), "PASS");
    assert!(report.verdict_record.is_file());
    let _ = std::fs::remove_dir_all(&scratch);
}
