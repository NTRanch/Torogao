//! The proving set (C7): the estate's three worked part
//! instances, one per medium leg, plus the planted controls.
//!
//! - 3D: the ZZZ Yanagi extraction-to-build-spec/1 (C6's
//!   converted instance — 21 parts, 242 anchors, 52 Fac_
//!   morphs; names/counts/hashes only, per the source terms).
//! - Live2D: the radium-live2d cubism-creation-handoff/1
//!   packet (F3 — 29 parts, 128 drawables, 100 deformers,
//!   69 parameters; CC0 holding, structure only).
//! - Pixel: the C9 valid-scout manifest (4 parts incl. a
//!   swap-group variant pair), plus C6's flat fixture
//!   part-spec for the flat leg.
//!
//! Planted controls, in the same run as the clean accepts
//! (verifier clause): a pivot deliberately offset out of its
//! part, a swapped draw order, and a tampered hash binding
//! must each fail by name. A clean accept without tripped
//! controls is UNVERIFIED, not PASS.

use serde_json::Value;
use torogao_part_assembly::assemble::assemble_bytes;
use torogao_part_assembly::common::canonical_json;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|err| panic!("read fixture {path}: {err}"))
}

fn gate_row<'a>(
    report: &'a torogao_part_assembly::gates::GateReport,
    gate: &str,
    part: Option<&str>,
) -> &'a torogao_part_assembly::gates::GateRow {
    report
        .rows
        .iter()
        .find(|row| row.gate == gate && row.part.as_deref() == part)
        .unwrap_or_else(|| panic!("no gate row {gate} / {part:?}"))
}

#[test]
fn yanagi_3d_assembles_and_gates_pass() {
    let assembled = assemble_bytes(&fixture("yanagi.build-spec.json"))
        .expect("the Yanagi build-spec must assemble");
    assert!(
        assembled.gates.passed(),
        "gate failures: {:?}",
        assembled
            .gates
            .failures()
            .iter()
            .map(|row| (row.gate, row.part.clone(), row.detail.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        assembled.input_hash_verified,
        "the C6 W-5 binding must recompute"
    );
    let stack = assembled
        .document
        .get("stack")
        .and_then(Value::as_array)
        .expect("stack");
    assert_eq!(stack.len(), 21, "21 parts in the Yanagi inventory");
    let skeleton = assembled
        .document
        .get("skeleton")
        .and_then(Value::as_array)
        .expect("skeleton");
    assert_eq!(skeleton.len(), 242, "242 anchors");
    assert_eq!(
        assembled
            .document
            .get("face_panel")
            .and_then(|panel| panel.get("morph_count"))
            .and_then(Value::as_i64),
        Some(52),
        "52 Fac_ morphs carried"
    );
}

#[test]
fn radium_live2d_assembles_and_gates_pass() {
    let assembled =
        assemble_bytes(&fixture("radium.packet.json")).expect("the radium packet must assemble");
    assert!(
        assembled.gates.passed(),
        "gate failures: {:?}",
        assembled
            .gates
            .failures()
            .iter()
            .map(|row| (row.gate, row.part.clone(), row.detail.clone()))
            .collect::<Vec<_>>()
    );
    let stack = assembled
        .document
        .get("stack")
        .and_then(Value::as_array)
        .expect("stack");
    assert_eq!(stack.len(), 128, "128 drawables in render order");
}

#[test]
fn scout_pixel_assembles_gates_pass_and_roundtrips() {
    let assembled =
        assemble_bytes(&fixture("valid-scout.json")).expect("the scout manifest must assemble");
    assert!(
        assembled.gates.passed(),
        "gate failures: {:?}",
        assembled
            .gates
            .failures()
            .iter()
            .map(|row| (row.gate, row.part.clone(), row.detail.clone()))
            .collect::<Vec<_>>()
    );
    assert!(
        gate_row(&assembled.gates, "ROUNDTRIP_FIELDS", None).passed,
        "the pixel round-trip must hold on the clean fixture"
    );
    assert!(
        gate_row(&assembled.gates, "SEAM_CONTINUITY", None).passed,
        "the scout's abutting seams must carry pixels"
    );
}

#[test]
fn flat_fixture_assembles_and_gates_pass() {
    let assembled = assemble_bytes(&fixture("fixture.part-spec.json"))
        .expect("the C6 flat fixture must assemble");
    assert!(
        assembled.gates.passed(),
        "gate failures: {:?}",
        assembled
            .gates
            .failures()
            .iter()
            .map(|row| (row.gate, row.part.clone(), row.detail.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn twin_run_is_byte_identical() {
    for name in [
        "yanagi.build-spec.json",
        "radium.packet.json",
        "valid-scout.json",
        "fixture.part-spec.json",
    ] {
        let bytes = fixture(name);
        let first = assemble_bytes(&bytes).expect("first run");
        let second = assemble_bytes(&bytes).expect("second run");
        assert_eq!(
            canonical_json(&first.document),
            canonical_json(&second.document),
            "{name}: assembly bytes diverged between runs"
        );
        assert_eq!(
            first.gates.to_document("x"),
            second.gates.to_document("x"),
            "{name}: gate report diverged between runs"
        );
    }
}

#[test]
fn control_offset_pivot_fails_by_name() {
    // Planted control: the scout torso's pivot is offset out
    // of its part (on-grid, so placement — not gridding — is
    // the failing cause). PIVOT_PLACEMENT must trip for torso
    // and the verdict must be fail.
    let mut spec: Value = serde_json::from_slice(&fixture("valid-scout.json")).unwrap();
    for part in spec.get_mut("parts").unwrap().as_array_mut().unwrap() {
        if part.get("id").and_then(Value::as_str) == Some("torso") {
            part["pivot"]["y"] = Value::from(24);
        }
    }
    let assembled = assemble_bytes(&serde_json::to_vec(&spec).unwrap())
        .expect("a well-formed spec with a bad pivot still assembles to a verdict");
    assert!(
        !assembled.gates.passed(),
        "the offset pivot must fail the assembly"
    );
    let row = gate_row(&assembled.gates, "PIVOT_PLACEMENT", Some("torso"));
    assert!(
        !row.passed,
        "PIVOT_PLACEMENT must trip for torso: {}",
        row.detail
    );
}

#[test]
fn control_swapped_draw_order_fails_by_name() {
    // Planted control: swap the draw orders of the first two
    // Yanagi parts. The declared order now disagrees with the
    // census material order the inventory array carries.
    let mut spec: Value = serde_json::from_slice(&fixture("yanagi.build-spec.json")).unwrap();
    // The spec hash no longer recomputes after mutation; the
    // builder verifies the binding at ingest, so strip it —
    // this control targets the draw-order gate, not the hash
    // gate (which has its own control below).
    spec.as_object_mut().unwrap().remove("hash_binding");
    let parts = spec
        .get_mut("part_inventory")
        .unwrap()
        .as_array_mut()
        .unwrap();
    let first = parts[0]["draw_order"].clone();
    let second = parts[1]["draw_order"].clone();
    parts[0]["draw_order"] = second;
    parts[1]["draw_order"] = first;
    let assembled = assemble_bytes(&serde_json::to_vec(&spec).unwrap())
        .expect("a well-formed spec with swapped orders still assembles to a verdict");
    assert!(!assembled.gates.passed());
    let row = gate_row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT", None);
    assert!(
        !row.passed,
        "the swap must trip source agreement: {}",
        row.detail
    );
    // Uniqueness still holds — the failure is the agreement
    // gate, not the total gate. The distinction is the point.
    assert!(gate_row(&assembled.gates, "DRAW_ORDER_TOTAL", None).passed);
}

#[test]
fn control_tampered_hash_is_refused() {
    // Planted control: change a measured value, keep the
    // hash. Ingest must refuse with HASH_MISMATCH (W-5).
    let mut spec: Value = serde_json::from_slice(&fixture("yanagi.build-spec.json")).unwrap();
    spec["proportions"]["height_native"] = Value::from(99.0);
    let err = assemble_bytes(&serde_json::to_vec(&spec).unwrap())
        .expect_err("a tampered spec must be refused at ingest");
    assert_eq!(err.name, "HASH_MISMATCH", "refusal: {err}");
}

#[test]
fn unknown_format_is_refused_by_name() {
    let err = assemble_bytes(br#"{"format":"not-a-spec/9","parts":[]}"#)
        .expect_err("an unknown format must refuse");
    assert_eq!(err.name, "FORMAT_MISMATCH");
}
