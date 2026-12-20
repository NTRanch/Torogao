//! GLB → core model: build the two `Avatar`s and the shared
//! `Assets` table from a pair of glTF documents, recording in
//! the [`GlbBinding`] every cross-reference the exporter needs to
//! write the target back.

use std::collections::HashMap;

use crate::{
    Assets, Avatar, Clip, ClipBinding, CompKind, Component, Controller, FieldValue, Layer, Mesh,
    MeshOrigin, Motion, Node, Ref, State, StateMachine,
};
use serde_json::Value;

use crate::{AdapterError, Side};
use torogao_vrm::glb::GlbFile;

/// The extras key under which non-structural components ride.
pub(crate) const EXTRAS_KEY: &str = "torogao_avatar_transfer";

/// Side tables binding core ids back to glTF structures.
#[derive(Debug)]
pub struct GlbBinding {
    /// Core mesh id → (owning file, glTF mesh index).
    pub(crate) mesh_home: Vec<(Side, usize)>,
    /// Material registry id → the material's name.
    pub(crate) material_names: Vec<String>,
    /// Material registry id → (file holding the JSON, glTF index).
    pub(crate) material_home: Vec<(Side, usize)>,
    /// Source avatar: core node id → glTF node index.
    pub(crate) source_nodes: HashMap<usize, usize>,
    /// Target avatar: core node id → glTF node index.
    pub(crate) target_nodes: HashMap<usize, usize>,
    /// Target avatar: core node id → glTF skin index, for nodes
    /// whose skinned renderer came from that skin. (The skin
    /// index cannot ride in component fields: SPEC §6 pair copy
    /// replaces fields wholesale, and the skin is a binding, not
    /// a value.)
    pub(crate) target_skins: HashMap<usize, usize>,
    /// Core clip id → (owning file, glTF animation index).
    pub(crate) clip_home: Vec<(Side, usize)>,
    /// The target was imported under a synthetic root.
    pub(crate) target_synthetic_root: bool,
}

/// A pair imported into the core model.
#[derive(Debug)]
pub struct ImportedPair {
    /// The source avatar.
    pub source: Avatar,
    /// The target avatar (the transfer mutates this one).
    pub target: Avatar,
    /// The shared asset table: both files' meshes, clips, and
    /// the two synthesized animation controllers.
    pub assets: Assets,
    /// Cross-reference side tables for the exporter.
    pub binding: GlbBinding,
}

/// Import a source/target GLB pair into the core model.
pub fn import_pair(source: &GlbFile, target: &GlbFile) -> Result<ImportedPair, AdapterError> {
    let mut binding = GlbBinding {
        mesh_home: Vec::new(),
        material_names: Vec::new(),
        material_home: Vec::new(),
        source_nodes: HashMap::new(),
        target_nodes: HashMap::new(),
        target_skins: HashMap::new(),
        clip_home: Vec::new(),
        target_synthetic_root: false,
    };
    let mut assets = Assets::new();

    // Materials first: one name-keyed registry over both files,
    // so a material identity survives the move between files.
    let source_materials = register_materials(&source.json, Side::Source, &mut binding);
    let target_materials = register_materials(&target.json, Side::Target, &mut binding);

    let source_avatar = import_avatar(
        source,
        Side::Source,
        &source_materials,
        &mut assets,
        &mut binding,
    )?;
    let target_avatar = import_avatar(
        target,
        Side::Target,
        &target_materials,
        &mut assets,
        &mut binding,
    )?;

    Ok(ImportedPair {
        source: source_avatar,
        target: target_avatar,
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

/// Import one file's scene as an avatar.
fn import_avatar(
    glb: &GlbFile,
    side: Side,
    material_ids: &[u32],
    assets: &mut Assets,
    binding: &mut GlbBinding,
) -> Result<Avatar, AdapterError> {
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

    let avatar_name = json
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
    let root_name = if synthetic {
        avatar_name.clone()
    } else {
        node_name(&nodes_json[roots[0]], roots[0])
    };
    let mut avatar = Avatar::new(&avatar_name, &root_name);

    // Pass 1: the node tree and transforms.
    let mut core_of: HashMap<usize, usize> = HashMap::new();
    let root_id = avatar.root;
    if synthetic {
        for &root in &roots {
            build_node(&mut avatar, &nodes_json, root, root_id, &mut core_of)?;
        }
    } else {
        // The scene root adopts the node Avatar::new made.
        let root_json = &nodes_json[roots[0]];
        let (position, rotation, scale) = node_trs(root_json);
        let root = avatar.node_mut(avatar.root);
        root.position = position;
        root.rotation = rotation;
        root.scale = scale;
        core_of.insert(roots[0], avatar.root);
        if let Some(children) = root_json.get("children").and_then(Value::as_array) {
            for child in children {
                let child_index = child.as_u64().unwrap_or(0) as usize;
                build_node(&mut avatar, &nodes_json, child_index, root_id, &mut core_of)?;
            }
        }
    }
    // The GlbBinding tables are core id → glTF index; core_of is
    // the other way round, so invert on the way in.
    let by_core: HashMap<usize, usize> = core_of
        .iter()
        .map(|(&gltf_index, &core_id)| (core_id, gltf_index))
        .collect();
    match side {
        Side::Source => binding.source_nodes = by_core,
        Side::Target => binding.target_nodes = by_core,
    }

    // Pass 2: components (skins need the whole tree first).
    for (&gltf_index, &core_id) in &core_of {
        import_components(
            glb,
            &nodes_json,
            gltf_index,
            core_id,
            &mut avatar,
            material_ids,
            &core_of,
            side,
            assets,
            binding,
        )?;
    }

    // Pass 3: animations as a flat controller on the root.
    import_animations(glb, &mut avatar, &core_of, side, assets, binding)?;

    Ok(avatar)
}

/// Create the core node for one glTF node under `parent_core`
/// and, recursively, its children.
fn build_node(
    avatar: &mut Avatar,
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
    let (position, rotation, scale) = node_trs(node_json);
    node.position = position;
    node.rotation = rotation;
    node.scale = scale;
    let core_id = avatar.add_node(parent_core, node);
    core_of.insert(gltf_index, core_id);

    if let Some(children) = node_json.get("children").and_then(Value::as_array) {
        for child in children {
            let child_index = child.as_u64().unwrap_or(0) as usize;
            build_node(avatar, nodes_json, child_index, core_id, core_of)?;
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
fn node_trs(node_json: &Value) -> ([f32; 3], [f32; 4], [f32; 3]) {
    if let Some(matrix) = node_json.get("matrix").and_then(Value::as_array) {
        let m: Vec<f32> = matrix
            .iter()
            .map(|v| v.as_f64().unwrap_or(0.0) as f32)
            .collect();
        if m.len() == 16 {
            return decompose_matrix(&m);
        }
    }
    let vec3 = |key: &str, default: [f32; 3]| -> [f32; 3] {
        match node_json.get(key).and_then(Value::as_array) {
            Some(values) if values.len() == 3 => [
                values[0].as_f64().unwrap_or(0.0) as f32,
                values[1].as_f64().unwrap_or(0.0) as f32,
                values[2].as_f64().unwrap_or(0.0) as f32,
            ],
            _ => default,
        }
    };
    let rotation = match node_json.get("rotation").and_then(Value::as_array) {
        Some(values) if values.len() == 4 => [
            values[0].as_f64().unwrap_or(0.0) as f32,
            values[1].as_f64().unwrap_or(0.0) as f32,
            values[2].as_f64().unwrap_or(0.0) as f32,
            values[3].as_f64().unwrap_or(1.0) as f32,
        ],
        _ => [0.0, 0.0, 0.0, 1.0],
    };
    (
        vec3("translation", [0.0; 3]),
        rotation,
        vec3("scale", [1.0; 3]),
    )
}

/// Decompose a column-major glTF matrix into TRS. Assumes no
/// shear (glTF's own decomposition rule for node matrices).
fn decompose_matrix(m: &[f32]) -> ([f32; 3], [f32; 4], [f32; 3]) {
    let translation = [m[12], m[13], m[14]];
    let columns = [[m[0], m[1], m[2]], [m[4], m[5], m[6]], [m[8], m[9], m[10]]];
    let mut scale = [0.0f32; 3];
    let mut basis = [[0.0f32; 3]; 3];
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
    (translation, [x, y, z, w], scale)
}

/// Build the components of one node: structural components from
/// mesh/skin, then extras-carried components.
#[allow(clippy::too_many_arguments)]
fn import_components(
    glb: &GlbFile,
    nodes_json: &[Value],
    gltf_index: usize,
    core_id: usize,
    avatar: &mut Avatar,
    material_ids: &[u32],
    core_of: &HashMap<usize, usize>,
    side: Side,
    assets: &mut Assets,
    binding: &mut GlbBinding,
) -> Result<(), AdapterError> {
    let node_json = &nodes_json[gltf_index];
    let json = &glb.json;

    if let Some(mesh_index) = node_json.get("mesh").and_then(Value::as_u64) {
        let mesh_index = mesh_index as usize;
        let mesh_id = register_mesh(json, mesh_index, side, assets, binding)?;
        let mut filter = Component::new(CompKind::MeshFilter);
        filter.mesh = Some(mesh_id);
        avatar.node_mut(core_id).components.push(filter);

        let skin_index = node_json
            .get("skin")
            .and_then(Value::as_u64)
            .map(|s| s as usize);
        let kind = if skin_index.is_some() {
            CompKind::SkinnedMeshRenderer
        } else {
            CompKind::MeshRenderer
        };
        let mut renderer = Component::new(kind);
        renderer.mesh = Some(mesh_id);
        renderer.materials = mesh_materials(json, mesh_index, material_ids)?;
        renderer.blend_weights = node_weights(json, node_json, mesh_index);
        if let Some(skin_index) = skin_index {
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
            renderer.bones = joints
                .iter()
                .filter_map(|joint| core_of.get(joint).copied())
                .collect();
            renderer.root_bone = match skin.get("skeleton").and_then(Value::as_u64) {
                Some(skeleton) => core_of.get(&(skeleton as usize)).copied(),
                None => topmost_joint(avatar, &renderer.bones),
            };
            if side == Side::Target {
                binding.target_skins.insert(core_id, skin_index);
            }
        }
        avatar.node_mut(core_id).components.push(renderer);
    }

    import_extras_components(node_json, core_id, avatar)?;
    Ok(())
}

/// The topmost joint in the avatar tree: the joint no other
/// joint is an ancestor of, used as root bone when a skin
/// declares no `skeleton`.
fn topmost_joint(avatar: &Avatar, bones: &[usize]) -> Option<usize> {
    bones.iter().copied().find(|&bone| {
        !bones
            .iter()
            .any(|&other| other != bone && is_ancestor(avatar, other, bone))
    })
}

fn is_ancestor(avatar: &Avatar, ancestor: usize, mut node: usize) -> bool {
    while let Some(parent) = avatar.node(node).parent {
        if parent == ancestor {
            return true;
        }
        node = parent;
    }
    false
}

/// Register one glTF mesh in the shared asset table (once per
/// file+index) and return its core mesh id.
fn register_mesh(
    json: &Value,
    mesh_index: usize,
    side: Side,
    assets: &mut Assets,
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
    let blendshapes: Vec<String> = match mesh_json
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
    let blend_refs: Vec<&str> = blendshapes.iter().map(String::as_str).collect();
    let id = assets.add_mesh(Mesh::new(&name, MeshOrigin::SourceBase, &blend_refs));
    binding.mesh_home.push((side, mesh_index));
    Ok(id)
}

/// The renderer's material list: the mesh primitives' material
/// indices, as shared registry ids, in primitive order.
fn mesh_materials(
    json: &Value,
    mesh_index: usize,
    material_ids: &[u32],
) -> Result<Vec<u32>, AdapterError> {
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
                materials.push(*id);
            }
        }
    }
    Ok(materials)
}

/// A node's morph weights: its own `weights` when present, else
/// the mesh's default weights, else zeros.
fn node_weights(json: &Value, node_json: &Value, mesh_index: usize) -> Vec<f32> {
    let read = |value: &Value| -> Vec<f32> {
        value
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .map(|v| v.as_f64().unwrap_or(0.0) as f32)
                    .collect()
            })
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

/// Extras-carried components: `Generic` components are created;
/// entries naming a structural kind merge their fields into the
/// existing component of that kind and occurrence (their
/// bindings already came from the structural pass).
fn import_extras_components(
    node_json: &Value,
    core_id: usize,
    avatar: &mut Avatar,
) -> Result<(), AdapterError> {
    let entries = node_json
        .get("extras")
        .and_then(|extras| extras.get(EXTRAS_KEY))
        .and_then(|ours| ours.get("components"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // Paths resolve against the finished tree.
    let (_, path_index) = avatar.path_map();
    for entry in &entries {
        let kind_token = entry
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let kind = kind_from_token(kind_token);
        let occurrence = entry.get("occurrence").and_then(Value::as_u64).unwrap_or(0) as usize;
        let mut fields = Vec::new();
        if let Some(field_map) = entry.get("fields").and_then(Value::as_object) {
            for (name, value) in field_map {
                fields.push((name.clone(), decode_field(value, avatar, &path_index)?));
            }
        }
        let missing = entry
            .get("missing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if kind.is_geometry() || kind == CompKind::Animator {
            // Structural: merge fields into the existing pair.
            let node = avatar.node_mut(core_id);
            let mut seen = 0usize;
            for component in node.components.iter_mut() {
                if component.kind == kind {
                    if seen == occurrence {
                        component.fields.extend(fields);
                        component.missing = missing;
                        break;
                    }
                    seen += 1;
                }
            }
        } else {
            let mut component = Component::new(kind);
            component.fields = fields;
            component.missing = missing;
            avatar.node_mut(core_id).components.push(component);
        }
    }
    Ok(())
}

/// The component kind for an extras kind token.
pub(crate) fn kind_from_token(token: &str) -> CompKind {
    match token {
        "SkinnedMeshRenderer" => CompKind::SkinnedMeshRenderer,
        "MeshRenderer" => CompKind::MeshRenderer,
        "MeshFilter" => CompKind::MeshFilter,
        "MeshCollider" => CompKind::MeshCollider,
        "Animator" => CompKind::Animator,
        other => CompKind::Generic(other.to_string()),
    }
}

/// The extras kind token for a component kind.
pub(crate) fn kind_token(kind: &CompKind) -> String {
    match kind {
        CompKind::SkinnedMeshRenderer => "SkinnedMeshRenderer".to_string(),
        CompKind::MeshRenderer => "MeshRenderer".to_string(),
        CompKind::MeshFilter => "MeshFilter".to_string(),
        CompKind::MeshCollider => "MeshCollider".to_string(),
        CompKind::Animator => "Animator".to_string(),
        CompKind::Generic(name) => name.clone(),
    }
}

/// Decode one extras field value. Plain JSON scalars are plain
/// values; references ride in single-key objects (`$node`,
/// `$component`, `$asset`, `$int`, `$refs`).
pub(crate) fn decode_field(
    value: &Value,
    avatar: &Avatar,
    path_index: &HashMap<String, usize>,
) -> Result<FieldValue, AdapterError> {
    match value {
        Value::Bool(b) => Ok(FieldValue::Bool(*b)),
        Value::Number(n) => Ok(FieldValue::Float(n.as_f64().unwrap_or(0.0) as f32)),
        Value::String(s) => Ok(FieldValue::Text(s.clone())),
        Value::Object(map) if map.len() == 1 => {
            let (key, inner) = map.iter().next().expect("one entry");
            match key.as_str() {
                "$int" => Ok(FieldValue::Int(inner.as_i64().unwrap_or(0))),
                "$asset" => Ok(FieldValue::Ref(Ref::Asset(
                    inner.as_u64().unwrap_or(0) as u32
                ))),
                "$node" => {
                    let path = inner.as_str().unwrap_or_default();
                    let id = path_index.get(path).ok_or(AdapterError::UnresolvableRef {
                        path: path.to_string(),
                    })?;
                    Ok(FieldValue::Ref(Ref::Node(*id)))
                }
                "$component" => {
                    let parts = inner.as_array().cloned().unwrap_or_default();
                    let path = parts.first().and_then(Value::as_str).unwrap_or_default();
                    let node = path_index.get(path).ok_or(AdapterError::UnresolvableRef {
                        path: path.to_string(),
                    })?;
                    let kind =
                        kind_from_token(parts.get(1).and_then(Value::as_str).unwrap_or_default());
                    let occurrence = parts.get(2).and_then(Value::as_u64).unwrap_or(0) as usize;
                    let index = nth_component_index(avatar.node(*node), &kind, occurrence).ok_or(
                        AdapterError::UnresolvableRef {
                            path: path.to_string(),
                        },
                    )?;
                    Ok(FieldValue::Ref(Ref::Component { node: *node, index }))
                }
                "$refs" => {
                    let mut refs = Vec::new();
                    if let Some(items) = inner.as_array() {
                        for item in items {
                            match decode_field(item, avatar, path_index)? {
                                FieldValue::Ref(r) => refs.push(r),
                                _ => {
                                    return Err(AdapterError::UnresolvableRef {
                                        path: String::new(),
                                    });
                                }
                            }
                        }
                    }
                    Ok(FieldValue::RefList(refs))
                }
                _ => Ok(FieldValue::Text(value.to_string())),
            }
        }
        _ => Ok(FieldValue::Text(value.to_string())),
    }
}

/// Index into a node's component list of the n-th component of
/// a kind.
pub(crate) fn nth_component_index(
    node: &Node,
    kind: &CompKind,
    occurrence: usize,
) -> Option<usize> {
    node.components
        .iter()
        .enumerate()
        .filter(|(_, component)| component.kind == *kind)
        .nth(occurrence)
        .map(|(index, _)| index)
}

/// Present a file's animations as one flat controller on the
/// root: one layer, one state machine, one state per animation.
fn import_animations(
    glb: &GlbFile,
    avatar: &mut Avatar,
    core_of: &HashMap<usize, usize>,
    side: Side,
    assets: &mut Assets,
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
                clip.bindings.push(ClipBinding {
                    path: avatar.path_of(*core_id),
                    property,
                    object_ref: false,
                    data: Vec::new(),
                });
            }
        }
        let clip_id = assets.add_clip(clip);
        binding.clip_home.push((side, anim_index));
        debug_assert_eq!(binding.clip_home.len() - 1, clip_id);
        states.push(State {
            name,
            motion: Motion::Clip(clip_id),
        });
    }
    let mut controller = Controller::new("AvatarController");
    controller.layers.push(Layer {
        state_machine: StateMachine {
            states,
            children: Vec::new(),
        },
    });
    let controller_id = assets.add_controller(controller);
    let mut animator = Component::new(CompKind::Animator);
    animator.controller = Some(controller_id);
    let root = avatar.root;
    avatar.node_mut(root).components.push(animator);
    Ok(())
}
