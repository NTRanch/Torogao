//! The physics gate as a cargo test: every hand-computed fixture
//! row of physics_gate.py's port must pass (36 rows).

use torogao_foundry::physics_gate;

#[test]
fn physics_gate_all_rows_pass() {
    let rows = physics_gate::collect_rows();
    assert_eq!(rows.len(), 36, "expected the gate's 36 rows");
    let failed: Vec<&str> = rows
        .iter()
        .filter(|r| !r["pass"].as_bool().unwrap_or(false))
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(failed.is_empty(), "failing rows: {:?}", failed);
}
