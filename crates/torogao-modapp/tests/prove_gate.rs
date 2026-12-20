//! Schisma gate-position battery for the Modification App
//! title embedding (evaluation of record 2026-12-19 §3,
//! reduced four-check subset): the full registry evaluated
//! over the crate's data of record.

use std::path::PathBuf;

use torogao_modapp::prove::{Roots, run_prove};

#[test]
fn prove_gate_full_registry() {
    let roots = Roots {
        crate_root: PathBuf::from(env!("CARGO_MANIFEST_DIR")),
    };
    let scratch = std::env::temp_dir().join(format!("modapp-prove-gate-{}", std::process::id()));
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
        (4, 0, 0),
        "all four checks PASS at the gate position"
    );
    assert_eq!(report.evaluation.verdict(), "PASS");
    assert!(report.verdict_record.is_file());
    let _ = std::fs::remove_dir_all(&scratch);
}
