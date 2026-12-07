//! T8 (GAP-12) gates for `torogao-cubism-keyform-grid/1`.
//!
//! Validation half: the radium-live2d trial document (the CC0
//! census of record, generated mechanically from the F3 packet +
//! moc3 key pool) validates and reconciles; a small authored
//! document validates; canonical bytes are a fixed point
//! (twin-run determinism). Adversarial half: every planted
//! control is refused by name — an unknown parameter, a
//! keyform-count mismatch, the warp table size planted as a
//! window sum (the F3 discrepancy, weaponised as a control),
//! a facestate document at this validator and this document
//! at the facestate parser (the non-mapping, both directions).

use serde_json::{Value, json};
use torogao_format::cubism_keyforms::{
    KEYFORM_GRID_FORMAT, canonical_bytes, validate_keyform_grid, validate_keyform_grid_document,
};
use torogao_format::facestate::parse_recipe_table;

const RADIUM: &str = include_str!("fixtures/radium_keyform_grid.json");

fn radium() -> Value {
    serde_json::from_str(RADIUM).expect("fixture parses")
}

fn validate_err(doc: &Value) -> torogao_format::cubism_keyforms::KeyformError {
    validate_keyform_grid_document(doc).expect_err("document must refuse")
}

// ----------------------------------------------------------------
// Validation half.

#[test]
fn radium_trial_validates_and_reconciles() {
    let report = validate_keyform_grid(RADIUM.as_bytes()).expect("trial validates");
    assert_eq!(report.parameters, 69);
    assert_eq!(report.bound_parameters.len(), 36);
    assert_eq!(report.grids, 37);
    assert_eq!(report.two_dimensional, 1);
    assert_eq!(report.targets, 228);
    // Window sums counted by the parser: 354 warp + 108
    // rotation + 471 art-mesh = 933 keyform windows.
    assert_eq!(report.target_keyforms, 933);
    // Census figures of record, read back out of the fixture
    // itself: 69 parameters, and the warp keyform TABLE size
    // is 638 — a table size, not a window total.
    let doc = radium();
    assert_eq!(doc["census"]["parameters"], json!(69));
    assert_eq!(doc["census"]["warp_keyform_table"], json!(638));
    assert_eq!(doc["census"]["rotation_keyform_table"], json!(108));
    assert_eq!(doc["census"]["art_mesh_keyform_table"], json!(744));
    assert_eq!(doc["census"]["window_sums"]["warp"], json!(354));
    assert_eq!(doc["census"]["parameter_binding_keys"], json!(106));
    // The one 2D grid is the combined mouth pair, 4 x 3 = 12.
    let combined = doc["grids"]
        .as_array()
        .unwrap()
        .iter()
        .find(|grid| grid["dimensions"] == json!(2))
        .expect("one combined grid");
    assert_eq!(
        combined["parameters"],
        json!(["ParamMouthForm", "ParamMouthOpenY"])
    );
    assert_eq!(combined["keyform_count"], json!(12));
}

#[test]
fn radium_trial_twin_run_is_byte_identical() {
    let doc = radium();
    let first = canonical_bytes(&doc);
    let reparsed: Value = serde_json::from_str(&first).expect("canonical bytes re-parse");
    let second = canonical_bytes(&reparsed);
    assert_eq!(first, second, "canonical form is a fixed point");
    // And the validated report is stable across the round trip.
    let report = validate_keyform_grid(first.as_bytes()).expect("canonical form validates");
    assert_eq!(report.parameters, 69);
    assert_eq!(report.target_keyforms, 933);
}

#[test]
fn small_authored_document_validates() {
    let doc = json!({
        "format": KEYFORM_GRID_FORMAT,
        "name": "mini",
        "parameters": [
            {"id": "ParamA", "min": -1.0, "max": 1.0, "default": 0.0},
            {"id": "ParamB", "min": 0.0, "max": 1.0, "default": 0.0},
            {"id": "ParamIdle", "min": 0.0, "max": 1.0, "default": 0.0}
        ],
        "grids": [
            {"parameter": "ParamA", "dimensions": 1, "keys": [-1.0, 0.0, 1.0],
             "keyform_count": 3, "binding_index": 0},
            {"parameters": ["ParamA", "ParamB"], "dimensions": 2, "combined": true,
             "axes": [
                 {"parameter": "ParamA", "keys": [-1.0, 0.0, 1.0]},
                 {"parameter": "ParamB", "keys": [0.0, 1.0]}
             ],
             "keyform_count": 6},
            {"parameter": "ParamB", "dimensions": 1, "keys": [0.0, 1.0],
             "keyform_count": 2, "binding_index": 1}
        ],
        "targets": [
            {"kind": "deformer_warp", "id": "Warp0", "keyform_binding_index": 4,
             "keyform_count": 6},
            {"kind": "drawable", "id": "ArtMesh0", "keyform_binding_index": 4,
             "keyform_count": 6}
        ]
    });
    let report = validate_keyform_grid_document(&doc).expect("authored document validates");
    assert_eq!(report.parameters, 3);
    assert_eq!(report.bound_parameters.len(), 2);
    assert_eq!(report.two_dimensional, 1);
    assert_eq!(report.grid_keyforms, 3 + 2 + 6);
    assert_eq!(report.target_keyforms, 12);
}

// ----------------------------------------------------------------
// Adversarial half: planted controls, refused by name.

#[test]
fn planted_unknown_parameter_refused_by_name() {
    let mut doc = radium();
    doc["grids"][0]["parameter"] = json!("ParamThatDoesNotExist");
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-UNKNOWN-PARAMETER");
    assert!(error.message().contains("ParamThatDoesNotExist"), "{error}");
}

#[test]
fn planted_keyform_count_mismatch_refused_by_name() {
    let mut doc = radium();
    // The first grid is a 1D grid; lie about its keyform count.
    let honest = doc["grids"][0]["keyform_count"].as_u64().unwrap();
    doc["grids"][0]["keyform_count"] = json!(honest + 1);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-KEYFORM-COUNT");
}

#[test]
fn planted_table_size_as_window_sum_refused_by_name() {
    // The F3 discrepancy as a control: 638 is the warp keyform
    // TABLE size. Planting it as the warp WINDOW sum (truth:
    // 354) must refuse — a table size is not a window total.
    let mut doc = radium();
    doc["census"]["window_sums"]["warp"] = json!(638);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-CENSUS-WINDOWS");
    assert!(error.message().contains("638"), "{error}");
    assert!(error.message().contains("354"), "{error}");
}

#[test]
fn facestate_document_refused_by_name() {
    // The non-mapping is the point: a facestate document is
    // not keyform-grid data and is refused by its own stamp.
    let facestate = json!({"format": "facestate-recipes/1", "name": "not-a-grid"});
    let error = validate_err(&facestate);
    assert_eq!(error.code(), "TG-KEYGRID-FORMAT");
    assert!(error.message().contains("facestate-recipes/1"), "{error}");
}

#[test]
fn keyform_document_refused_by_facestate_parser() {
    // Vice versa: the facestate surface refuses this document.
    assert!(parse_recipe_table(RADIUM).is_err());
}

#[test]
fn planted_unsorted_parameters_refused() {
    let mut doc = radium();
    doc["parameters"].as_array_mut().unwrap().swap(0, 1);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-PARAMETER-ORDER");
}

#[test]
fn planted_key_outside_range_refused_by_name() {
    let mut doc = radium();
    // ParamAngleX is a 1D grid over [-30, 30]; plant a key at 31.
    let grids = doc["grids"].as_array_mut().unwrap();
    let angle = grids
        .iter_mut()
        .find(|grid| grid["parameter"] == json!("ParamAngleX"))
        .expect("angle grid exists");
    let keys = angle["keys"].as_array_mut().unwrap();
    let last = keys.len() - 1;
    keys[last] = json!(31.0);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-KEY-RANGE");
    assert!(error.message().contains("ParamAngleX"), "{error}");
}

#[test]
fn planted_combined_axis_redefinition_refused() {
    let mut doc = radium();
    let grids = doc["grids"].as_array_mut().unwrap();
    let combined = grids
        .iter_mut()
        .find(|grid| grid["dimensions"] == json!(2))
        .expect("combined grid exists");
    combined["axes"][0]["keys"] = json!([-1.0, 0.5, 1.0]);
    // Keep the axis internally consistent (sorted, in range)
    // so the refusal is the redefinition, not a key defect.
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-AXIS-MISMATCH");
}

#[test]
fn planted_duplicate_target_refused_by_name() {
    let mut doc = radium();
    let first = doc["targets"][0].clone();
    doc["targets"].as_array_mut().unwrap().insert(1, first);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-DUP-TARGET");
}

#[test]
fn planted_dimensions_lie_refused() {
    let mut doc = radium();
    let grids = doc["grids"].as_array_mut().unwrap();
    let combined = grids
        .iter_mut()
        .find(|grid| grid["dimensions"] == json!(2))
        .expect("combined grid exists");
    combined["dimensions"] = json!(3);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-DIMENSIONS");
}

#[test]
fn planted_census_parameter_count_refused() {
    let mut doc = radium();
    doc["census"]["parameters"] = json!(68);
    let error = validate_err(&doc);
    assert_eq!(error.code(), "TG-KEYGRID-CENSUS");
    assert!(error.message().contains("69"), "{error}");
}
