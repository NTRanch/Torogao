//! Proving for torogao-garment: the Lux seed catalogue
//! validates and freeze-verifies; the binding is
//! deterministic; and the cross-implementation agreement
//! gate — freeze hashes and resolved documents pinned to
//! the values the shared-core implementation
//! (lumen-garment's `garment-cat`) produced from the same
//! documents on 2026-12-01. If either implementation's
//! canonical form, parser, or binding drifts, these pins
//! fail. Planted controls (unknown quantity, assignment
//! range, tampered freeze) trip here as well.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use torogao_garment::{Body, Catalogue, Template, resolve, sha256_hex, to_canonical_json};

/// Freeze hash of lux-bob-messy.json under the shared-core
/// implementation (garment-cat hash, 2026-12-01).
const BOB_FREEZE: &str = "cca3f985c34a9d4a5844a7aa14c47666aaa7514ae5e23f58e9b6e879561aaef9";
/// Freeze hash of lux-teal-top-skirt.json, same source.
const OUTFIT_FREEZE: &str = "4becba6b0aeab1800e7128a44c85c4f8d1169219a97d66a66d3b5cb59104aff0";
/// Freeze hash of lux-body.json, same source.
const BODY_FREEZE: &str = "47ca4c8bf66c0f1400d95778ab2c2476e56ef19e2a4151dd2b32093c6eeb0a48";
/// SHA-256 of the canonical resolved-hair document for
/// lux-bob-messy x lux-body, shared-core implementation.
const BOB_RESOLVED: &str = "7525cf93f1e4c3935f093f50a3a05d082fca5928a98d2043ac66f53ada86d67a";
/// SHA-256 of the canonical resolved-garment document
/// for lux-teal-top-skirt x lux-body, same source.
const OUTFIT_RESOLVED: &str = "3fbe20010b8704679c615246eaa12fb6463c183b3fb8db6f9ca6129f86b56e80";

fn catalogue_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("catalogue")
}

fn lux_body() -> Body {
    let text = std::fs::read_to_string(catalogue_dir().join("bodies/lux-body.json"))
        .expect("lux body readable");
    Body::parse(&text).expect("lux body parses")
}

fn empty_assignment() -> Map<String, Value> {
    Map::new()
}

#[test]
fn seed_catalogue_validates_and_censuses() {
    let catalogue = Catalogue::open(&catalogue_dir()).expect("catalogue opens");
    let census = catalogue.validate().expect("seed catalogue validates");
    assert_eq!(census.entries, 2);
    assert_eq!(census.garments, 1);
    assert_eq!(census.hair, 1);
    for style_id in ["TopT", "BottomD", "Hair", "HairAccent"] {
        assert!(census.style_ids.contains(style_id), "{style_id}");
    }
}

#[test]
fn cross_implementation_freeze_agreement() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    assert_eq!(
        catalogue.get("lux-bob-messy").unwrap().freeze_sha256(),
        BOB_FREEZE
    );
    assert_eq!(
        catalogue.get("lux-teal-top-skirt").unwrap().freeze_sha256(),
        OUTFIT_FREEZE
    );
    assert_eq!(lux_body().freeze_sha256(), BODY_FREEZE);
}

#[test]
fn cross_implementation_resolution_agreement() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let body = lux_body();
    let bob = catalogue.get("lux-bob-messy").unwrap();
    let resolved = resolve(&bob, &body, &empty_assignment()).unwrap();
    assert_eq!(
        sha256_hex(to_canonical_json(&resolved).as_bytes()),
        BOB_RESOLVED,
        "resolved bob must be byte-identical across implementations"
    );
    // Hem: 1.65 * 0.8715 — the trial's z 1.438 hem.
    assert_eq!(resolved["hem_m"].as_f64().unwrap(), 1.65 * 0.8715);
    let pull = &resolved["physics"]["pull"];
    assert_eq!(pull["displacement_m"].as_f64().unwrap(), 0.05);
    assert_eq!(pull["residual_disorder"].as_f64().unwrap(), 0.35);

    let outfit = catalogue.get("lux-teal-top-skirt").unwrap();
    let resolved = resolve(&outfit, &body, &empty_assignment()).unwrap();
    assert_eq!(
        sha256_hex(to_canonical_json(&resolved).as_bytes()),
        OUTFIT_RESOLVED,
        "resolved outfit must be byte-identical across implementations"
    );
    let panels = resolved["panels"].as_array().unwrap();
    // Bodice wraps the bust (0.8273, from her spec sections) at 1.02 ease.
    assert_eq!(
        panels[0]["circumference_m"].as_f64().unwrap(),
        0.8273 * 1.02
    );
    // Skirt height: leg 0.735 * skirt_length default 0.5.
    assert_eq!(panels[3]["height_m"].as_f64().unwrap(), 0.735 * 0.5);
}

#[test]
fn binding_is_deterministic_twin_run() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let body = lux_body();
    for id in ["lux-bob-messy", "lux-teal-top-skirt"] {
        let template = catalogue.get(id).unwrap();
        let a = resolve(&template, &body, &empty_assignment()).unwrap();
        let b = resolve(&template, &body, &empty_assignment()).unwrap();
        assert_eq!(
            to_canonical_json(&a),
            to_canonical_json(&b),
            "{id} twin-run"
        );
    }
}

#[test]
fn planted_unknown_body_quantity_refused() {
    let text =
        std::fs::read_to_string(catalogue_dir().join("templates/lux-bob-messy.json")).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["hem"] = json!({ "body": "circumference:elbow", "scale": 0.87 });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-BODY-UNKNOWN", "{err}");
}

#[test]
fn planted_hip_bound_skirt_refused() {
    // E2E-4 control: the Prima F3 defect planted into the
    // Lux seed outfit — a skirt anchored at the waist whose
    // circumference binds the hip quantity must refuse at
    // parse time with GTM-STATION-BIND, naming the panel.
    let text = std::fs::read_to_string(
        catalogue_dir().join("templates/lux-teal-top-skirt.json"),
    )
    .unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["panels"][3]["circumference"] =
        json!({ "body": "circumference:hip", "scale": 1.02 });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-STATION-BIND", "{err}");
    assert!(err.message.contains("skirt"), "{err}");
}

#[test]
fn waist_bound_skirt_resolves_at_anchor_quantity() {
    // E2E-4 positive control: the seed outfit's skirt is
    // waist-bound (scale 1.0, offset 0.01) and resolves to
    // the waist quantity, not the hip.
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let outfit = catalogue.get("lux-teal-top-skirt").unwrap();
    let resolved = resolve(&outfit, &lux_body(), &empty_assignment()).unwrap();
    let panels = resolved["panels"].as_array().unwrap();
    assert_eq!(
        panels[3]["circumference_m"].as_f64().unwrap(),
        0.6532 * 1.0 + 0.01
    );
}

#[test]
fn non_skirt_cross_station_binding_still_parses() {
    // E2E-4 scope control: the station-binding law binds
    // skirt panels only. A non-skirt panel sizing from
    // another station (the corpus's waistband / trouser /
    // sleeve mechanics) still parses.
    let text = std::fs::read_to_string(
        catalogue_dir().join("templates/lux-teal-top-skirt.json"),
    )
    .unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    value["panels"][0]["circumference"] =
        json!({ "body": "circumference:hip", "scale": 1.02 });
    Template::from_value(&value).expect("bodice cross-station binding parses");
}

#[test]
fn planted_assignment_out_of_range_refused() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let outfit = catalogue.get("lux-teal-top-skirt").unwrap();
    let body = lux_body();
    let mut assignment = Map::new();
    assignment.insert("skirt_length".into(), json!(1.5));
    let err = resolve(&outfit, &body, &assignment).unwrap_err();
    assert_eq!(err.code, "GTM-PARAM-RANGE", "{err}");
}

#[test]
fn tampered_template_fails_freeze() {
    let src = catalogue_dir();
    let dst = std::env::temp_dir().join(format!("torogao-garment-tamper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(dst.join("templates")).unwrap();
    std::fs::copy(src.join("catalogue.json"), dst.join("catalogue.json")).unwrap();
    for name in ["lux-bob-messy.json", "lux-teal-top-skirt.json"] {
        std::fs::copy(
            src.join("templates").join(name),
            dst.join("templates").join(name),
        )
        .unwrap();
    }
    let path = dst.join("templates/lux-bob-messy.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let tampered = text.replace("\"volume_scale\":1.3", "\"volume_scale\":1.4");
    assert_ne!(text, tampered);
    std::fs::write(&path, tampered).unwrap();
    let catalogue = Catalogue::open(&dst).unwrap();
    let err = catalogue.validate().unwrap_err();
    assert_eq!(err.code, "GTM-FREEZE", "{err}");
    let _ = std::fs::remove_dir_all(&dst);
}
