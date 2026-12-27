//! Gate: a fixture avatar pair in torogao's format (GLB)
//! transferred end-to-end through the core pipeline, with the
//! DAT assertion classes checked in the host format —
//! transforms (root takes scale only), component copy with
//! target-binding preservation, blendshape weights by name,
//! rig-protected subtrees, unique-name fallback, controller
//! adaptation with binding-path remap, armature-scale
//! diagnosis, and the humanoid autofix.
//!
//! Ported from the seat-era crate's gate; the fixtures are
//! byte-identical. Assertions that read the seat core's own
//! field model now read the binding's encodings of the same
//! facts (the companion component core-side, the extras entry
//! in the exported document).

use serde_json::{Value, json};
use torogao_avatar_transfer::matching::build_path_map;
use torogao_avatar_transfer::model::{Component, RefValue};
use torogao_avatar_transfer::transfer::TransferOptions;
use torogao_avatar_transfer_glb::{autofix_humanoid, import_pair, transfer_glb};
use torogao_vrm::glb::{GlbFile, parse_glb, write_glb};

fn glb(json: Value) -> GlbFile {
    let bytes = write_glb(&json, &[]).expect("write fixture GLB");
    parse_glb(&bytes).expect("parse fixture GLB")
}

/// The source outfit avatar: a rig whose Spine/Head sit
/// directly under Hips, a hat with a generic component, a body
/// whose blendshapes are ordered [Blink, Smile], and a Wave
/// animation bound to the Spine path.
fn source_glb() -> GlbFile {
    glb(json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"name": "Outfit", "nodes": [0]}],
        "nodes": [
            {"name": "Root", "scale": [2.0, 2.0, 2.0], "children": [1, 5]},
            {"name": "Armature", "scale": [0.01, 0.01, 0.01], "children": [2]},
            {"name": "Hips", "translation": [0.0, 1.0, 0.0], "children": [3]},
            {"name": "Spine", "children": [4, 8]},
            {"name": "Head", "children": [6]},
            {
                "name": "Body", "mesh": 0, "skin": 0, "weights": [0.25, 0.75],
                "extras": {"torogao_avatar_transfer": {"components": [
                    {"kind": "SkinnedMeshRenderer", "occurrence": 0,
                     "fields": {"quality": {"$int": 3}}}
                ]}}
            },
            {
                "name": "Hat", "translation": [0.0, 2.2, 0.0], "mesh": 1, "children": [7],
                "extras": {"torogao_avatar_transfer": {"components": [
                    {"kind": "Charm", "occurrence": 0,
                     "fields": {"power": {"$int": 5},
                                "target": {"$node": "Armature/Hips/Spine/Head"}}}
                ]}}
            },
            {"name": "Charm", "translation": [0.0, 0.3, 0.0]},
            {"name": "Chest"}
        ],
        "meshes": [
            {"name": "BodyMesh",
             "extras": {"targetNames": ["Blink", "Smile"]},
             "primitives": [{"material": 0, "targets": [{}, {}]}]},
            {"name": "HatMesh", "primitives": [{"material": 1}]}
        ],
        "materials": [{"name": "SkinMat"}, {"name": "HatMat"}],
        "skins": [{"joints": [2, 3, 4], "skeleton": 2}],
        "animations": [{
            "name": "Wave",
            "channels": [{"sampler": 0, "target": {"node": 3, "path": "rotation"}}],
            "samplers": [{"input": 0, "output": 1}]
        }],
        "accessors": [{}, {}],
        "extensions": {"VRMC_vrm": {
            "specVersion": "1.0",
            "humanoid": {"humanBones": {
                "hips": {"node": 2}, "spine": {"node": 3},
                "head": {"node": 4}, "chest": {"node": 8}
            }}
        }},
        "extensionsUsed": ["VRMC_vrm"]
    }))
}

/// The target base avatar: an extra Core bone between Hips and
/// Spine (so Spine's path differs), a Tail joint the source
/// lacks, an unprotected JunkProp, blendshapes ordered
/// [Smile, Blink, JawOpen], SkinMat at a different index, and
/// its own Idle animation.
fn target_glb() -> GlbFile {
    glb(json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"name": "Base", "nodes": [0]}],
        "nodes": [
            {"name": "Root", "translation": [9.0, 9.0, 9.0], "children": [1, 6, 9]},
            {"name": "Armature", "children": [2]},
            {"name": "Hips", "children": [3, 8]},
            {"name": "Core", "children": [4]},
            {"name": "Spine", "children": [5]},
            {"name": "Head", "children": [7]},
            {"name": "Body", "mesh": 0, "skin": 0, "weights": [0.0, 0.0, 0.0]},
            {"name": "Charm", "translation": [5.0, 5.0, 5.0]},
            {"name": "Tail"},
            {"name": "JunkProp"}
        ],
        "meshes": [
            {"name": "BodyMeshT",
             "extras": {"targetNames": ["Smile", "Blink", "JawOpen"]},
             "primitives": [{"material": 0, "targets": [{}, {}, {}]}]}
        ],
        "materials": [{"name": "OtherMat"}, {"name": "SkinMat"}],
        "skins": [{"joints": [2, 4, 5, 8], "skeleton": 2}],
        "animations": [{
            "name": "Idle",
            "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}],
            "samplers": [{"input": 0, "output": 1}]
        }],
        "accessors": [{}, {}],
        "extensions": {"VRMC_vrm": {
            "specVersion": "1.0",
            "humanoid": {"humanBones": {
                "hips": {"node": 2}, "spine": {"node": 4}, "head": {"node": 5}
            }}
        }},
        "extensionsUsed": ["VRMC_vrm"]
    }))
}

/// Find a node in an exported GLB by its name path ("" = root).
fn node_at<'a>(json: &'a Value, path: &str) -> Option<&'a Value> {
    let nodes = json.get("nodes")?.as_array()?;
    let root = json["scenes"][0]["nodes"][0].as_u64()? as usize;
    let mut current = nodes.get(root)?;
    if path.is_empty() {
        return Some(current);
    }
    for part in path.split('/') {
        let children = current.get("children")?.as_array()?;
        current = children
            .iter()
            .filter_map(|child| nodes.get(child.as_u64()? as usize))
            .find(|child| child.get("name").and_then(Value::as_str) == Some(part))?;
    }
    Some(current)
}

fn node_index_of(json: &Value, path: &str) -> Option<usize> {
    let target = node_at(json, path)?;
    let nodes = json.get("nodes")?.as_array()?;
    nodes.iter().position(|node| node == target)
}

fn all_names(json: &Value) -> Vec<String> {
    json["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .filter_map(|node| node.get("name"))
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

#[test]
fn glb_pair_transfers_end_to_end() {
    let source = source_glb();
    let target = target_glb();
    let (out, target_avatar, assets, report) =
        transfer_glb(&source, &target, &TransferOptions::default()).expect("transfer");

    // --- Report classes -------------------------------------
    assert_eq!(report.deleted_nodes, vec!["JunkProp".to_string()]);
    assert_eq!(
        report.created_nodes,
        vec![
            "Armature/Hips/Core/Spine/Chest".to_string(),
            "Armature/Hips/Core/Spine/Head/Hat".to_string(),
        ]
    );
    assert_eq!(report.core.blendshape_weights_copied, 2);
    let diagnosis = report.scale_diagnosis.expect("scale diagnosis fires");
    assert_eq!(diagnosis.source_scale_x, 0.01);
    assert_eq!(diagnosis.target_scale_x, 1.0);
    assert_eq!(diagnosis.ratio, 100.0);

    // --- Core-side: component copy with binding preservation -
    let paths = build_path_map(&target_avatar);
    let body = &target_avatar.nodes[paths["Body"]];
    let smr = body
        .components
        .iter()
        .find_map(|component| match component {
            Component::SkinnedMeshRenderer(renderer) => Some(renderer),
            _ => None,
        })
        .expect("body skinned renderer");
    // The plain field arrived from the source, riding on the
    // renderer's companion component in the binding's tagged
    // encoding (the core has no scalar field values)...
    let companion = body
        .components
        .iter()
        .find_map(|component| match component {
            Component::Generic(generic)
                if generic.type_name
                    == "torogao-avatar-transfer-glb:fields/SkinnedMeshRenderer" =>
            {
                Some(generic)
            }
            _ => None,
        })
        .expect("renderer companion");
    assert!(companion.fields.contains(&(
        "quality".to_string(),
        RefValue::Asset("glb-field:int:3".to_string()),
    )));
    // ...while the target's own bindings survived: its mesh is
    // the target file's body mesh, and its bone list still
    // holds the target-only Tail joint.
    let target_mesh_name = &assets.meshes[smr.mesh.expect("mesh")].name;
    assert_eq!(target_mesh_name, "BodyMeshT");
    let bone_names: Vec<&str> = smr
        .bones
        .iter()
        .flatten()
        .map(|bone| target_avatar.nodes[*bone].name.as_str())
        .collect();
    assert!(bone_names.contains(&"Tail"), "bones: {bone_names:?}");

    // --- Core-side: controller adaptation --------------------
    let animator = target_avatar.nodes[0]
        .components
        .iter()
        .find_map(|component| match component {
            Component::Animator(animator) => Some(animator),
            _ => None,
        })
        .expect("root animator");
    let controller = &assets.controllers[animator.controller.expect("controller")];
    assert_eq!(controller.name, "AvatarController_ADT");
    let wave = assets
        .clips
        .iter()
        .find(|clip| clip.name == "Wave_ADT")
        .expect("adapted clip");
    assert_eq!(wave.bindings.len(), 1);
    assert_eq!(wave.bindings[0].path, "Armature/Hips/Core/Spine");
    assert_eq!(wave.bindings[0].property_name, "rotation");

    // --- Exported GLB ----------------------------------------
    // The export itself round-trips through the GLB container.
    let bytes = write_glb(&out.json, &out.bin).expect("write export");
    let out = parse_glb(&bytes).expect("re-parse export");
    let json = &out.json;

    // Transforms: the root takes only the source root's scale.
    let root_json = node_at(json, "").expect("root");
    assert_eq!(root_json["scale"], json!([2.0, 2.0, 2.0]));
    assert_eq!(root_json["translation"], json!([9.0, 9.0, 9.0]));

    // Blendshape weights by name, in the target mesh's order
    // [Smile, Blink, JawOpen]: Smile and Blink copied, JawOpen
    // untouched.
    let body_json = node_at(json, "Body").expect("body");
    assert_eq!(body_json["weights"], json!([0.75, 0.25, 0.0]));
    // The structural extras field round-tripped into the
    // exported renderer's extras entry, in the host format.
    let body_components = &body_json["extras"]["torogao_avatar_transfer"]["components"];
    let body_smr = body_components
        .as_array()
        .expect("body entries")
        .iter()
        .find(|entry| entry["kind"] == json!("SkinnedMeshRenderer"))
        .expect("renderer entry");
    assert_eq!(body_smr["fields"]["quality"], json!({"$int": 3}));
    // Materials by name: the body's primitive now points at the
    // target file's own SkinMat (index 1), not the source's 0.
    let body_mesh = body_json["mesh"].as_u64().expect("mesh index") as usize;
    assert_eq!(
        json["meshes"][body_mesh]["primitives"][0]["material"],
        json!(1)
    );

    // Protected subtree: Tail (a skin joint) and Core (an
    // ancestor of joints) survive; JunkProp is gone.
    let names = all_names(json);
    assert!(names.contains(&"Tail".to_string()));
    assert!(names.contains(&"Core".to_string()));
    assert!(!names.contains(&"JunkProp".to_string()));
    // The skin's joints were remapped, not dropped.
    let tail_index = node_index_of(json, "Armature/Hips/Tail").expect("tail index");
    let joints: Vec<u64> = json["skins"][0]["joints"]
        .as_array()
        .expect("joints")
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    assert!(joints.contains(&(tail_index as u64)));

    // Created node: Hat exists under Head, carries no geometry
    // (the source base's own mesh is never cloned across), and
    // its generic component's node reference was remapped to
    // the target's Head path.
    let hat = node_at(json, "Armature/Hips/Core/Spine/Head/Hat").expect("hat created");
    assert!(
        hat.get("mesh").is_none(),
        "hat must not gain geometry: {hat}"
    );
    let components = &hat["extras"]["torogao_avatar_transfer"]["components"];
    let charm = components
        .as_array()
        .expect("charm entry")
        .iter()
        .find(|entry| entry["kind"] == json!("Charm"))
        .expect("charm component");
    assert_eq!(charm["fields"]["power"], json!({"$int": 5}));
    assert_eq!(
        charm["fields"]["target"],
        json!({"$node": "Armature/Hips/Core/Spine/Head"})
    );

    // Unique-name fallback: the target's Charm node (different
    // path) took the source Charm's transform. (Compared with
    // tolerance; the value passes through JSON and the core's
    // f64 model unchanged, so this is belt-and-braces.)
    let charm_node = node_at(json, "Armature/Hips/Core/Spine/Head/Charm").expect("charm node");
    let translation: Vec<f64> = charm_node["translation"]
        .as_array()
        .expect("translation")
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    assert_eq!(translation.len(), 3);
    for (actual, expected) in translation.iter().zip([0.0, 0.3, 0.0]) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "translation {translation:?}"
        );
    }

    // Animations: the adapted Wave_ADT targets the Spine at its
    // new path's index; the target's own Idle survives,
    // remapped to the Hips' new index; no plain Wave remains.
    let animations = json["animations"].as_array().expect("animations");
    let names: Vec<&str> = animations
        .iter()
        .filter_map(|a| a.get("name"))
        .filter_map(Value::as_str)
        .collect();
    assert!(names.contains(&"Wave_ADT"), "animations: {names:?}");
    assert!(names.contains(&"Idle"), "animations: {names:?}");
    assert!(!names.contains(&"Wave"), "animations: {names:?}");
    let spine_index = node_index_of(json, "Armature/Hips/Core/Spine").expect("spine index");
    let wave = animations
        .iter()
        .find(|a| a["name"] == json!("Wave_ADT"))
        .expect("wave");
    assert_eq!(wave["channels"][0]["target"]["node"], json!(spine_index));
    let hips_index = node_index_of(json, "Armature/Hips").expect("hips index");
    let idle = animations
        .iter()
        .find(|a| a["name"] == json!("Idle"))
        .expect("idle");
    assert_eq!(idle["channels"][0]["target"]["node"], json!(hips_index));

    // VRM humanoid bones were index-remapped with the tree.
    assert_eq!(
        json["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"]["hips"]["node"],
        json!(hips_index)
    );
}

#[test]
fn humanoid_autofix_binds_through_the_crosswalk() {
    let source = source_glb();
    let target = target_glb();
    let result = autofix_humanoid(&source, &target);
    let placed: Vec<(&str, &str)> = result
        .mapping
        .iter()
        .map(|entry| (entry.human_name.as_str(), entry.bone_name.as_str()))
        .collect();
    assert!(placed.contains(&("hips", "Hips")), "placed: {placed:?}");
    assert!(placed.contains(&("spine", "Spine")), "placed: {placed:?}");
    assert!(placed.contains(&("head", "Head")), "placed: {placed:?}");
    // Chest exists in the source rig but nowhere in the target
    // skeleton, and the crosswalk finds no candidate: skipped
    // with a warning, per SPEC §10.
    assert_eq!(result.skipped, vec!["chest".to_string()]);
}

#[test]
fn matrix_form_nodes_import_as_trs() {
    // A node carrying a column-major matrix (translation
    // [1, 2, 3], uniform scale 2) imports decomposed.
    let matrix = json!([
        2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 1.0, 2.0, 3.0, 1.0
    ]);
    let source = glb(json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"name": "M", "nodes": [0]}],
        "nodes": [{"name": "Root", "matrix": matrix}]
    }));
    let pair = import_pair(&source, &source).expect("import");
    let root = &pair.source.nodes[0];
    assert_eq!(root.transform.position, [1.0, 2.0, 3.0]);
    assert_eq!(root.transform.scale, [2.0, 2.0, 2.0]);
}
