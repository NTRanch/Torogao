//! The register-law battery (DESIGN §2, ratified
//! 2026-12-25): a valid spec per register compiles, and
//! every contamination rule refuses by name — register,
//! key, and law in the refusal text.

use torogao_phase1::register::{ProductionSpec, Register};

const CEL: &str = include_str!("fixtures/spec-cel.json");
const PHOTOREAL: &str = include_str!("fixtures/spec-photoreal.json");
const STYLISED: &str = include_str!("fixtures/spec-stylised.json");

fn mutated(fixture: &str, f: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut value: serde_json::Value = serde_json::from_str(fixture).expect("fixture parses");
    f(&mut value);
    serde_json::to_string(&value).expect("serialises")
}

fn refusal_of(text: &str) -> torogao_phase1::register::Refusal {
    let spec = ProductionSpec::parse(text).expect("parses");
    spec.validate().expect_err("must refuse")
}

#[test]
fn cel_spec_compiles_and_the_election_binds_the_hash() {
    let spec = ProductionSpec::parse(CEL).expect("parses");
    let record = spec.validate().expect("cel fixture is lawful");
    assert_eq!(record.register, Register::Cel);
    assert_eq!(record.spec_hash, spec.spec_hash());
    assert!(record.scene_overrides.is_empty());

    // Changing ONLY the register changes the hash: the
    // election is part of the frozen spec (§2.1 rule 1).
    let flipped = mutated(CEL, |v| {
        v["register"] = serde_json::json!("photoreal");
    });
    let flipped = ProductionSpec::parse(&flipped).expect("parses");
    assert_ne!(flipped.spec_hash(), spec.spec_hash());
}

#[test]
fn photoreal_spec_compiles() {
    let spec = ProductionSpec::parse(PHOTOREAL).expect("parses");
    let record = spec.validate().expect("photoreal fixture is lawful");
    assert_eq!(record.register, Register::Photoreal);
}

#[test]
fn stylised_spec_compiles_and_records_its_scene_override() {
    let spec = ProductionSpec::parse(STYLISED).expect("parses");
    let record = spec.validate().expect("stylised fixture is lawful");
    assert_eq!(record.register, Register::StylisedReal);
    // The per-scene override is recorded, never silent
    // (§2.1 rule 2).
    assert_eq!(
        record.scene_overrides,
        vec![("opening".to_string(), Register::Cel)]
    );
}

#[test]
fn missing_register_is_refused_by_name() {
    let text = mutated(CEL, |v| {
        v.as_object_mut().expect("object").remove("register");
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "MissingRegister");
    assert!(refusal.to_string().contains("no default"));
}

#[test]
fn cel_sss_is_refused() {
    let text = mutated(CEL, |v| {
        v["features"]["sss_enabled"] = serde_json::json!(true);
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "CelSssRefused");
    let text = refusal.to_string();
    assert!(text.contains("register cel") && text.contains("features.sss_enabled"));
}

#[test]
fn photoreal_band_quantisation_is_refused() {
    let text = mutated(PHOTOREAL, |v| {
        v["features"]["band_quantisation"] = serde_json::json!(true);
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "PhotorealBandQuantisationRefused");
}

#[test]
fn stylised_unnamed_ramp_set_is_refused() {
    for ramp in [serde_json::Value::Null, serde_json::json!("  ")] {
        let text = mutated(STYLISED, |v| {
            v["features"]["ramp_set"] = ramp;
        });
        let refusal = refusal_of(&text);
        assert_eq!(refusal.kind, "StylisedRealUnnamedRampSetRefused");
    }
}

#[test]
fn photoreal_palette_hair_is_refused() {
    let text = mutated(PHOTOREAL, |v| {
        v["features"]["hair"] = serde_json::json!({"mode": "palette-only"});
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "PhotorealPaletteHairRefused");
}

#[test]
fn material_register_mismatch_is_refused() {
    let text = mutated(CEL, |v| {
        v["materials"] = serde_json::json!([{"name": "cel-set-a", "register": "photoreal"}]);
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "MaterialRegisterMismatchRefused");
    assert!(refusal.to_string().contains("cel-set-a"));
}

#[test]
fn undeclared_cross_register_layers_are_refused() {
    let text = mutated(CEL, |v| {
        v["layers"] = serde_json::json!([
            {"name": "char", "register": "cel"},
            {"name": "plate", "register": "photoreal"}
        ]);
    });
    let refusal = refusal_of(&text);
    assert_eq!(refusal.kind, "UndeclaredCrossRegisterLayersRefused");
}

#[test]
fn composite_layer_list_must_be_complete() {
    let incomplete = mutated(CEL, |v| {
        v["layers"] = serde_json::json!([
            {"name": "char", "register": "cel"},
            {"name": "plate", "register": "photoreal"}
        ]);
        v["composite"] = serde_json::json!({"layers": ["char"]});
    });
    let refusal = refusal_of(&incomplete);
    assert_eq!(refusal.kind, "CompositeLayerListIncompleteRefused");

    // The same frame with the full declared list is a
    // lawful composite, gated as a composite (§2.1
    // rule 3).
    let complete = mutated(CEL, |v| {
        v["layers"] = serde_json::json!([
            {"name": "char", "register": "cel"},
            {"name": "plate", "register": "photoreal"}
        ]);
        v["composite"] = serde_json::json!({"layers": ["char", "plate"]});
    });
    let spec = ProductionSpec::parse(&complete).expect("parses");
    let record = spec.validate().expect("declared composite is lawful");
    assert_eq!(
        record.composite_layers,
        Some(vec!["char".to_string(), "plate".to_string()])
    );
}
