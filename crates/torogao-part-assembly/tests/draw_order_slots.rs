//! The draw-order slot-semantics proving set (C7-DIFF
//! finding F2 cure): in the flat leg, co-members of one
//! swap group share their group's slot — one draw order,
//! held in common, because they are never co-visible.
//!
//! Validation half: a grouped spec whose co-members share
//! slots passes both draw-order rows; a grouped spec with
//! no sharing and a group-free spec pass with the strict
//! reading's own detail strings (non-regression shape).
//! Adversarial half (planted controls, same run): a slot
//! shared across two different swap groups, a slot shared
//! by a grouped and an ungrouped part, a duplicate order
//! outside any group, and an order that decreases after a
//! shared slot must each fail BY NAME — the cure is not a
//! blanket pass.

use serde_json::{Value, json};
use torogao_part_assembly::assemble::assemble_bytes;
use torogao_part_assembly::common::canonical_json;
use torogao_part_assembly::gates::GateReport;

fn part(part_id: &str, draw_order: i64, swap_group: Option<&str>) -> Value {
    json!({
        "part_id": part_id,
        "pivot": {"x": 50, "y": 50},
        "seam_margin_px": 4,
        "draw_order": draw_order,
        "palette_colours": ["#ffffff"],
        "proportion": "fixture",
        "swap_group": swap_group,
        "source_locator": "fixture.rgba",
    })
}

fn spec(parts: Vec<Value>) -> Vec<u8> {
    let doc = json!({
        "format": "part-spec/1",
        "spec_version": 1,
        "subject": {"name": "Fixture", "medium_class": "2d-flat", "content_label": "sfw"},
        "grid": {"canvas_px": [100, 100]},
        "palette_ref": {"colours": ["#ffffff"]},
        "parts": parts,
    });
    serde_json::to_vec(&doc).unwrap()
}

fn row<'a>(report: &'a GateReport, gate: &str) -> &'a torogao_part_assembly::gates::GateRow {
    report
        .rows
        .iter()
        .find(|row| row.gate == gate && row.part.is_none())
        .unwrap_or_else(|| panic!("no whole gate row {gate}"))
}

// --- Validation half ---

#[test]
fn swap_group_co_members_share_their_slot_and_pass() {
    // Pell's shape in miniature: two swap groups, each
    // pair of co-members sharing one order, slots rising
    // along the authored array.
    let assembled = assemble_bytes(&spec(vec![
        part("base", 0, None),
        part("lamp_off", 1, Some("lamp")),
        part("lamp_on", 1, Some("lamp")),
        part("mid", 2, None),
        part("mouth_a", 3, Some("mouth")),
        part("mouth_b", 3, Some("mouth")),
        part("top", 4, None),
    ]))
    .expect("a well-formed grouped spec assembles");
    assert!(
        assembled.gates.passed(),
        "gate failures: {:?}",
        assembled
            .gates
            .failures()
            .iter()
            .map(|row| (row.gate, row.detail.clone()))
            .collect::<Vec<_>>()
    );
    let total = row(&assembled.gates, "DRAW_ORDER_TOTAL");
    assert!(
        total.passed,
        "slot sharing must pass TOTAL: {}",
        total.detail
    );
    assert!(
        total.detail.contains("slot"),
        "the pass must name the slot rule it used: {}",
        total.detail
    );
    assert!(row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT").passed);
    // The stack keeps co-members in authored order inside
    // their shared slot (stable sort).
    let stack = assembled
        .document
        .get("stack")
        .and_then(Value::as_array)
        .expect("stack");
    let ids: Vec<&str> = stack
        .iter()
        .filter_map(|p| p.get("part_id").and_then(Value::as_str))
        .collect();
    assert_eq!(
        ids,
        [
            "base", "lamp_off", "lamp_on", "mid", "mouth_a", "mouth_b", "top"
        ]
    );
}

#[test]
fn grouped_spec_without_sharing_keeps_strict_detail_strings() {
    // A swap group whose members hold distinct orders
    // shares nothing: both rows pass with the pre-cure
    // detail strings, byte for byte.
    let assembled = assemble_bytes(&spec(vec![
        part("hair_back", 0, Some("hair")),
        part("head", 1, None),
        part("hair_front", 2, Some("hair")),
    ]))
    .expect("assembles");
    assert!(assembled.gates.passed());
    assert_eq!(
        row(&assembled.gates, "DRAW_ORDER_TOTAL").detail,
        "3 parts carry unique draw orders"
    );
    assert_eq!(
        row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT").detail,
        "draw order strictly increases along the authored parts array"
    );
}

#[test]
fn group_free_spec_keeps_strict_detail_strings() {
    let assembled = assemble_bytes(&spec(vec![
        part("a", 0, None),
        part("b", 1, None),
        part("c", 2, None),
    ]))
    .expect("assembles");
    assert!(assembled.gates.passed());
    assert_eq!(
        row(&assembled.gates, "DRAW_ORDER_TOTAL").detail,
        "3 parts carry unique draw orders"
    );
    assert_eq!(
        row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT").detail,
        "draw order strictly increases along the authored parts array"
    );
}

#[test]
fn grouped_spec_twin_run_is_byte_identical() {
    let bytes = spec(vec![
        part("lamp_off", 1, Some("lamp")),
        part("lamp_on", 1, Some("lamp")),
        part("top", 2, None),
    ]);
    let first = assemble_bytes(&bytes).expect("first run");
    let second = assemble_bytes(&bytes).expect("second run");
    assert_eq!(
        canonical_json(&first.document),
        canonical_json(&second.document)
    );
    assert_eq!(
        first.gates.to_document("x"),
        second.gates.to_document("x"),
        "gate report diverged between runs"
    );
}

// --- Adversarial half: planted controls ---

#[test]
fn control_slot_shared_across_two_groups_fails_total_by_name() {
    // A genuine conflict inside a slot: order 1 is claimed
    // by co-members of "lamp" AND by a member of "mouth" —
    // the slot has two owners, so it is no slot at all.
    let assembled = assemble_bytes(&spec(vec![
        part("lamp_off", 1, Some("lamp")),
        part("lamp_on", 1, Some("lamp")),
        part("mouth_a", 1, Some("mouth")),
        part("top", 2, None),
    ]))
    .expect("a well-formed spec with a contested slot still assembles to a verdict");
    assert!(!assembled.gates.passed());
    let total = row(&assembled.gates, "DRAW_ORDER_TOTAL");
    assert!(
        !total.passed,
        "contested slot must fail TOTAL: {}",
        total.detail
    );
    assert!(
        total.detail.contains("co-members of one swap group"),
        "the failure must name the slot rule: {}",
        total.detail
    );
    // The same equality also breaks source agreement:
    // equality outside one swap group.
    assert!(!row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT").passed);
}

#[test]
fn control_slot_shared_with_ungrouped_part_fails_total_by_name() {
    let assembled = assemble_bytes(&spec(vec![
        part("lamp_off", 1, Some("lamp")),
        part("lamp_on", 1, Some("lamp")),
        part("stray", 1, None),
        part("top", 2, None),
    ]))
    .expect("assembles to a verdict");
    assert!(!assembled.gates.passed());
    assert!(
        !row(&assembled.gates, "DRAW_ORDER_TOTAL").passed,
        "an ungrouped part may not share a group's slot"
    );
}

#[test]
fn control_duplicate_outside_any_group_fails_total_by_name() {
    let assembled = assemble_bytes(&spec(vec![
        part("a", 0, None),
        part("b", 1, None),
        part("c", 1, None),
        part("d", 2, None),
    ]))
    .expect("assembles to a verdict");
    assert!(!assembled.gates.passed());
    let total = row(&assembled.gates, "DRAW_ORDER_TOTAL");
    assert!(!total.passed, "ungrouped duplicate must fail TOTAL");
    assert_eq!(total.detail, "duplicate draw orders: [1]");
}

#[test]
fn control_order_decreasing_after_a_slot_fails_agreement_by_name() {
    // The slot itself is legal, but the authored array
    // then drops below it: the source order disagrees.
    let assembled = assemble_bytes(&spec(vec![
        part("lamp_off", 2, Some("lamp")),
        part("lamp_on", 2, Some("lamp")),
        part("late", 1, None),
    ]))
    .expect("assembles to a verdict");
    assert!(!assembled.gates.passed());
    assert!(
        row(&assembled.gates, "DRAW_ORDER_TOTAL").passed,
        "the shared slot itself is legal — TOTAL must hold"
    );
    let agreement = row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT");
    assert!(
        !agreement.passed,
        "the decrease must fail AGREEMENT: {}",
        agreement.detail
    );
}

#[test]
fn control_swapped_order_in_group_free_spec_fails_agreement_by_name() {
    let assembled = assemble_bytes(&spec(vec![
        part("a", 1, None),
        part("b", 0, None),
        part("c", 2, None),
    ]))
    .expect("assembles to a verdict");
    assert!(!assembled.gates.passed());
    let agreement = row(&assembled.gates, "DRAW_ORDER_SOURCE_AGREEMENT");
    assert!(!agreement.passed);
    assert_eq!(
        agreement.detail,
        "draw order does NOT increase along the authored parts array — a swapped order"
    );
    assert!(row(&assembled.gates, "DRAW_ORDER_TOTAL").passed);
}
