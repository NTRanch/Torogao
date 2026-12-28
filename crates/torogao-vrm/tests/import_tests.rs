//! Import gates: consumption of `VRMC_vrm` meta and humanoid,
//! `VRMC_springBone` mapped onto the torogao-rig softbody form,
//! round-trip reconciliation, and the planted controls (corrupt
//! spring, unknown extension, VRM 0.x) the importer must refuse
//! by name.
//!
//! The spring leg's specimens are planted synthetics built
//! through the crate's own exporter (the estate's real-file VRM
//! specimens carry no spring block — see the lane record); the
//! meta/humanoid legs additionally gate on the real specimens
//! when `TOROGAO_VRM_TEST_SPECIMENS` names their directory.

mod common;

use serde_json::{Value, json};
use torogao_vrm::glb::{node_parents, parse_glb, write_glb};
use torogao_vrm::{ExportOptions, VrmError, VrmProfile, export_vrm, import_vrm, prepare_spring};

use common::{COMPLETE_PROFILE, fixture_glb};

fn profile() -> VrmProfile {
    VrmProfile::load(COMPLETE_PROFILE).expect("fixture profile checks")
}

/// The spring record the synthetic specimens carry: one chain
/// (Spine -> Spine1, a direct parent/child run as the softbody
/// form requires), one sphere collider on Head, one group.
const SPRING_RON: &str = r#"(
    id: "torogao-vrm-spring/1",
    colliders: [(
        node: "Head",
        shape: Sphere(offset: (0.0, 0.1, 0.0), radius: 0.12),
    )],
    collider_groups: [(name: "head guard", colliders: [0])],
    chains: [(
        name: "spine sway",
        joints: [
            (node: "Spine", hit_radius: 0.05, stiffness: 1.0, gravity_power: 0.5, gravity_dir: (0.0, -1.0, 0.0), drag_force: 0.5),
            (node: "Spine1", hit_radius: 0.05, stiffness: 0.8, gravity_power: 0.5, gravity_dir: (0.0, -1.0, 0.0), drag_force: 0.4),
        ],
        collider_groups: [0],
    )],
)"#;

/// The fixture GLB with a rest translation on every node, so
/// spring chains can derive their softbody tail offsets.
fn translated_fixture() -> Vec<u8> {
    let glb = parse_glb(&fixture_glb(&[], None)).expect("fixture parses");
    let mut json = glb.json.clone();
    for node in json["nodes"].as_array_mut().expect("nodes array") {
        node["translation"] = json!([0.0, 0.1, 0.0]);
    }
    write_glb(&json, &glb.bin).expect("fixture rewrites")
}

/// Export the synthetic specimen: fixture + profile + spring.
fn synthetic_vrm() -> Vec<u8> {
    let source = translated_fixture();
    let spring = prepare_spring(SPRING_RON, &source).expect("spring resolves");
    let options = ExportOptions {
        expressions: None,
        spring: Some(&spring),
    };
    export_vrm(&source, Some(&profile()), &options).expect("export")
}

/// Edit an exported VRM's JSON and re-serialize it as a GLB.
fn edited_vrm(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let glb = parse_glb(bytes).expect("vrm parses");
    let mut json = glb.json.clone();
    edit(&mut json);
    write_glb(&json, &glb.bin).expect("vrm rewrites")
}

#[test]
fn import_consumes_spring_and_meta() {
    let imported = import_vrm(&synthetic_vrm()).expect("import consumes");
    // Meta is the profile's, verbatim and complete.
    assert_eq!(imported.meta, profile().meta_json());
    assert_eq!(imported.meta["name"], "Fixture Character");
    // Humanoid reconciled: every fixture bone, as triples.
    assert_eq!(imported.humanoid.len(), 54);
    assert!(imported.humanoid.iter().any(|bone| bone.vrm == "hips"));
    // Spring consumed, not counted-and-dropped.
    let spring = imported.spring.as_ref().expect("spring present");
    assert_eq!(spring.chains.len(), 1);
    assert_eq!(spring.chains[0].joints.len(), 2);
    assert_eq!(spring.chains[0].joints[1].node_name, "Spine1");
    assert_eq!(spring.chains[0].joints[1].stiffness, 0.8);
    assert_eq!(spring.colliders.len(), 1);
    assert_eq!(
        spring.collider_groups[0].name.as_deref(),
        Some("head guard")
    );
    // The mapping produced a payload and no losses to name.
    assert!(imported.softbody_payload.is_some());
    assert!(
        imported.mapping_notes.is_empty(),
        "notes: {:?}",
        imported.mapping_notes
    );
}

#[test]
fn softbody_payload_parses_and_resolves_in_torogao_rig() {
    let bytes = synthetic_vrm();
    let imported = import_vrm(&bytes).expect("import consumes");
    let payload = imported.softbody_payload.as_ref().expect("payload");
    let text = serde_json::to_string(payload).expect("payload serializes");
    let decl = torogao_rig::softbody::parse_softbody_payload(text.as_bytes())
        .expect("torogao-rig parses the mapped payload");
    assert_eq!(decl.regions.len(), 1);
    assert_eq!(decl.regions[0].name, "spine sway");
    assert_eq!(decl.regions[0].params.stiffness, 1.0);
    assert_eq!(decl.regions[0].params.drag, 0.5);
    assert_eq!(
        decl.regions[0].stiffness_curve.as_deref(),
        Some(&[1.0, 0.8][..])
    );
    assert_eq!(decl.regions[0].drag_curve.as_deref(), Some(&[1.0, 0.8][..]));
    assert_eq!(decl.collider_groups.len(), 1);
    assert_eq!(decl.collider_groups[0].name, "head guard");

    // Resolve against the model's own node table.
    let glb = parse_glb(&bytes).expect("vrm parses");
    let parents = node_parents(&glb.json);
    let nodes: Vec<torogao_rig::softbody::NodeInfo> = glb.json["nodes"]
        .as_array()
        .expect("nodes array")
        .iter()
        .enumerate()
        .map(|(index, node)| torogao_rig::softbody::NodeInfo {
            name: node["name"].as_str().unwrap_or("").to_string(),
            parent: parents[index],
            rest_translation: torogao_rig::math::Vec3::new(0.0, 0.1, 0.0),
        })
        .collect();
    let resolved = torogao_rig::softbody::resolve_softbody(decl, &nodes, &[])
        .expect("torogao-rig resolves the mapped payload");
    assert_eq!(resolved.regions.len(), 1);
    assert_eq!(resolved.regions[0].chains[0].joints.len(), 2);
    assert_eq!(resolved.collider_groups.len(), 1);
}

#[test]
fn round_trip_reconciles_spring_and_meta() {
    let first = import_vrm(&synthetic_vrm()).expect("first import");
    // Re-export from the first import's own source: strip the
    // extensions back off, re-apply profile + spring record.
    let source = edited_vrm(&synthetic_vrm(), |json| {
        let root = json.as_object_mut().expect("root object");
        root.remove("extensions");
        root.remove("extensionsUsed");
    });
    let spring = prepare_spring(SPRING_RON, &source).expect("spring resolves");
    let options = ExportOptions {
        expressions: None,
        spring: Some(&spring),
    };
    let second_bytes = export_vrm(&source, Some(&profile()), &options).expect("re-export");
    let second = import_vrm(&second_bytes).expect("second import");
    assert_eq!(first.meta, second.meta);
    assert_eq!(first.humanoid, second.humanoid);
    assert_eq!(first.spring, second.spring);
    assert_eq!(first.softbody_payload, second.softbody_payload);
}

/// A VRM-legal chain that skips levels (ancestry holds, direct
/// parent/child does not) cannot project onto the softbody
/// form: it is carried verbatim and the loss is named, while
/// the import itself succeeds.
#[test]
fn non_direct_chain_is_carried_not_projected() {
    let source = translated_fixture();
    let ron = SPRING_RON.replace("\"Spine1\"", "\"Head\"");
    let spring = prepare_spring(&ron, &source).expect("spring resolves");
    let options = ExportOptions {
        expressions: None,
        spring: Some(&spring),
    };
    let bytes = export_vrm(&source, Some(&profile()), &options).expect("export");
    let imported = import_vrm(&bytes).expect("import consumes");
    assert!(imported.spring.is_some());
    assert!(imported.softbody_payload.is_none());
    assert!(
        imported
            .mapping_notes
            .iter()
            .any(|note| note.contains("not direct parent/child")),
        "notes: {:?}",
        imported.mapping_notes
    );
}

#[test]
fn import_is_deterministic() {
    let bytes = synthetic_vrm();
    assert_eq!(
        import_vrm(&bytes).expect("first"),
        import_vrm(&bytes).expect("second")
    );
}

#[test]
fn no_spring_block_imports_with_no_payload() {
    let source = translated_fixture();
    let bytes = export_vrm(&source, Some(&profile()), &ExportOptions::default()).expect("export");
    let imported = import_vrm(&bytes).expect("import consumes");
    assert!(imported.spring.is_none());
    assert!(imported.softbody_payload.is_none());
    assert!(imported.mapping_notes.is_empty());
}

/// Planted control: a spring parameter outside the VRM spec's
/// range must refuse the import, naming the parameter.
#[test]
fn planted_corrupt_spring_is_refused_by_name() {
    let corrupt = edited_vrm(&synthetic_vrm(), |json| {
        json["extensions"]["VRMC_springBone"]["springs"][0]["joints"][0]["dragForce"] = json!(1.5);
    });
    let err = import_vrm(&corrupt).expect_err("corrupt spring must refuse");
    assert!(
        matches!(err, VrmError::SpringValueOutOfRange { ref field, .. } if field == "dragForce"),
        "got: {err}"
    );
}

/// Planted control: an extension the importer does not consume
/// must refuse the import, naming the extension.
#[test]
fn planted_unknown_extension_is_refused_by_name() {
    let planted = edited_vrm(&synthetic_vrm(), |json| {
        json["extensions"]["VRMX_bogus"] = json!({});
        json["extensionsUsed"]
            .as_array_mut()
            .expect("extensionsUsed array")
            .push(json!("VRMX_bogus"));
    });
    let err = import_vrm(&planted).expect_err("unknown extension must refuse");
    assert!(
        matches!(err, VrmError::UnknownExtension { ref name } if name == "VRMX_bogus"),
        "got: {err}"
    );
}

/// Planted control: a VRM 0.x file refuses by name.
#[test]
fn vrm_0x_is_refused_by_name() {
    let document = json!({
        "asset": {"version": "2.0"},
        "nodes": [],
        "extensionsUsed": ["VRM"],
        "extensions": {"VRM": {"specVersion": "0.0"}},
    });
    let bytes = write_glb(&document, &[]).expect("0.x file writes");
    let err = import_vrm(&bytes).expect_err("0.x must refuse");
    assert!(
        matches!(err, VrmError::UnsupportedVrmVersion { .. }),
        "got: {err}"
    );
}

/// The estate's real-file specimens (meta + humanoid legs;
/// neither carries a spring block). Env-gated so the suite
/// stays hermetic; the gate run sets the variable.
#[test]
fn seraphine_specimens_import() {
    let Ok(dir) = std::env::var("TOROGAO_VRM_TEST_SPECIMENS") else {
        eprintln!("seraphine specimens skipped: TOROGAO_VRM_TEST_SPECIMENS is unset");
        return;
    };
    for file in ["seraphine.vrm", "seraphine_graded.vrm"] {
        let bytes = std::fs::read(format!("{dir}/{file}")).expect("specimen reads");
        let imported = import_vrm(&bytes).expect("specimen imports");
        assert_eq!(imported.meta["name"], "Séraphine");
        assert_eq!(imported.humanoid.len(), 18);
        assert!(imported.spring.is_none());
        assert!(imported.softbody_payload.is_none());
        // Meta equals the file's own meta object, mechanically.
        let glb = parse_glb(&bytes).expect("specimen parses");
        assert_eq!(imported.meta, glb.json["extensions"]["VRMC_vrm"]["meta"]);
        // Twin-run determinism on the real file.
        assert_eq!(imported, import_vrm(&bytes).expect("second import"));
    }
}
