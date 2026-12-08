//! Integration gates for the two-body contact-pair declaration
//! and the `two-body-scene/1` artefact (runtime two-body lane A).
//!
//! Coverage: SHA-256 known-answer controls, the proof-scene
//! artefact instance resolving against the loadable Fleet-A
//! substitute puppets (Aka / Midori INP fixtures), the
//! determinism twin (save -> load -> save byte-identical), and
//! the planted-error controls: bogus node name, corrupted pair,
//! self-pair, duplicate pair, degenerate offsets, version
//! mismatch, model-hash mismatch, and PSD binding refusals.

use torogao_rig::load_inp;
use torogao_rig::model::{
    Node, NodeKind, PsdLink, Puppet, RegionKind, SoftbodyDecl, SoftbodyRegion, TransformOffset,
};
use torogao_rig::twobody::{SceneModelInstance, TwoBodyScene, sha256_hex};

// ----------------------------------------------------------------
// Fixtures
// ----------------------------------------------------------------

fn group_node(uuid: u32, name: &str, parent: Option<usize>) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind: NodeKind::Group,
    }
}

fn puppet(node_names: &[&str], softbody: Option<SoftbodyDecl>) -> Puppet {
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes: node_names
            .iter()
            .enumerate()
            .map(|(i, name)| group_node(i as u32 + 1, name, if i == 0 { None } else { Some(0) }))
            .collect(),
        params: Vec::new(),
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

fn shoulder_decl() -> SoftbodyDecl {
    SoftbodyDecl {
        regions: vec![SoftbodyRegion {
            name: "shoulder_flesh".to_owned(),
            kind: RegionKind::UpperArm,
            chains: Vec::new(),
            params: RegionKind::UpperArm.default_params(),
            stiffness_curve: None,
            drag_curve: None,
            collider_groups: Vec::new(),
            size_norm: 0.5,
            firmness: 0.5,
            psd: Some(PsdLink {
                press_morph: Some("Press_Shoulder".to_owned()),
                seat_morph: None,
                press_max_depth_m: 0.025,
                seat_max_depth_m: 0.03,
            }),
        }],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: Vec::new(),
        lactation: None,
        reaction: None,
    }
}

fn scene_json(pairs: &str) -> String {
    format!(
        r##"{{
  "format": "two-body-scene/1",
  "name": "test-scene",
  "models": [
    {{"slot": "a", "reference": "rig-a.inx", "sha256": null}},
    {{"slot": "b", "reference": "rig-b.inx", "sha256": null}}
  ],
  "placements": [
    {{"translation": [0, 0], "rotation": 0}},
    {{"translation": [100, 0], "rotation": 0}}
  ],
  "pairs": [{pairs}],
  "drive_clip_pair": null,
  "notes": []
}}"##
    )
}

fn pair_json(name: &str, source: &str, receiving: &str, psd: &str) -> String {
    format!(
        r##"{{
      "name": "{name}",
      "source": {{"node": "{source}", "offset_mm": [0, 0, 0]}},
      "receiving": {{"node": "{receiving}", "offset_mm": [0, 0, 0], "band_half_extents_mm": [40, 15]}},
      "psd": {psd},
      "target_offset_mm": 15,
      "contact_band_mm": 5,
      "penetration": {{"value_mm": 2, "status": "proposed"}}
    }}"##
    )
}

fn instance<'a>(slot: &'a str, puppet: &'a Puppet) -> SceneModelInstance<'a> {
    SceneModelInstance {
        slot,
        puppet,
        sha256: None,
    }
}

// ----------------------------------------------------------------
// Hash controls
// ----------------------------------------------------------------

#[test]
fn sha256_matches_known_answers() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

// ----------------------------------------------------------------
// Happy path + PSD binding
// ----------------------------------------------------------------

#[test]
fn declaration_resolves_against_two_puppets() {
    let json = scene_json(&pair_json(
        "palm-on-shoulder",
        "PalmL",
        "ShoulderR",
        r#"{"region": "shoulder_flesh", "family": "press"}"#,
    ));
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let a = puppet(&["Root", "PalmL", "PalmR"], None);
    let b = puppet(&["Root", "ShoulderL", "ShoulderR"], Some(shoulder_decl()));
    let resolved = scene
        .resolve(instance("a", &a), instance("b", &b))
        .expect("pair resolves");
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].source_node, 1);
    assert_eq!(resolved[0].receiving_node, 2);
    assert_eq!(resolved[0].psd_region, Some(0));
    assert_eq!(resolved[0].pair.target_offset_mm, 15.0);
}

#[test]
fn round_trip_is_byte_identical_twin() {
    let json = scene_json(&pair_json(
        "palm-on-shoulder",
        "PalmL",
        "ShoulderR",
        r#"{"region": "shoulder_flesh", "family": "press"}"#,
    ));
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let bytes1 = scene.to_bytes();
    let scene2 = TwoBodyScene::parse(&bytes1).expect("serialized scene re-parses");
    let bytes2 = scene2.to_bytes();
    assert_eq!(bytes1, bytes2, "save -> load -> save must be identical");
    assert_eq!(scene, scene2);
    assert_eq!(scene.content_hash(), scene2.content_hash());
    assert_eq!(scene.content_hash(), sha256_hex(&bytes1));
}

// ----------------------------------------------------------------
// Planted-error controls (each must TRIP by name)
// ----------------------------------------------------------------

#[test]
fn bogus_node_name_refuses_by_name() {
    let json = scene_json(&pair_json("p", "NoSuchPalm", "ShoulderR", "null"));
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let a = puppet(&["Root", "PalmL"], None);
    let b = puppet(&["Root", "ShoulderR"], None);
    let err = scene
        .resolve(instance("a", &a), instance("b", &b))
        .expect_err("bogus node must refuse");
    assert_eq!(err.code, "TRG-TWB-002");
    assert!(
        err.message.contains("NoSuchPalm"),
        "error names the node: {err}"
    );
}

#[test]
fn corrupted_pair_in_artefact_fails_load() {
    // Planted corruption: the pair's target offset is zeroed in
    // the serialized artefact; load must refuse, not repair.
    let json = scene_json(&pair_json("p", "PalmL", "ShoulderR", "null"));
    let corrupted = json.replace("\"target_offset_mm\": 15", "\"target_offset_mm\": 0");
    assert_ne!(corrupted, json);
    let err = TwoBodyScene::parse(corrupted.as_bytes()).expect_err("corrupted pair must refuse");
    assert_eq!(err.code, "TRG-TWB-003");
    assert!(err.message.contains("target_offset_mm"), "{err}");
}

#[test]
fn self_pair_refuses() {
    // Both slots pin the same model content and the pair anchors
    // the same node on both sides: a self-pair.
    let json = scene_json(&pair_json("p", "PalmL", "PalmL", "null")).replace(
        "\"reference\": \"rig-b.inx\"",
        "\"reference\": \"rig-a.inx\"",
    );
    let err = TwoBodyScene::parse(json.as_bytes()).expect_err("self-pair must refuse");
    assert_eq!(err.code, "TRG-TWB-003");
    assert!(err.message.contains("self-pair"), "{err}");
}

#[test]
fn duplicate_pair_refuses() {
    let one = pair_json("p", "PalmL", "ShoulderR", "null");
    let json = scene_json(&format!("{one}, {one}"));
    let err = TwoBodyScene::parse(json.as_bytes()).expect_err("duplicate must refuse");
    assert_eq!(err.code, "TRG-TWB-003");
}

#[test]
fn degenerate_band_refuses() {
    let json = scene_json(&pair_json("p", "PalmL", "ShoulderR", "null")).replace(
        "\"band_half_extents_mm\": [40, 15]",
        "\"band_half_extents_mm\": [0, 15]",
    );
    let err = TwoBodyScene::parse(json.as_bytes()).expect_err("zero band must refuse");
    assert_eq!(err.code, "TRG-TWB-003");
}

#[test]
fn version_mismatch_refuses() {
    let json = scene_json(&pair_json("p", "PalmL", "ShoulderR", "null"))
        .replace("two-body-scene/1", "two-body-scene/99");
    let err = TwoBodyScene::parse(json.as_bytes()).expect_err("version must refuse");
    assert_eq!(err.code, "TRG-TWB-001");
}

#[test]
fn model_hash_mismatch_and_missing_refuse() {
    let json = scene_json(&pair_json("p", "PalmL", "ShoulderR", "null")).replace(
        "\"sha256\": null",
        "\"sha256\": \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"",
    );
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let a = puppet(&["Root", "PalmL"], None);
    let b = puppet(&["Root", "ShoulderR"], None);
    // Missing hash on a pinned model.
    let err = scene
        .resolve(instance("a", &a), instance("b", &b))
        .expect_err("missing model hash must refuse");
    assert_eq!(err.code, "TRG-TWB-002");
    // Wrong hash.
    let wrong = SceneModelInstance {
        slot: "a",
        puppet: &a,
        sha256: Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
    };
    let err = scene
        .resolve(wrong, instance("b", &b))
        .expect_err("hash mismatch must refuse");
    assert_eq!(err.code, "TRG-TWB-002");
    assert!(err.message.contains("hash mismatch"), "{err}");
}

#[test]
fn psd_binding_refusals() {
    let a = puppet(&["Root", "PalmL"], None);
    // Region absent from the receiving model (no softbody at all).
    let json = scene_json(&pair_json(
        "p",
        "PalmL",
        "ShoulderR",
        r#"{"region": "shoulder_flesh", "family": "press"}"#,
    ));
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let b = puppet(&["Root", "ShoulderR"], None);
    let err = scene
        .resolve(instance("a", &a), instance("b", &b))
        .expect_err("missing region must refuse");
    assert_eq!(err.code, "TRG-TWB-002");
    // Family the region carries no morph for (seat).
    let json = scene_json(&pair_json(
        "p",
        "PalmL",
        "ShoulderR",
        r#"{"region": "shoulder_flesh", "family": "seat"}"#,
    ));
    let scene = TwoBodyScene::parse(json.as_bytes()).expect("scene parses");
    let b = puppet(&["Root", "ShoulderR"], Some(shoulder_decl()));
    let err = scene
        .resolve(instance("a", &a), instance("b", &b))
        .expect_err("morphless family must refuse");
    assert_eq!(err.code, "TRG-TWB-003");
}

// ----------------------------------------------------------------
// The proof-scene artefact instance
// ----------------------------------------------------------------

fn fixture_bytes(rel: &str) -> Vec<u8> {
    let path = format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

#[test]
fn proof_scene_instance_resolves_against_substitute_puppets() {
    let artefact = fixture_bytes("crates/torogao-rig/tests/fixtures/two-body/proof-scene.json");
    let scene = TwoBodyScene::parse(&artefact).expect("proof scene parses");
    assert_eq!(scene.pairs.len(), 2);
    assert!(
        scene.notes.iter().any(|n| n.contains("SUBSTITUTION")),
        "the substitution must be named in the artefact record"
    );
    let aka_bytes = fixture_bytes("fixtures/example-models/aka/Aka.inx");
    let midori_bytes = fixture_bytes("fixtures/example-models/midori/Midori.inx");
    // The artefact pins the substitutes' content hashes; the
    // crate's SHA-256 must agree with the pins (themselves taken
    // from an external sha256 census of the fixture files).
    let aka_sha = sha256_hex(&aka_bytes);
    let midori_sha = sha256_hex(&midori_bytes);
    assert_eq!(scene.models[0].sha256.as_deref(), Some(aka_sha.as_str()));
    assert_eq!(scene.models[1].sha256.as_deref(), Some(midori_sha.as_str()));
    let aka = load_inp(&aka_bytes).expect("Aka loads");
    let midori = load_inp(&midori_bytes).expect("Midori loads");
    let resolved = scene
        .resolve(
            SceneModelInstance {
                slot: "a",
                puppet: &aka,
                sha256: Some(&aka_sha),
            },
            SceneModelInstance {
                slot: "b",
                puppet: &midori,
                sha256: Some(&midori_sha),
            },
        )
        .expect("proof pairs resolve against the substitutes");
    assert_eq!(resolved.len(), 2);
    for pair in &resolved {
        assert_eq!(pair.pair.target_offset_mm, 15.0);
        assert_eq!(pair.pair.contact_band_mm, 5.0);
        assert_eq!(
            pair.pair.penetration,
            torogao_rig::twobody::PenetrationTolerance::estate_default(),
            "the shipped 2 mm tolerance is the ratified estate default"
        );
    }
    // Determinism twin on the shipped instance.
    let bytes1 = scene.to_bytes();
    let scene2 = TwoBodyScene::parse(&bytes1).expect("re-parse");
    assert_eq!(bytes1, scene2.to_bytes());
}

#[test]
fn estate_default_tolerance_is_ratified_2mm_and_declared_data_wins() {
    // The ratified estate default (Owner ruling 2026-11-30):
    // 2.0 mm at status Ratified.
    let default = torogao_rig::twobody::PenetrationTolerance::estate_default();
    assert_eq!(
        default.value_mm,
        torogao_rig::twobody::ESTATE_DEFAULT_PENETRATION_TOLERANCE_MM
    );
    assert_eq!(default.value_mm, 2.0);
    assert_eq!(
        default.status,
        torogao_rig::twobody::ToleranceStatus::Ratified
    );

    // Control: a scene declaring its own tolerance keeps it
    // verbatim -- the ratified default never overwrites
    // declared data -- and the declaration round-trips
    // byte-identically through the serializer.
    let pair = r##"{
      "name": "palm-on-shoulder",
      "source": {"node": "PalmL", "offset_mm": [0, 0, 0]},
      "receiving": {"node": "ShoulderR", "offset_mm": [0, 0, 0], "band_half_extents_mm": [40, 15]},
      "psd": null,
      "target_offset_mm": 15,
      "contact_band_mm": 5,
      "penetration": {"value_mm": 3.5, "status": "proposed"}
    }"##;
    let scene = TwoBodyScene::parse(scene_json(pair).as_bytes()).expect("scene parses");
    let declared = scene.pairs[0].penetration;
    assert_eq!(declared.value_mm, 3.5);
    assert_eq!(
        declared.status,
        torogao_rig::twobody::ToleranceStatus::Proposed
    );
    assert_ne!(declared, default);
    let bytes = scene.to_bytes();
    let text = String::from_utf8(bytes.clone()).expect("serialized scene is utf8");
    assert!(
        text.contains("\"value_mm\": 3.5") && text.contains("\"status\": \"proposed\""),
        "declared tolerance must serialize verbatim: {text}"
    );
    let reparsed = TwoBodyScene::parse(&bytes).expect("serialized scene re-parses");
    assert_eq!(reparsed.pairs[0].penetration, declared);
    assert_eq!(reparsed.to_bytes(), bytes);
}
