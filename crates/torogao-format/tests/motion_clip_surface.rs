//! Gates for the motion-clip/2 SURFACE residual layer
//! (sim-to-freeze replay-geometry cure, 2026-12-07).
//!
//! Validation half: a document carrying a sound layer
//! validates with its point/residual counts, freezes and
//! twin-freezes byte-identically, and validates frozen; a
//! document without the section is untouched by the layer;
//! the committed surface golden reproduces three ways.
//! Adversarial half: the planted controls — a tampered
//! residual refused at admission, and each malformed-layer
//! class refused with its own TG-CLIP-SURFACE-* code.
//! Evaluator half: the layer parses onto the clip and
//! resolves per frame, and a malformed layer refuses at
//! parse with the census's code.

use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::{freeze_document, freeze_hash, validate_clip, validate_document};
use torogao_format::motion_clip_eval::parse_clip2;

/// The compiler stamp the goldens were frozen with.
const GOLDEN_COMPILER: &str = "torogao-format motion_clip h0 (2026-11-27)";
/// The band class the goldens were frozen under.
const GOLDEN_BAND: &str = "tier2-1e-6";
/// The surface golden's freeze hash (generated with the
/// golden compiler and band; recorded in FORMATS.md).
const SURFACE_GOLDEN_HASH: &str =
    "a5265bb80756a70eabd7bf1cb7717d364a2165e473f7fce58a09a96cc34462c7";

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read_text(path: &str) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    String::from_utf8(bytes).unwrap_or_else(|error| panic!("utf8 {path}: {error}"))
}

/// Golden files end with exactly one trailing newline; the
/// canonical text itself carries none.
fn trimmed(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

const LAYER: &str = r#"{
    "points": [
        {"name": "top", "vertex": 5, "rest_position": [0.0, 0.185, 1.12]},
        {"name": "mid", "vertex": 85, "joint": "ClothMid", "parent": "top",
         "rest_direction": [0.0, 0.0, -1.0], "rest_length": 0.380206},
        {"name": "tip", "vertex": 165, "joint": "ClothTip", "parent": "mid",
         "rest_direction": [0.0, 0.0, -1.0], "rest_length": 0.380206}
    ],
    "frames": [
        {"frame": 0, "residuals": [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]]},
        {"frame": 1, "residuals": [[0.0, 0.0, 0.0], [0.001, 0.0, 0.0], [0.0015, 0.0, 0.0]]},
        {"frame": 2, "residuals": [[0.0, 0.0, 0.0], [0.002, 0.0, 0.0], [0.0025, 0.0, 0.0]]}
    ]
}"#;

fn layer_value() -> serde_json::Value {
    serde_json::from_str(LAYER).expect("layer json parses")
}

fn doc_with_layer(layer: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "surface-test",
        "rig": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 2},
        "loop": null,
        "channels": [
            {"target": {"kind": "joint", "name": "ClothMid", "property": "rotation"},
             "keys": [
                 {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
                 {"frame": 2, "interp": "step", "value": [0.0, 0.0, 0.0, 1.0]}
             ]},
            {"target": {"kind": "joint", "name": "ClothTip", "property": "rotation"},
             "keys": [
                 {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
                 {"frame": 2, "interp": "step", "value": [0.0, 0.0, 0.0, 1.0]}
             ]}
        ],
        "surface": layer,
        "op_log": [{"seq": 0, "actor": "converter", "session": "surface-test", "op": "author"}]
    })
}

fn refusal_code(doc: &serde_json::Value) -> String {
    match validate_document(doc) {
        Ok(report) => panic!("document unexpectedly validates: {report:?}"),
        Err(error) => error.code().to_string(),
    }
}

// ------------------------------------------------ validation half

#[test]
fn layer_validates_and_reports_its_counts() {
    let report = validate_document(&doc_with_layer(layer_value()))
        .expect("the fixture layer validates");
    assert_eq!(report.surface_points, 3);
    assert_eq!(report.surface_residuals, 9);
}

#[test]
fn document_without_the_section_is_untouched() {
    let mut doc = doc_with_layer(layer_value());
    doc.as_object_mut().expect("object").remove("surface");
    let report = validate_document(&doc).expect("a surfaceless document validates");
    assert_eq!(report.surface_points, 0);
    assert_eq!(report.surface_residuals, 0);
}

#[test]
fn layer_freezes_twin_identically_and_validates_frozen() {
    let doc = doc_with_layer(layer_value());
    let frozen_a = freeze_document(&doc, GOLDEN_COMPILER, GOLDEN_BAND).expect("freezes");
    let frozen_b = freeze_document(&doc, GOLDEN_COMPILER, GOLDEN_BAND).expect("freezes again");
    assert_eq!(to_d_json(&frozen_a), to_d_json(&frozen_b), "twin freeze byte-identical");
    let bytes = to_d_json(&frozen_a).into_bytes();
    let report = validate_clip(&bytes).expect("the frozen layer document validates");
    assert_eq!(report.surface_points, 3);
    assert_eq!(report.freeze_sha256.as_deref(), Some(freeze_hash(&frozen_a).as_str()));
}

#[test]
fn surface_golden_reproduces_three_ways() {
    let dir = golden_dir();
    let source_text = read_text(&format!("{dir}/surface.source.json"));
    let source: serde_json::Value =
        serde_json::from_str(trimmed(&source_text)).expect("source parses");
    let frozen = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND).expect("golden freezes");
    assert_eq!(to_d_json(&frozen), trimmed(&read_text(&format!("{dir}/surface.clip.json"))));
    assert_eq!(freeze_hash(&frozen), SURFACE_GOLDEN_HASH);
    let canonical = torogao_format::motion_clip::canonical_bytes(&source);
    assert_eq!(canonical, trimmed(&read_text(&format!("{dir}/surface.canonical.json"))));
    let report = validate_document(&frozen).expect("the frozen golden validates");
    assert_eq!(report.surface_points, 3);
    assert_eq!(report.surface_residuals, 9);
}

// ------------------------------------------------ adversarial half

#[test]
fn tampered_residual_refuses_at_admission() {
    let doc = doc_with_layer(layer_value());
    let frozen = freeze_document(&doc, GOLDEN_COMPILER, GOLDEN_BAND).expect("freezes");
    let mut tampered = frozen.clone();
    tampered["surface"]["frames"][1]["residuals"][1][0] = serde_json::json!(0.5);
    let bytes = to_d_json(&tampered).into_bytes();
    let error = validate_clip(&bytes).expect_err("a tampered residual refuses");
    assert_eq!(error.code(), "TG-CLIP-FREEZE-MISMATCH");
}

#[test]
fn duplicate_point_name_refuses() {
    let mut layer = layer_value();
    layer["points"][2]["name"] = serde_json::json!("mid");
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-NAME");
}

#[test]
fn forward_parent_refuses() {
    let mut layer = layer_value();
    layer["points"][1]["parent"] = serde_json::json!("tip");
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-PARENT");
}

#[test]
fn undriven_joint_refuses() {
    let mut layer = layer_value();
    layer["points"][1]["joint"] = serde_json::json!("ClothSag");
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-JOINT");
}

#[test]
fn anchor_carrying_a_joint_refuses() {
    let mut layer = layer_value();
    layer["points"][0]["joint"] = serde_json::json!("ClothMid");
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-ANCHOR");
}

#[test]
fn child_without_a_segment_refuses() {
    let mut layer = layer_value();
    layer["points"][1]
        .as_object_mut()
        .expect("object")
        .remove("rest_length");
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-SEGMENT");
}

#[test]
fn frame_gap_refuses() {
    let mut layer = layer_value();
    layer["frames"][2]["frame"] = serde_json::json!(3);
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-FRAMES");
}

#[test]
fn missing_frame_refuses() {
    let mut layer = layer_value();
    layer["frames"].as_array_mut().expect("array").pop();
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-FRAMES");
}

#[test]
fn residual_count_mismatch_refuses() {
    let mut layer = layer_value();
    layer["frames"][0]["residuals"].as_array_mut().expect("array").pop();
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-RESIDUAL");
}

#[test]
fn residual_over_magnitude_refuses() {
    let mut layer = layer_value();
    layer["frames"][0]["residuals"][1][0] = serde_json::json!(2.0e6);
    assert_eq!(refusal_code(&doc_with_layer(layer)), "TG-CLIP-SURFACE-RESIDUAL");
}

// ------------------------------------------------ evaluator half

#[test]
fn evaluator_carries_the_layer_and_resolves_frames() {
    let doc = doc_with_layer(layer_value());
    let frozen = freeze_document(&doc, GOLDEN_COMPILER, GOLDEN_BAND).expect("freezes");
    let clip = parse_clip2(to_d_json(&frozen).as_bytes()).expect("the frozen clip parses");
    let layer = clip.surface.as_ref().expect("the layer rides the parsed clip");
    assert_eq!(layer.points.len(), 3);
    assert_eq!(
        layer.residuals_at(1),
        Some(&[[0.0, 0.0, 0.0], [0.001, 0.0, 0.0], [0.0015, 0.0, 0.0]][..])
    );
    assert_eq!(layer.residuals_at(7), None);
}

#[test]
fn evaluator_refuses_a_malformed_layer_with_the_census_code() {
    let mut layer = layer_value();
    layer["frames"][2]["frame"] = serde_json::json!(3);
    let doc = doc_with_layer(layer);
    let error = parse_clip2(to_d_json(&doc).as_bytes()).expect_err("a frame gap refuses at parse");
    assert_eq!(error.code(), "TG-CLIP-SURFACE-FRAMES");
}
