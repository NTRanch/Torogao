//! Fixture-level gates for the environment/1 factory.
//!
//! Proving levels (construction fixtures, authored for this
//! commission — no quality claim beyond the gates):
//!   * `level-room-kit.json`    — one interior room from a kit.
//!   * `level-two-floor.json`   — three rooms + a stair portal.
//!     Planted controls (must FAIL their named gate):
//!   * `level-disconnected.json`       — T-G1 (disconnected room).
//!   * `level-connector-mismatch.json` — A-G2 (door faces a wall).
//!     Plus the twin-run determinism control and the tamper control.

use torogao_env_factory::{build, verify_record};

fn fixture(name: &str) -> String {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn catalogue() -> String {
    fixture("catalogue.json")
}

fn gate(gates: &[torogao_env_factory::GateResult], name: &str) -> torogao_env_factory::GateResult {
    gates
        .iter()
        .find(|g| g.gate == name)
        .unwrap_or_else(|| panic!("gate {name} missing"))
        .clone()
}

#[test]
fn room_kit_level_passes_all_gates() {
    let (record, gates) = build(&catalogue(), &fixture("level-room-kit.json")).unwrap();
    assert!(
        torogao_env_factory::all_pass(&gates),
        "gates: {gates:?}\nrecord:\n{record}"
    );
    // The held gates, by name, now run and pass on a real consumer.
    for name in ["A-G2", "T-G1", "T-G2", "T-G4", "T-G5"] {
        assert!(gate(&gates, name).pass, "{name} should pass");
        assert!(record.contains(&format!("gate {name} PASS")));
    }
    assert!(verify_record(&record).is_ok());
}

#[test]
fn two_floor_level_walks_the_vertical_transition() {
    let (_record, gates) = build(&catalogue(), &fixture("level-two-floor.json")).unwrap();
    assert!(torogao_env_factory::all_pass(&gates), "gates: {gates:?}");
    let walk = gate(&gates, "T-G1");
    let evidence = walk.evidence.join("\n");
    assert!(
        evidence.contains("across 2 floor(s)"),
        "walk must cross the stair portal:\n{evidence}"
    );
    for room in ["hall", "corridor", "study", "loft"] {
        assert!(
            evidence.contains(&format!("room '{room}' visited")),
            "room {room} not visited:\n{evidence}"
        );
    }
}

#[test]
fn twin_run_is_byte_identical() {
    let (a, _) = build(&catalogue(), &fixture("level-two-floor.json")).unwrap();
    let (b, _) = build(&catalogue(), &fixture("level-two-floor.json")).unwrap();
    assert_eq!(a, b);
}

#[test]
fn planted_control_disconnected_room_fails_tg1() {
    let (_record, gates) = build(&catalogue(), &fixture("level-disconnected.json")).unwrap();
    let walk = gate(&gates, "T-G1");
    assert!(!walk.pass, "disconnected room must fail T-G1");
    assert!(
        walk.evidence.join("\n").contains("'cellar'"),
        "failure must name the room: {:?}",
        walk.evidence
    );
    // The defect is traversal only: the other gates still pass.
    for name in ["A-G2", "T-G2", "T-G4", "T-G5"] {
        assert!(gate(&gates, name).pass, "{name} should still pass");
    }
}

#[test]
fn planted_control_connector_mismatch_fails_ag2() {
    let (_record, gates) = build(&catalogue(), &fixture("level-connector-mismatch.json")).unwrap();
    let parity = gate(&gates, "A-G2");
    assert!(!parity.pass, "door facing a wall must fail A-G2");
    assert!(
        parity.evidence.join("\n").contains("wall-door-4i"),
        "failure must name the piece: {:?}",
        parity.evidence
    );
    // A-G2 is the only failing gate in this control.
    for name in ["T-G1", "T-G2", "T-G4", "T-G5"] {
        assert!(gate(&gates, name).pass, "{name} should still pass");
    }
}

#[test]
fn tampered_record_is_refused() {
    let (record, _) = build(&catalogue(), &fixture("level-room-kit.json")).unwrap();
    let pos = record.find("kitchen").unwrap();
    let mut bytes = record.into_bytes();
    bytes[pos] = b'X';
    let tampered = String::from_utf8(bytes).unwrap();
    let err = verify_record(&tampered).unwrap_err();
    assert!(err.0.contains("mismatch"), "{err}");
}
