//! AP-05 cloth battery: half validation, half adversarial.
//!
//! Validation: garment authoring in the Z-04 grammar, preset
//! bands, collider population in the corpus proportion,
//! twin-run determinism, probed response, dual-surface
//! (code / JSON document) equality, collider control.
//! Adversarial: planted non-physical parameters refused by
//! name (negative dimensions/radii, zero step), unknown
//! preset, missing joints, out-of-range shapes, malformed
//! documents.

use std::collections::BTreeMap;

use torogao_springs::ClothWorld;
use torogao_springs::cloth::{
    ClothPreset, ColliderChainSpec, GarmentKind, GarmentSpec, TG_CLT_GARMENT_SHAPE,
    TG_CLT_MALFORMED, TG_CLT_MISSING_JOINT, TG_CLT_PARAM_BAND, TG_CLT_STEP_CONFIG,
    TG_CLT_UNKNOWN_PRESET, author_colliders, resolve_colliders, run_cloth_proof,
};

fn skirt_spec() -> GarmentSpec {
    GarmentSpec {
        name: "proof_skirt".to_string(),
        kind: GarmentKind::Skirt,
        anchor_joint: "Hips".to_string(),
        radial_chains: 12,
        segments: 4,
        top_radius_m: 0.16,
        bottom_radius_m: 0.34,
        length_m: 0.55,
        preset: ClothPreset::CottonMid,
    }
}

fn fixture_skeleton() -> BTreeMap<String, [f64; 3]> {
    let mut skeleton = BTreeMap::new();
    skeleton.insert("Hips".to_string(), [0.0, 0.0, 0.0]);
    skeleton.insert("Pelvis".to_string(), [0.0, -0.02, 0.0]);
    skeleton.insert("ThighL".to_string(), [-0.09, -0.45, 0.0]);
    skeleton.insert("ThighR".to_string(), [0.09, -0.45, 0.0]);
    skeleton.insert("KneeL".to_string(), [-0.09, -0.85, 0.0]);
    skeleton.insert("KneeR".to_string(), [0.09, -0.85, 0.0]);
    skeleton
}

// ---------------------------------------------------------------- validation

#[test]
fn garment_grid_matches_z04_grammar() {
    let spec = skirt_spec();
    spec.validate().expect("spec in band");
    // Z-04 scaled bar: a long gown's skirt is 10–12 radial
    // chains × 3–4 segments; the proof garment sits in it.
    assert!((10..=12).contains(&spec.radial_chains));
    assert!((3..=4).contains(&spec.segments));
    assert_eq!(spec.vertex_count(), 60);
    assert_eq!(spec.triangles().len(), 12 * 4 * 2);
    let rest = spec.rest_positions([0.0, 0.0, 0.0]);
    assert_eq!(rest.len(), 60);
    // Hem ring radius is the authored bottom radius.
    let hem = rest[spec.hem_front_index()];
    assert!((hem[0].abs() - 0.34).abs() < 1e-12, "hem x {hem:?}");
    assert!((hem[1] + 0.55).abs() < 1e-12, "hem y {hem:?}");
}

#[test]
fn preset_bands_monotone_and_named() {
    let fabric = [
        ClothPreset::SilkLight,
        ClothPreset::CottonMid,
        ClothPreset::DenimHeavy,
    ];
    for pair in fabric.windows(2) {
        let (a, b) = (pair[0].band(), pair[1].band());
        assert!(
            b.membrane_stiffness > a.membrane_stiffness,
            "fabric membrane monotone"
        );
        assert!(
            b.mass_per_vertex_kg > a.mass_per_vertex_kg,
            "fabric mass monotone"
        );
    }
    let cups = [
        ClothPreset::CupA,
        ClothPreset::CupB,
        ClothPreset::CupC,
        ClothPreset::CupD,
    ];
    for pair in cups.windows(2) {
        let (a, b) = (pair[0].band(), pair[1].band());
        assert!(
            b.membrane_stiffness > a.membrane_stiffness,
            "cup membrane monotone"
        );
        assert!(
            b.mass_per_vertex_kg > a.mass_per_vertex_kg,
            "cup mass monotone"
        );
    }
    for preset in fabric.iter().chain(cups.iter()) {
        assert_eq!(
            ClothPreset::parse(preset.name()).expect("roundtrip"),
            *preset
        );
    }
}

#[test]
fn collider_population_matches_corpus_proportion() {
    // A population authored in the corpus grammar: long chains
    // with capsules striding — sphere share should land near
    // the census's 269/(269+47) ≈ 0.85.
    let mut skeleton = BTreeMap::new();
    let mut joints = Vec::new();
    for i in 0..12 {
        let name = format!("Chain{i}");
        skeleton.insert(name.clone(), [0.0, -0.07 * i as f64, 0.0]);
        joints.push(name);
    }
    let chains = vec![ColliderChainSpec {
        joints,
        sphere_radius_m: 0.05,
        capsule_radius_m: 0.045,
        capsule_stride: 5,
    }];
    let (bindings, census) = author_colliders(&skeleton, &chains).expect("population authors");
    assert_eq!(census.spheres, 12);
    assert_eq!(census.capsules, 3); // segments 0, 5, 10
    assert_eq!(bindings.len(), 15);
    let share = census.sphere_share();
    assert!(
        (0.75..0.90).contains(&share),
        "sphere share {share} vs corpus 0.85"
    );
}

#[test]
fn twin_run_byte_identical_and_sensitive() {
    let skeleton = fixture_skeleton();
    let run = |preset: ClothPreset| -> String {
        let mut spec = skirt_spec();
        spec.preset = preset;
        let mut world = ClothWorld::new(spec, &skeleton, Vec::new(), 60).expect("world builds");
        for frame in 0..120usize {
            let dx = 0.05 * (2.0 * std::f64::consts::PI * frame as f64 / 60.0).sin();
            let mut joints = skeleton.clone();
            for p in joints.values_mut() {
                p[0] += dx;
            }
            world.step(&joints).expect("step");
        }
        world.state_hash()
    };
    let a = run(ClothPreset::CottonMid);
    let b = run(ClothPreset::CottonMid);
    assert_eq!(a, b, "twin runs must be byte-identical");
    let c = run(ClothPreset::DenimHeavy);
    assert_ne!(a, c, "hash must be sensitive to the preset");
}

#[test]
fn probed_response_collided_in_band() {
    let (report, series) = run_cloth_proof(&skirt_spec(), true).expect("proof runs");
    assert_eq!(series.len(), 240);
    assert_eq!(report.colliders, 11);
    assert!(
        report.peak_correlation > 0.4,
        "peak r {}",
        report.peak_correlation
    );
    assert!(
        report.lag_ms >= 0.0 && report.lag_ms <= 500.0,
        "lag {} ms",
        report.lag_ms
    );
    assert!(
        report.amplitude_ratio > 0.2 && report.amplitude_ratio < 5.0,
        "amplitude ratio {}",
        report.amplitude_ratio
    );
}

#[test]
fn collider_free_control_differs_measurably() {
    let (collided, collided_series) = run_cloth_proof(&skirt_spec(), true).expect("collided proof");
    let (free, free_series) = run_cloth_proof(&skirt_spec(), false).expect("free proof");
    assert_eq!(free.colliders, 0);
    let max_delta = collided_series
        .iter()
        .zip(free_series.iter())
        .map(|(a, b)| {
            (a[0] - b[0])
                .abs()
                .max((a[1] - b[1]).abs())
                .max((a[2] - b[2]).abs())
        })
        .fold(0.0f64, f64::max);
    assert!(
        max_delta > 0.001,
        "colliders must demonstrably act: max delta {max_delta} m"
    );
    assert_ne!(collided.series_freeze_hash, free.series_freeze_hash);
}

#[test]
fn dual_surface_json_equals_code() {
    let spec = skirt_spec();
    let parsed = GarmentSpec::from_json(spec.to_json().as_bytes()).expect("document parses");
    assert_eq!(parsed, spec);
    assert_eq!(parsed.freeze_hash(), spec.freeze_hash());
    // A hand-authored document (the human surface, written as
    // text) builds the identical garment and world hash.
    let hand = br#"{"format":"torogao-cloth-garment/1","name":"proof_skirt","kind":"skirt","anchor_joint":"Hips","radial_chains":12,"segments":4,"top_radius_m":0.16,"bottom_radius_m":0.34,"length_m":0.55,"preset":"cotton-mid"}"#;
    let hand_spec = GarmentSpec::from_json(hand).expect("hand document parses");
    assert_eq!(hand_spec.freeze_hash(), spec.freeze_hash());
    let skeleton = fixture_skeleton();
    let mut code_world = ClothWorld::new(spec, &skeleton, Vec::new(), 60).expect("code world");
    let mut hand_world = ClothWorld::new(hand_spec, &skeleton, Vec::new(), 60).expect("hand world");
    for _ in 0..30 {
        code_world.step(&skeleton).expect("code step");
        hand_world.step(&skeleton).expect("hand step");
    }
    assert_eq!(code_world.state_hash(), hand_world.state_hash());
}

// ---------------------------------------------------------------- adversarial

#[test]
fn planted_negative_dimension_refused_by_name() {
    let mut spec = skirt_spec();
    spec.top_radius_m = -0.16;
    let err = spec.validate().expect_err("negative radius must refuse");
    assert_eq!(err.code, TG_CLT_PARAM_BAND);
    let mut spec = skirt_spec();
    spec.length_m = -0.55;
    let err = spec.validate().expect_err("negative length must refuse");
    assert_eq!(err.code, TG_CLT_PARAM_BAND);
}

#[test]
fn planted_negative_collider_radius_refused_by_name() {
    let skeleton = fixture_skeleton();
    let chains = vec![ColliderChainSpec {
        joints: vec!["Hips".to_string(), "ThighL".to_string()],
        sphere_radius_m: -0.085,
        capsule_radius_m: 0.075,
        capsule_stride: 1,
    }];
    let err = author_colliders(&skeleton, &chains).expect_err("negative radius must refuse");
    assert_eq!(err.code, TG_CLT_PARAM_BAND);
}

#[test]
fn planted_zero_step_refused_by_name() {
    let skeleton = fixture_skeleton();
    let err = ClothWorld::new(skirt_spec(), &skeleton, Vec::new(), 0)
        .expect_err("zero step rate must refuse");
    assert_eq!(err.code, TG_CLT_STEP_CONFIG);
}

#[test]
fn unknown_preset_refused_by_name() {
    let err = ClothPreset::parse("aramid-x").expect_err("unknown preset must refuse");
    assert_eq!(err.code, TG_CLT_UNKNOWN_PRESET);
    let doc = br#"{"format":"torogao-cloth-garment/1","name":"g","kind":"skirt","anchor_joint":"Hips","radial_chains":12,"segments":4,"top_radius_m":0.16,"bottom_radius_m":0.34,"length_m":0.55,"preset":"aramid-x"}"#;
    let err = GarmentSpec::from_json(doc).expect_err("unknown preset in document must refuse");
    assert_eq!(err.code, TG_CLT_UNKNOWN_PRESET);
}

#[test]
fn missing_joint_refused_by_name() {
    let skeleton = fixture_skeleton();
    let chains = vec![ColliderChainSpec {
        joints: vec!["Hips".to_string(), "AnkleL".to_string()],
        sphere_radius_m: 0.05,
        capsule_radius_m: 0.045,
        capsule_stride: 1,
    }];
    let err = author_colliders(&skeleton, &chains).expect_err("absent joint must refuse");
    assert_eq!(err.code, TG_CLT_MISSING_JOINT);
    let mut spec = skirt_spec();
    spec.anchor_joint = "Waist".to_string();
    let err =
        ClothWorld::new(spec, &skeleton, Vec::new(), 60).expect_err("absent anchor must refuse");
    assert_eq!(err.code, TG_CLT_MISSING_JOINT);
    // A frame missing a collider joint refuses at resolve.
    let (bindings, _) = author_colliders(
        &skeleton,
        &[ColliderChainSpec {
            joints: vec!["Hips".to_string(), "ThighL".to_string()],
            sphere_radius_m: 0.05,
            capsule_radius_m: 0.045,
            capsule_stride: 1,
        }],
    )
    .expect("population authors");
    let mut frame = skeleton.clone();
    frame.remove("ThighL");
    let err = resolve_colliders(&bindings, &frame).expect_err("absent frame joint must refuse");
    assert_eq!(err.code, TG_CLT_MISSING_JOINT);
}

#[test]
fn out_of_range_shape_refused_by_name() {
    let mut spec = skirt_spec();
    spec.radial_chains = 3;
    let err = spec.validate().expect_err("too few chains must refuse");
    assert_eq!(err.code, TG_CLT_GARMENT_SHAPE);
    let mut spec = skirt_spec();
    spec.segments = 9;
    let err = spec.validate().expect_err("too many segments must refuse");
    assert_eq!(err.code, TG_CLT_GARMENT_SHAPE);
    let skeleton = fixture_skeleton();
    let chains = vec![ColliderChainSpec {
        joints: vec!["Hips".to_string()],
        sphere_radius_m: 0.05,
        capsule_radius_m: 0.045,
        capsule_stride: 0,
    }];
    let err = author_colliders(&skeleton, &chains).expect_err("zero stride must refuse");
    assert_eq!(err.code, TG_CLT_GARMENT_SHAPE);
}

#[test]
fn malformed_document_refused_by_name() {
    let err =
        GarmentSpec::from_json(br#"{"format":"other/9"}"#).expect_err("wrong format must refuse");
    assert_eq!(err.code, TG_CLT_MALFORMED);
    let err = GarmentSpec::from_json(b"not json").expect_err("non-JSON must refuse");
    assert_eq!(err.code, TG_CLT_MALFORMED);
    let err = GarmentSpec::from_json(
        br#"{"format":"torogao-cloth-garment/1","name":"g","kind":"cape","anchor_joint":"Hips","radial_chains":12,"segments":4,"top_radius_m":0.16,"bottom_radius_m":0.34,"length_m":0.55,"preset":"cotton-mid"}"#,
    )
    .expect_err("unknown kind must refuse");
    assert_eq!(err.code, TG_CLT_MALFORMED);
}
