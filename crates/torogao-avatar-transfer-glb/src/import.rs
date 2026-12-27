//! GLB → core model: build the two `Scene`s and the shared
//! `AssetLibrary` from a pair of glTF documents, recording in
//! the [`GlbBinding`] every cross-reference the exporter needs
//! to write the target back.

use std::collections::HashMap;

use serde_json::Value;
use torogao_avatar_transfer::matching::{build_path_map, path_of};
use torogao_avatar_transfer::model::{
    Animator, AssetLibrary, Clip, Component, ComponentRef, Controller, ControllerKind,
    CurveBinding, GenericComponent, Layer, LocalTransform, MeshAsset, Motion, Node, RefValue,
    Scene, SkinnedMeshRenderer, State, StateMachine,
};
use torogao_vrm::glb::GlbFile;

use crate::{AdapterError, SOURCE_FBX_PATH, Side};

/// The extras key under which non-structural components ride.
pub(crate) const EXTRAS_KEY: &str = "torogao_avatar_transfer";

/// The namespace prefix of the binding's scalar encodings in
/// `RefValue::Asset` placeholders (see the crate docs, "Plain
/// field values"): `glb-field:int:…`, `glb-field:num:…`,
/// `glb-field:bool:…`, `glb-field:text:…`, `glb-field:refs:…`.
pub(crate) const FIELD_TAG: &str = "glb-field:";

/// The reserved `Generic` type name prefix for the companion
/// components that carry a structural kind's extras fields:
/// `torogao-avatar-transfer-glb:fields/<kind token>`.
pub(crate) const FIELDS_TYPE_PREFIX: &str = "torogao-avatar-transfer-glb:fields/";

/// The component type names the extras format treats as
/// structural (their bindings come from the glTF structure
/// itself; extras entries for them merge fields only).
pub(crate) const STRUCTURAL_TOKENS: [&str; 5] = [
    "SkinnedMeshRenderer",
    "MeshRenderer",
    "MeshFilter",
    "MeshCollider",
    "Animator",
];

/// Side tables binding core structures back to glTF
/// structures. Tables are keyed by node *path* where the
/// seat-era binding used core node ids (see the crate docs,
/// "Node identity across a transfer is the path").
#[derive(Debug)]
pub struct GlbBinding {
    /// Core mesh id → (owning file, glTF mesh index).
    pub(crate) mesh_home: Vec<(Side, usize)>,
    /// Material registry id → the material's name.
    pub(crate) material_names: Vec<String>,
    /// Material registry id → (file holding the JSON, glTF index).
    pub(crate) material_home: Vec<(Side, usize)>,
    /// Target avatar: node path → glTF node index.
    pub(crate) target_home: HashMap<String, usize>,
    /// Target avatar: node path → glTF skin index, for nodes
    /// whose skinned renderer came from that skin. (The skin
    /// index cannot ride in the model: the core's component
    /// copy preserves bindings wholesale, and the skin is a
    /// binding, not a value.)
    pub(crate) target_skins: HashMap<String, usize>,
    /// Target avatar: node path → morph weights, for mesh
    /// nodes *without* a skin. (The core carries weights only
    /// on skinned renderers; a plain renderer's weights are
    /// inert in the transfer and ride here for the round trip.)
    pub(crate) target_weights: HashMap<String, Vec<f64>>,
    /// Core clip id → (owning file, glTF animation index).
    pub(crate) clip_home: Vec<(Side, usize)>,
    /// The target was imported under a synthetic root.
    pub(crate) target_synthetic_root: bool,
}

/// A pair imported into the core model.
#[derive(Debug)]
pub struct ImportedPair {
    /// The source scene.
    pub source: Scene,
    /// The target scene (the transfer mutates this one).
    pub target: Scene,
    /// The shared asset library: both files' meshes, clips, and
    /// the two synthesized animation controllers.
    pub assets: AssetLibrary,
    /// Cross-reference side tables for the exporter.
    pub binding: GlbBinding,
}

/// Import a source/target GLB pair into the core model.
pub fn import_pair(source: &GlbFile, target: &GlbFile) -> Result<ImportedPair, AdapterError> {
    let mut binding = GlbBinding {
        mesh_home: Vec::new(),
        material_names: Vec::new(),
        material_home: Vec::new(),
        target_home: HashMap::new(),
        target_skins: HashMap::new(),
        target_weights: HashMap::new(),
        clip_home: Vec::new(),
        target_synthetic_root: false,
    };
    let mut assets = AssetLibrary::default();

    // Materials first: one name-keyed registry over both files,
    // so a material identity survives the move between files.
    let source_materials = register_materials(&source.json, Side::Source, &mut binding);
    let target_materials = register_materials(&target.json, Side::Target, &mut binding);

    let source_scene = import_scene(
        source,
        Side::Source,
        &source_materials,
        &mut assets,
        &mut binding,
    )?;
    let target_scene = import_scene(
        target,
        Side::Target,
        &target_materials,
        &mut assets,
        &mut binding,
    )?;

    Ok(ImportedPair {
        source: source_scene,
        target: target_scene,
        assets,
        binding,
    })
}

/// Register one file's materials in the shared registry;
/// returns the registry id per glTF material index. A name seen
/// before (in either file) reuses its id — materials are shared
/// by name across the pair.
fn register_materials(json: &Value, side: Side, binding: &mut GlbBinding) -> Vec<u32> {
    let mut ids = Vec::new();
    let materials = json.get("materials").and_then(Value::as_array);
    if let Some(materials) = materials {
        for (index, material) in materials.iter().enumerate() {
            // Unnamed materials get a file-unique key so they
            // never merge with anything.
            let name = match material.get("name").and_then(Value::as_str) {
                Some(name) => name.to_string(),
                None => format!("\u{0}unnamed-{:?}-{index}", side),
            };
            let id = match binding.material_names.iter().position(|n| *n == name) {
                Some(pos) => pos as u32,
                None => {
                    binding.material_names.push(name);
                    binding.material_home.push((side, index));
                    (binding.material_names.len() - 1) as u32
                }
            };
            ids.push(id);
        }
    }
    ids
}

/// Import one file's scene as a core scene.
fn import_scene(
    glb: &GlbFile,
    side: Side,
    material_ids: &[u32],
    assets: &mut AssetLibrary,
    binding: &mut GlbBinding,
) -> Result<Scene, AdapterError> {
    let json = &glb.json;
    let nodes_json = json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let scene_index = json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_index))
        .and_then(|scene| scene.get("nodes"))
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(Value::as_u64)
                .map(|n| n as usize)
                .collect()
        })
        .unwrap_or_default();
    if roots.is_empty() {
        return Err(AdapterError::MissingScene);
    }
    for &root in &roots {
        if root >= nodes_json.len() {
            return Err(AdapterError::IndexOutOfRange {
                array: "nodes",
                index: root,
            });
        }
    }

    let scene_name = json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_index))
        .and_then(|scene| scene.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("Avatar")
        .to_string();

    let synthetic = roots.len() > 1;
    if side == Side::Target {
        binding.target_synthetic_root = synthetic;
    }
    // `Scene::new` names the root node after the scene, which is
    // exactly the synthetic-root form; the single-root form
    // renames the root after the glTF root node below.
    let mut scene = Scene::new(&scene_name);

    // Pass 1: the node tree and transforms.
    let mut core_of: HashMap<usize, usize> = HashMap::new();
    if synthetic {
        for &root in &roots {
            build_node(&mut scene, &nodes_json, root, 0, &mut core_of)?;
        }
    } else {
        // The scene root adopts the node `Scene::new` made.
        let root_json = &nodes_json[roots[0]];
        scene.nodes[0].name = node_name(root_json, roots[0]);
        scene.nodes[0].transform = node_trs(root_json);
        core_of.insert(roots[0], 0);
        if let Some(children) = root_json.get("children").and_then(Value::as_array) {
            for child in children {
                let child_index = child.as_u64().unwrap_or(0) as usize;
                build_node(&mut scene, &nodes_json, child_index, 0, &mut core_of)?;
            }
        }
    }
    if side == Side::Target {
        for (&gltf_index, &core_id) in &core_of {
            binding
                .target_home
                .insert(path_of(&scene, core_id), gltf_index);
        }
    }

    // Pass 2: components (skins need the whole tree first), in
    // glTF node order so asset registration is deterministic.
    let mut gltf_order: Vec<usize> = core_of.keys().copied().collect();
    gltf_order.sort_unstable();
    for gltf_index in gltf_order {
        let core_id = core_of[&gltf_index];
        import_components(
            glb,
            &nodes_json,
            gltf_index,
            core_id,
            &mut scene,
            material_ids,
            &core_of,
            side,
            assets,
            binding,
        )?;
    }

    // Pass 3: animations as a flat controller on the root.
    import_animations(glb, &mut scene, &core_of, side, assets, binding)?;

    Ok(scene)
}

/// Create the core node for one glTF node under `parent_core`
/// and, recursively, its children.
fn build_node(
    scene: &mut Scene,
    nodes_json: &[Value],
    gltf_index: usize,
    parent_core: usize,
    core_of: &mut HashMap<usize, usize>,
) -> Result<(), AdapterError> {
    let node_json = nodes_json
        .get(gltf_index)
        .ok_or(AdapterError::IndexOutOfRange {
            array: "nodes",
            index: gltf_index,
        })?;
    let mut node = Node::new(&node_name(node_json, gltf_index));
    node.transform = node_trs(node_json);
    let core_id = scene.add_node(parent_core, node);
    core_of.insert(gltf_index, core_id);

    if let Some(children) = node_json.get("children").and_then(Value::as_array) {
        for child in children {
            let child_index = child.as_u64().unwrap_or(0) as usize;
            build_node(scene, nodes_json, child_index, core_id, core_of)?;
        }
    }
    Ok(())
}

/// A node's display name; glTF names are optional, so unnamed
/// nodes take a stable index-based name (paths must be built
/// from *something*, and the exporter writes the name back).
fn node_name(node_json: &Value, index: usize) -> String {
    node_json
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("node{index}"))
}

/// Local TRS of a glTF node, decomposing the matrix form when
/// that is what the node carries.
fn node_trs(node_json: &Value) -> LocalTransform {
    if let Some(matrix) = node_json.get("matrix").and_then(Value::as_array) {
        let m: Vec<f64> = matrix.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect();
        if m.len() == 16 {
            return decompose_matrix(&m);
        }
    }
    let vec3 = |key: &str, default: [f64; 3]| -> [f64; 3] {
        match node_json.get(key).and_then(Value::as_array) {
            Some(values) if values.len() == 3 => [
                values[0].as_f64().unwrap_or(0.0),
                values[1].as_f64().unwrap_or(0.0),
                values[2].as_f64().unwrap_or(0.0),
            ],
            _ => default,
        }
    };
    let rotation = match node_json.get("rotation").and_then(Value::as_array) {
        Some(values) if values.len() == 4 => [
            values[0].as_f64().unwrap_or(0.0),
            values[1].as_f64().unwrap_or(0.0),
            values[2].as_f64().unwrap_or(0.0),
            values[3].as_f64().unwrap_or(1.0),
        ],
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    LocalTransform {
        position: vec3("translation", [0.0; 3]),
        rotation_xyzw: rotation,
        scale: vec3("scale", [1.0; 3]),
    }
}

/// Decompose a column-major glTF matrix into TRS. Assumes no
/// shear (glTF's own decomposition rule for node matrices).
fn decompose_matrix(m: &[f64]) -> LocalTransform {
    let translation = [m[12], m[13], m[14]];
    let columns = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
    let mut scale = [0.0f64; 3];
    let mut basis = [[0.0f64; 3]; 3];
    for (i, column) in columns.iter().enumerate() {
        let len = (column[0] * column[0] + column[1] * column[1] + column[2] * column[2]).sqrt();
        scale[i] = if len > 0.0 { len } else { 1.0 };
        for (j, value) in column.iter().enumerate() {
            basis[j][i] = value / scale[i];
        }
    }
    // Rotation matrix (rows) → quaternion, trace method.
    let (r00, r01, r02) = (basis[0][0], basis[0][1], basis[0][2]);
    let (r10, r11, r12) = (basis[1][0], basis[1][1], basis[1][2]);
    let (r20, r21, r22) = (basis[2][0], basis[2][1], basis[2][2]);
    let trace = r00 + r11 + r22;
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        ((r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s, 0.25 * s)
    } else if r00 > r11 && r00 > r22 {
        let s = (1.0 + r00 - r11 - r22).sqrt() * 2.0;
        (0.25 * s, (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s)
    } else if r11 > r22 {
        let s = (1.0 + r11 - r00 - r22).sqrt() * 2.0;
        ((r01 + r10) / s, 0.25 * s, (r12 + r21) / s, (r02 - r20) / s)
    } else {
        let s = (1.0 + r22 - r00 - r11).sqrt() * 2.0;
        ((r02 + r20) / s, (r12 + r21) / s, 0.25 * s, (r10 - r01) / s)
    };
    LocalTransform {
        position: translation,
        rotation_xyzw: [x, y, z, w],
        scale,
    }
}

/// Build the components of one node: structural components from
/// mesh/skin, then extras-carried components.
#[allow(clippy::too_many_arguments)]
fn import_components(
    glb: &GlbFile,
    nodes_json: &[Value],
    gltf_index: usize,
    core_id: usize,
    scene: &mut Scene,
    material_ids: &[u32],
    core_of: &HashMap<usize, usize>,
    side: Side,
    assets: &mut AssetLibrary,
    binding: &mut GlbBinding,
) -> Result<(), AdapterError> {
    let node_json = &nodes_json[gltf_index];
    let json = &glb.json;

    if let Some(mesh_index) = node_json.get("mesh").and_then(Value::as_u64) {
        let mesh_index = mesh_index as usize;
        let mesh_id = register_mesh(json, mesh_index, side, assets, binding)?;
        scene.nodes[core_id].components.push(Component::MeshFilter {
            mesh: Some(mesh_id),
        });

        let skin_index = node_json
            .get("skin")
            .and_then(Value::as_u64)
            .map(|s| s as usize);
        let materials = mesh_materials(json, mesh_index, material_ids, binding)?;
        let weights = node_weights(json, node_json, mesh_index);
        match skin_index {
            Some(skin_index) => {
                let skins = json.get("skins").and_then(Value::as_array);
                let skin = skins.and_then(|skins| skins.get(skin_index)).ok_or(
                    AdapterError::IndexOutOfRange {
                        array: "skins",
                        index: skin_index,
                    },
                )?;
                let joints: Vec<usize> = skin
                    .get("joints")
                    .and_then(Value::as_array)
                    .map(|joints| {
                        joints
                            .iter()
                            .filter_map(Value::as_u64)
                            .map(|j| j as usize)
                            .collect()
                    })
                    .unwrap_or_default();
                // A joint outside the imported tree stays as an
                // unbound entry: the core's bone lists carry
                // `Option` slots for exactly this.
                let bones: Vec<Option<usize>> = joints
                    .iter()
                    .map(|joint| core_of.get(joint).copied())
                    .collect();
                let root_bone = match skin.get("skeleton").and_then(Value::as_u64) {
                    Some(skeleton) => core_of.get(&(skeleton as usize)).copied(),
                    None => topmost_joint(scene, &bones),
                };
                scene.nodes[core_id]
                    .components
                    .push(Component::SkinnedMeshRenderer(SkinnedMeshRenderer {
                        mesh: Some(mesh_id),
                        root_bone,
                        bones,
                        blendshape_weights: weights,
                        materials,
                        enabled: true,
                    }));
                if side == Side::Target {
                    binding
                        .target_skins
                        .insert(path_of(scene, core_id), skin_index);
                }
            }
            None => {
                scene.nodes[core_id]
                    .components
                    .push(Component::MeshRenderer {
                        materials,
                        enabled: true,
                    });
                if side == Side::Target && !weights.is_empty() {
                    binding
                        .target_weights
                        .insert(path_of(scene, core_id), weights);
                }
            }
        }
    }

    import_extras_components(node_json, core_id, scene)?;
    Ok(())
}

/// The topmost joint in the scene tree: the joint no other
/// joint is an ancestor of, used as root bone when a skin
/// declares no `skeleton`.
fn topmost_joint(scene: &Scene, bones: &[Option<usize>]) -> Option<usize> {
    let bound: Vec<usize> = bones.iter().flatten().copied().collect();
    bound.iter().copied().find(|&bone| {
        !bound
            .iter()
            .any(|&other| other != bone && is_ancestor(scene, other, bone))
    })
}

fn is_ancestor(scene: &Scene, ancestor: usize, mut node: usize) -> bool {
    while let Some(parent) = scene.nodes[node].parent {
        if parent == ancestor {
            return true;
        }
        node = parent;
    }
    false
}

/// Register one glTF mesh in the shared asset library (once
/// per file+index) and return its core mesh id.
fn register_mesh(
    json: &Value,
    mesh_index: usize,
    side: Side,
    assets: &mut AssetLibrary,
    binding: &mut GlbBinding,
) -> Result<usize, AdapterError> {
    if let Some((pos, _)) = binding
        .mesh_home
        .iter()
        .enumerate()
        .find(|(_, (home_side, home_index))| *home_side == side && *home_index == mesh_index)
    {
        return Ok(pos);
    }
    let meshes = json.get("meshes").and_then(Value::as_array);
    let mesh_json =
        meshes
            .and_then(|meshes| meshes.get(mesh_index))
            .ok_or(AdapterError::IndexOutOfRange {
                array: "meshes",
                index: mesh_index,
            })?;
    let name = mesh_json
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("mesh{mesh_index}"));
    let target_count = mesh_json
        .get("primitives")
        .and_then(Value::as_array)
        .and_then(|primitives| primitives.first())
        .and_then(|primitive| primitive.get("targets"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let blendshape_names: Vec<String> = match mesh_json
        .get("extras")
        .and_then(|extras| extras.get("targetNames"))
        .and_then(Value::as_array)
    {
        Some(names) => names
            .iter()
            .map(|name| name.as_str().unwrap_or_default().to_string())
            .collect(),
        None => (0..target_count).map(|i| format!("target{i}")).collect(),
    };
    let id = assets.meshes.len();
    assets.meshes.push(MeshAsset {
        name,
        blendshape_names,
        // The binding's mesh-origin rule (crate docs): a mesh
        // from the source file is the source base's own asset.
        fbx_path: match side {
            Side::Source => Some(SOURCE_FBX_PATH.to_string()),
            Side::Target => None,
        },
    });
    binding.mesh_home.push((side, mesh_index));
    Ok(id)
}

/// The renderer's material list: the mesh primitives' material
/// indices, resolved to the shared registry's *names* (the
/// core's material form), in primitive order.
fn mesh_materials(
    json: &Value,
    mesh_index: usize,
    material_ids: &[u32],
    binding: &GlbBinding,
) -> Result<Vec<String>, AdapterError> {
    let meshes = json.get("meshes").and_then(Value::as_array);
    let mesh_json =
        meshes
            .and_then(|meshes| meshes.get(mesh_index))
            .ok_or(AdapterError::IndexOutOfRange {
                array: "meshes",
                index: mesh_index,
            })?;
    let mut materials = Vec::new();
    if let Some(primitives) = mesh_json.get("primitives").and_then(Value::as_array) {
        for primitive in primitives {
            if let Some(material) = primitive.get("material").and_then(Value::as_u64) {
                let material = material as usize;
                let id = material_ids
                    .get(material)
                    .ok_or(AdapterError::IndexOutOfRange {
                        array: "materials",
                        index: material,
                    })?;
                materials.push(binding.material_names[*id as usize].clone());
            }
        }
    }
    Ok(materials)
}

/// A node's morph weights: its own `weights` when present, else
/// the mesh's default weights, else zeros.
fn node_weights(json: &Value, node_json: &Value, mesh_index: usize) -> Vec<f64> {
    let read = |value: &Value| -> Vec<f64> {
        value
            .as_array()
            .map(|values| values.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
            .unwrap_or_default()
    };
    if let Some(weights) = node_json.get("weights") {
        return read(weights);
    }
    json.get("meshes")
        .and_then(Value::as_array)
        .and_then(|meshes| meshes.get(mesh_index))
        .and_then(|mesh| mesh.get("weights"))
        .map(read)
        .unwrap_or_default()
}

/// Extras-carried components. `Generic` entries become generic
/// components; entries naming a structural kind merge their
/// fields into a companion generic (see the crate docs,
/// "Structural extras fields") when the node actually carries
/// that structural component; entries flagged `missing` are
/// not imported (see the crate docs, "Missing components").
fn import_extras_components(
    node_json: &Value,
    core_id: usize,
    scene: &mut Scene,
) -> Result<(), AdapterError> {
    let entries = node_json
        .get("extras")
        .and_then(|extras| extras.get(EXTRAS_KEY))
        .and_then(|ours| ours.get("components"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if entries.is_empty() {
        return Ok(());
    }
    // Reference paths resolve against the finished tree.
    let path_index = build_path_map(scene);
    for entry in &entries {
        if entry.get("missing").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let kind_token = entry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let occurrence = entry.get("occurrence").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut fields: Vec<(String, RefValue)> = Vec::new();
        if let Some(field_map) = entry.get("fields").and_then(Value::as_object) {
            for (name, value) in field_map {
                fields.push((name.clone(), decode_field(value, &path_index)?));
            }
        }
        if STRUCTURAL_TOKENS.contains(&kind_token) {
            merge_structural_fields(scene, core_id, kind_token, occurrence, fields);
        } else {
            scene.nodes[core_id]
                .components
                .push(Component::Generic(GenericComponent {
                    type_name: kind_token.to_string(),
                    fields,
                }));
        }
    }
    Ok(())
}

/// Merge one structural extras entry's fields into the
/// companion generic for (kind, occurrence) — created on
/// demand — when the node carries that structural component.
/// When it does not, the fields have no home and are dropped,
/// exactly as the seat-era merge into a nonexistent component
/// dropped them.
fn merge_structural_fields(
    scene: &mut Scene,
    core_id: usize,
    kind_token: &str,
    occurrence: usize,
    fields: Vec<(String, RefValue)>,
) {
    let node = &mut scene.nodes[core_id];
    let partner_exists = node
        .components
        .iter()
        .filter(|component| component.type_name() == kind_token)
        .nth(occurrence)
        .is_some();
    if !partner_exists {
        return;
    }
    let type_name = fields_type_name(kind_token);
    // Companions of this type name, in order, parallel the
    // structural components of the kind; pad to the occurrence.
    loop {
        let companions = node
            .components
            .iter()
            .filter(|component| matches!(component, Component::Generic(generic) if generic.type_name == type_name))
            .count();
        if companions > occurrence {
            break;
        }
        node.components.push(Component::Generic(GenericComponent {
            type_name: type_name.clone(),
            fields: Vec::new(),
        }));
    }
    let mut seen = 0usize;
    for component in node.components.iter_mut() {
        if let Component::Generic(generic) = component {
            if generic.type_name == type_name {
                if seen == occurrence {
                    generic.fields.extend(fields);
                    return;
                }
                seen += 1;
            }
        }
    }
}

/// The reserved companion type name for a structural kind token.
pub(crate) fn fields_type_name(kind_token: &str) -> String {
    format!("{FIELDS_TYPE_PREFIX}{kind_token}")
}

/// The structural kind token a companion type name belongs to,
/// if it is one.
pub(crate) fn fields_kind_of(type_name: &str) -> Option<&str> {
    type_name.strip_prefix(FIELDS_TYPE_PREFIX)
}

/// Decode one extras field value. References ride in
/// single-key objects (`$node`, `$component`, `$asset`,
/// `$int`, `$refs`); plain JSON scalars are plain values.
/// Plain values and `$int`/`$refs` have no core field form, so
/// they are encoded as tagged `RefValue::Asset` placeholders
/// (see the crate docs, "Plain field values").
pub(crate) fn decode_field(
    value: &Value,
    path_index: &std::collections::BTreeMap<String, usize>,
) -> Result<RefValue, AdapterError> {
    match value {
        Value::Bool(b) => Ok(RefValue::Asset(format!("{FIELD_TAG}bool:{b}"))),
        Value::Number(n) => Ok(RefValue::Asset(format!(
            "{FIELD_TAG}num:{}",
            n.as_f64().unwrap_or(0.0)
        ))),
        Value::String(s) => Ok(RefValue::Asset(format!("{FIELD_TAG}text:{s}"))),
        Value::Object(map) if map.len() == 1 => {
            let (key, inner) = map.iter().next().expect("one entry");
            match key.as_str() {
                "$int" => Ok(RefValue::Asset(format!(
                    "{FIELD_TAG}int:{}",
                    inner.as_i64().unwrap_or(0)
                ))),
                "$asset" => Ok(match inner {
                    Value::String(s) => RefValue::Asset(s.clone()),
                    other => {
                        RefValue::Asset(other.as_u64().map(|n| n.to_string()).unwrap_or_default())
                    }
                }),
                "$node" => {
                    let path = inner.as_str().unwrap_or_default();
                    let id = path_index.get(path).ok_or(AdapterError::UnresolvableRef {
                        path: path.to_string(),
                    })?;
                    Ok(RefValue::Node(*id))
                }
                "$component" => {
                    let parts = inner.as_array().cloned().unwrap_or_default();
                    let path = parts.first().and_then(Value::as_str).unwrap_or_default();
                    let node = path_index.get(path).ok_or(AdapterError::UnresolvableRef {
                        path: path.to_string(),
                    })?;
                    Ok(RefValue::Component(ComponentRef {
                        node: *node,
                        type_name: parts
                            .get(1)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        ordinal: parts.get(2).and_then(Value::as_u64).unwrap_or(0) as usize,
                    }))
                }
                // Carried opaquely: the raw JSON array rides in
                // the placeholder, uninterpreted (crate docs).
                "$refs" => Ok(RefValue::Asset(format!("{FIELD_TAG}refs:{inner}"))),
                _ => Ok(RefValue::Asset(format!("{FIELD_TAG}text:{value}"))),
            }
        }
        _ => Ok(RefValue::Asset(format!("{FIELD_TAG}text:{value}"))),
    }
}

/// Present a file's animations as one flat controller on the
/// root: one layer, one state machine, one state per animation.
fn import_animations(
    glb: &GlbFile,
    scene: &mut Scene,
    core_of: &HashMap<usize, usize>,
    side: Side,
    assets: &mut AssetLibrary,
    binding: &mut GlbBinding,
) -> Result<(), AdapterError> {
    let animations = glb
        .json
        .get("animations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if animations.is_empty() {
        return Ok(());
    }
    let mut states = Vec::new();
    for (anim_index, animation) in animations.iter().enumerate() {
        let name = animation
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("anim{anim_index}"));
        let mut clip = Clip {
            name: name.clone(),
            bindings: Vec::new(),
        };
        if let Some(channels) = animation.get("channels").and_then(Value::as_array) {
            for channel in channels {
                let target = channel.get("target");
                let node_index = target
                    .and_then(|target| target.get("node"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let core_id = core_of
                    .get(&node_index)
                    .ok_or(AdapterError::IndexOutOfRange {
                        array: "nodes",
                        index: node_index,
                    })?;
                let property = target
                    .and_then(|target| target.get("path"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                clip.bindings.push(CurveBinding {
                    path: path_of(scene, *core_id),
                    property_name: property,
                    is_object_reference: false,
                    payload: String::new(),
                });
            }
        }
        let clip_id = assets.clips.len();
        assets.clips.push(clip);
        binding.clip_home.push((side, anim_index));
        debug_assert_eq!(binding.clip_home.len() - 1, clip_id);
        states.push(State {
            name,
            motion: Some(Motion::Clip(clip_id)),
        });
    }
    // The core's `Layer` carries a name where the seat-era
    // model had none; the binding's flat controller has nothing
    // to name its single layer, so the name is empty.
    let controller = Controller {
        name: "AvatarController".to_string(),
        kind: ControllerKind::Base {
            layers: vec![Layer {
                name: String::new(),
                state_machine: StateMachine {
                    states,
                    children: Vec::new(),
                },
            }],
        },
    };
    let controller_id = assets.controllers.len();
    assets.controllers.push(controller);
    scene.nodes[0]
        .components
        .push(Component::Animator(Animator {
            avatar: None,
            controller: Some(controller_id),
            apply_root_motion: false,
        }));
    Ok(())
}
