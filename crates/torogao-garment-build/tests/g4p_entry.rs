//! G4-P harness entry-point guard (DESIGN.md
//! posed-envelope-pose-dependent-20261203 §4.1/§4.3 T2): the
//! posed census is productised as one named entry point in this
//! crate's tooling — tools/g4p.py, a wrapper over the
//! posed-envelope3 crate's census instrument. This test guards
//! the entry point's presence and its wiring to the instrument
//! of record; the forwarding-fidelity smoke (identical census
//! output through the entry point vs the bare instrument) runs
//! in the tranche runner, not here.

use std::path::Path;

#[test]
fn g4p_entry_point_exists_and_names_the_census() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tools")
        .join("g4p.py");
    let text = std::fs::read_to_string(&path)
        .expect("tools/g4p.py must exist (G4-P harness entry point)");
    assert!(
        text.contains("g4p_census.py"),
        "g4p.py must forward to the posed-envelope3 census instrument"
    );
    assert!(
        text.contains("posed-envelope3"),
        "g4p.py must resolve the census from the posed-envelope3 crate"
    );
}
