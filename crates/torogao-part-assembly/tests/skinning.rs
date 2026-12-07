//! The skinning DISPOSE proving set (GAP-01, tranche T1):
//! a declared `part-spec-skinning/1` block is carried into
//! the assembly BY NAME with its M-6 class verified, or the
//! spec is refused BY NAME — a silent drop is impossible.
//!
//! Validation half: a well-formed 2D block assembles and is
//! carried; a weights-by-reference part is carried by name;
//! four influences pass under the 3D stratum.
//! Adversarial half (planted controls, same run): the SAME
//! five-influence weights refuse under `"3d"` and pass under
//! `"2d"` (the S-A5 stratum pair); a block deleted after
//! hashing fails the W-5 binding; a wrong declared M-6 class
//! fails the DISPOSE row by name; a block on a foreign format
//! refuses `EXTENSION_NOT_CARRIED`.

use serde_json::{Value, json};
use torogao_part_assembly::assemble::{assemble, assemble_bytes};
use torogao_part_assembly::common::{canonical_json, self_hash};

fn spec_with_skinning(stratum: &str, part_skinning: Value) -> Value {
    json!({
        "format": "part-spec/1",
        "spec_version": 1,
        "subject": {"name": "Fixture", "medium_class": "2d-flat", "content_label": "sfw"},
        "grid": {"canvas_px": [100, 100]},
        "palette_ref": {"colours": ["#ffffff"]},
        "parts": [{
            "part_id": "torso",
            "pivot": {"x": 50, "y": 50},
            "seam_margin_px": 4,
            "draw_order": 1,
            "palette_colours": ["#ffffff"],
            "proportion": "fixture",
            "swap_group": null,
            "source_locator": "fixture.rgba",
        }],
        "skinning": {
            "extension": "part-spec-skinning/1",
            "stratum": stratum,
            "bones": [
                {"name": "root", "parent": null},
                {"name": "spine", "parent": "root"},
                {"name": "arm", "parent": "spine"},
                {"name": "hand", "parent": "arm"},
                {"name": "finger", "parent": "hand"},
            ],
            "texture_pages": [{"index": 0, "locator": "tex.rgba"}],
            "parts": [part_skinning],
        },
    })
}

fn part_with_weights(weights: Value) -> Value {
    json!({
        "part_id": "torso",
        "bone_chain": ["root", "spine"],
        "texture_page": 0,
        "weights": weights,
    })
}

fn five_influence_part() -> Value {
    part_with_weights(json!([[
        ["root", 0.2],
        ["spine", 0.2],
        ["arm", 0.2],
        ["hand", 0.2],
        ["finger", 0.2]
    ]]))
}

fn dispose_row<'a>(
    assembled: &'a torogao_part_assembly::assemble::Assembled,
    part: &str,
) -> &'a torogao_part_assembly::gates::GateRow {
    assembled
        .gates
        .rows
        .iter()
        .find(|row| row.gate == "SKINNING_DISPOSE" && row.part.as_deref() == Some(part))
        .unwrap_or_else(|| panic!("no SKINNING_DISPOSE row for {part}"))
}

#[test]
fn skinning_block_is_carried_by_name_with_class_verified() {
    let spec = spec_with_skinning(
        "2d",
        part_with_weights(json!([[["root", 1.0]], [["root", 0.5], ["spine", 0.5]]])),
    );
    let assembled = assemble(&spec).expect("a well-formed skinning spec assembles");
    let skinning = assembled
        .document
        .get("skinning")
        .expect("the assembly must carry the skinning block by name");
    assert_eq!(skinning["extension"], json!("part-spec-skinning/1"));
    assert_eq!(skinning["stratum"], json!("2d"));
    assert_eq!(skinning["total_vertices"], json!(2));
    assert_eq!(
        skinning["parts"][0]["weight_class"]["histogram_class"],
        json!("influence-max-2")
    );
    assert_eq!(
        skinning["declared"], spec["skinning"],
        "the block is carried verbatim under `declared`"
    );
    assert!(dispose_row(&assembled, "torso").passed);
    assert!(
        assembled
            .gates
            .rows
            .iter()
            .any(|row| row.gate == "SKINNING_STRATUM_RULE" && row.passed),
        "the stratum rule row must be present and pass"
    );
}

#[test]
fn weights_ref_part_is_carried_by_name() {
    let mut part = part_with_weights(json!([]));
    part.as_object_mut().unwrap().remove("weights");
    part["weights_ref"] = json!("torso.weights");
    part["weight_distribution"] = json!({"histogram_class": "influence-max-2"});
    let spec = spec_with_skinning("2d", part);
    let assembled = assemble(&spec).expect("a referenced-weights part assembles");
    assert_eq!(
        assembled.document["skinning"]["parts"][0]["weights_mode"],
        json!("reference")
    );
    assert!(dispose_row(&assembled, "torso").passed);
}

#[test]
fn control_five_influences_refused_in_3d_pass_in_2d() {
    // Planted control pair (S-A5): identical weights, only
    // the declared stratum differs.
    let spec = spec_with_skinning("3d", five_influence_part());
    let err = assemble(&spec).expect_err("the 3D ceiling must refuse by name");
    assert_eq!(err.name, "SKINNING_STRATUM_CEILING", "{err}");

    let spec = spec_with_skinning("2d", five_influence_part());
    let assembled = assemble(&spec).expect("the same weights are uncapped by design in 2D");
    assert!(dispose_row(&assembled, "torso").passed);
    assert_eq!(
        assembled.document["skinning"]["parts"][0]["max_influences"],
        json!(5)
    );
}

#[test]
fn four_influences_pass_in_3d() {
    let part = part_with_weights(json!([[
        ["root", 0.25],
        ["spine", 0.25],
        ["arm", 0.25],
        ["hand", 0.25]
    ]]));
    let spec = spec_with_skinning("3d", part);
    let assembled = assemble(&spec).expect("four influences are at the 3D ceiling, not over it");
    assert!(dispose_row(&assembled, "torso").passed);
}

#[test]
fn control_skinning_deleted_after_hashing_fails_w5() {
    // Planted control: hash the extended spec (W-5), then
    // delete the skinning block. The carried binding no
    // longer recomputes — ingest must refuse HASH_MISMATCH,
    // so a stripped spec can never pass as the whole spec.
    let mut spec = spec_with_skinning("2d", part_with_weights(json!([[["root", 1.0]]])));
    let hash = self_hash(&spec);
    spec["hash_binding"] = json!({
        "hash_method": "sha256 of canonical JSON (sorted keys, compact separators, UTF-8) of the document minus hash_binding (W-5 style)",
        "spec_hash": hash,
    });
    // Sanity: the intact extended spec verifies and assembles.
    let intact = assemble_bytes(&serde_json::to_vec(&spec).unwrap()).expect("intact spec");
    assert!(intact.input_hash_verified);
    spec.as_object_mut().unwrap().remove("skinning");
    let err = assemble_bytes(&serde_json::to_vec(&spec).unwrap())
        .expect_err("a spec whose skinning was deleted after hashing must refuse");
    assert_eq!(err.name, "HASH_MISMATCH", "{err}");
}

#[test]
fn control_wrong_declared_class_fails_dispose_by_name() {
    // Planted control: the block declares an M-6 class its
    // weights do not have. The block is carried (not dropped)
    // but the DISPOSE row fails by name and the verdict fails.
    let mut part = part_with_weights(json!([[["root", 1.0]]]));
    part["weight_distribution"] = json!({"histogram_class": "influence-max-4"});
    let spec = spec_with_skinning("2d", part);
    let assembled = assemble(&spec).expect("a mis-declared class still assembles to a verdict");
    assert!(
        assembled.document.get("skinning").is_some(),
        "the block is carried even when its declared class is wrong"
    );
    let row = dispose_row(&assembled, "torso");
    assert!(!row.passed, "DISPOSE must fail: {}", row.detail);
    assert!(
        row.detail.contains("influence-max-4"),
        "the failure names the declared class: {}",
        row.detail
    );
    assert!(!assembled.gates.passed());
}

#[test]
fn control_skinning_on_foreign_format_refused_not_carried() {
    // Planted control: a skinning block riding a format this
    // builder does not carry skinning on must refuse by name,
    // never silently drop.
    let mut spec = spec_with_skinning("2d", part_with_weights(json!([[["root", 1.0]]])));
    spec["format"] = json!("cubism-creation-handoff/1");
    let err = assemble(&spec).expect_err("a foreign-format skinning block must refuse");
    assert_eq!(err.name, "EXTENSION_NOT_CARRIED", "{err}");
}

#[test]
fn twin_run_with_skinning_is_byte_identical() {
    let spec = spec_with_skinning(
        "2d",
        part_with_weights(json!([[["root", 1.0]], [["root", 0.5], ["spine", 0.5]]])),
    );
    let bytes = serde_json::to_vec(&spec).unwrap();
    let first = assemble_bytes(&bytes).expect("first run");
    let second = assemble_bytes(&bytes).expect("second run");
    assert_eq!(
        canonical_json(&first.document),
        canonical_json(&second.document),
        "skinning-carrying assembly bytes diverged between runs"
    );
    assert_eq!(
        first.gates.to_document("x"),
        second.gates.to_document("x"),
        "gate report diverged between runs"
    );
}

#[test]
fn plain_spec_has_no_skinning_rows() {
    // Non-regression shape: a spec without a skinning block
    // gains neither a document key nor gate rows.
    let mut spec = spec_with_skinning("2d", part_with_weights(json!([[["root", 1.0]]])));
    spec.as_object_mut().unwrap().remove("skinning");
    let assembled = assemble(&spec).expect("plain spec assembles");
    assert!(assembled.document.get("skinning").is_none());
    assert!(
        assembled
            .gates
            .rows
            .iter()
            .all(|row| row.gate != "SKINNING_DISPOSE" && row.gate != "SKINNING_STRATUM_RULE")
    );
}
