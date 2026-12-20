//! Core model → GLB: write the transferred target avatar back
//! into the target file's glTF document. Geometry buffers,
//! accessors, and the binary chunk pass through untouched; the
//! node array is rebuilt from the core tree with every index
//! reference (children, skins, animations, VRM humanoid bones
//! and expression binds) remapped to match.

use std::collections::{HashMap, HashSet};

use crate::{Assets, Avatar, CompKind, FieldValue, Motion, Node, Ref, StateMachine};
use serde_json::{Map, Value, json};

use crate::import::{EXTRAS_KEY, GlbBinding, kind_token};
use crate::{AdapterError, Side};
use torogao_vrm::glb::GlbFile;

/// Write the transferred target avatar into a copy of the
/// target file's document. The source document is needed
/// because the adapted animation clips are cloned from the
/// file that owns them.
pub fn export_target(
    source: &GlbFile,
    original: &GlbFile,
    avatar: &Avatar,
    assets: &Assets,
    binding: &GlbBinding,
) -> Result<GlbFile, AdapterError> {
    let mut json = original.json.clone();

    // New node indices, in the core tree's depth-first order.
    let (order, _) = avatar.path_map();
    let mut new_index: HashMap<usize, usize> = HashMap::new();
    for (position, (_, core_id)) in order.iter().enumerate() {
        new_index.insert(*core_id, position);
    }
    // Old glTF index → new index, for skins/animations/VRM.
    let mut old_to_new: HashMap<usize, usize> = HashMap::new();
    for (&core_id, &old) in &binding.target_nodes {
        if let Some(&new) = new_index.get(&core_id) {
            old_to_new.insert(old, new);
        }
    }

    let material_out = resolve_materials(source, original, avatar, binding, &mut json)?;

    // Rebuild the node array.
    let old_nodes = original
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes_out: Vec<Value> = Vec::with_capacity(order.len());
    for (_, core_id) in &order {
        let node = avatar.node(*core_id);
        let mut node_json = match binding.target_nodes.get(core_id) {
            Some(&old) => old_nodes.get(old).cloned().unwrap_or_else(|| json!({})),
            None => json!({}),
        };
        let object = node_json.as_object_mut().expect("glTF nodes are objects");
        object.insert("name".to_string(), json!(node.name));
        set_trs(object, node);
        let children: Vec<Value> = node
            .children
            .iter()
            .map(|child| json!(new_index[child]))
            .collect();
        if children.is_empty() {
            object.remove("children");
        } else {
            object.insert("children".to_string(), Value::Array(children));
        }
        write_components(object, *core_id, node, avatar, binding)?;
        nodes_out.push(node_json);
    }
    json["nodes"] = Value::Array(nodes_out);

    // Renderer materials land on their meshes' primitives —
    // glTF keeps materials there, not on nodes.
    patch_mesh_materials(&mut json, avatar, binding, &material_out);

    // Scene roots.
    let scene_index = original
        .json
        .get("scene")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let scene_roots: Vec<Value> = if binding.target_synthetic_root {
        avatar
            .node(avatar.root)
            .children
            .iter()
            .map(|child| json!(new_index[child]))
            .collect()
    } else {
        vec![json!(new_index[&avatar.root])]
    };
    if let Some(scenes) = json.get_mut("scenes").and_then(Value::as_array_mut) {
        if let Some(scene) = scenes.get_mut(scene_index) {
            scene["nodes"] = Value::Array(scene_roots);
        }
    }

    // Skins: remap joint and skeleton indices.
    if let Some(skins) = json.get_mut("skins").and_then(Value::as_array_mut) {
        for (skin_index, skin) in skins.iter_mut().enumerate() {
            if let Some(joints) = skin.get_mut("joints").and_then(Value::as_array_mut) {
                for joint in joints.iter_mut() {
                    let old = joint.as_u64().unwrap_or(0) as usize;
                    let new = old_to_new.get(&old).ok_or(AdapterError::DeletedSkinJoint {
                        skin: skin_index,
                        node: old,
                    })?;
                    *joint = json!(new);
                }
            }
            if let Some(skeleton) = skin.get("skeleton").and_then(Value::as_u64) {
                if let Some(&new) = old_to_new.get(&(skeleton as usize)) {
                    skin["skeleton"] = json!(new);
                }
            }
        }
    }

    write_animations(
        &mut json,
        source,
        original,
        avatar,
        assets,
        binding,
        &old_to_new,
    )?;

    // VRM: humanoid bones and expression binds name nodes by
    // index; remap the ones that survived.
    if let Some(vrm) = json
        .get_mut("extensions")
        .and_then(|extensions| extensions.get_mut("VRMC_vrm"))
    {
        remap_vrm_node_fields(vrm, &old_to_new);
    }

    Ok(GlbFile {
        json,
        bin: original.bin.clone(),
    })
}

/// Write a node's local TRS, dropping keys that carry glTF
/// defaults and any matrix (the adapter always emits TRS).
fn set_trs(object: &mut Map<String, Value>, node: &Node) {
    object.remove("matrix");
    if node.position != [0.0; 3] {
        object.insert(
            "translation".to_string(),
            json!(node.position.map(|v| v as f64)),
        );
    } else {
        object.remove("translation");
    }
    if node.rotation != [0.0, 0.0, 0.0, 1.0] {
        object.insert(
            "rotation".to_string(),
            json!(node.rotation.map(|v| v as f64)),
        );
    } else {
        object.remove("rotation");
    }
    if node.scale != [1.0; 3] {
        object.insert("scale".to_string(), json!(node.scale.map(|v| v as f64)));
    } else {
        object.remove("scale");
    }
}

/// Resolve every material registry id used by a live renderer
/// to an index in the output document's material array,
/// appending a clone of the owning file's material JSON when
/// the target file has no material of that name.
fn resolve_materials(
    source: &GlbFile,
    original: &GlbFile,
    avatar: &Avatar,
    binding: &GlbBinding,
    json: &mut Value,
) -> Result<HashMap<u32, usize>, AdapterError> {
    let mut used: Vec<u32> = Vec::new();
    for node in avatar.nodes.iter().flatten() {
        for component in &node.components {
            if component.kind.is_renderer() {
                for material in &component.materials {
                    if !used.contains(material) {
                        used.push(*material);
                    }
                }
            }
        }
    }
    let mut materials_out = json
        .get("materials")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut resolved: HashMap<u32, usize> = HashMap::new();
    for id in used {
        let name = &binding.material_names[id as usize];
        if let Some(pos) = materials_out
            .iter()
            .position(|m| m.get("name").and_then(Value::as_str) == Some(name.as_str()))
        {
            resolved.insert(id, pos);
            continue;
        }
        let (side, index) = binding.material_home[id as usize];
        let home_json = match side {
            Side::Target => &original.json,
            Side::Source => &source.json,
        };
        let material = home_json
            .get("materials")
            .and_then(Value::as_array)
            .and_then(|materials| materials.get(index))
            .cloned()
            .ok_or(AdapterError::IndexOutOfRange {
                array: "materials",
                index,
            })?;
        materials_out.push(material);
        resolved.insert(id, materials_out.len() - 1);
    }
    if !materials_out.is_empty() {
        json["materials"] = Value::Array(materials_out);
    }
    Ok(resolved)
}

/// Write one node's components: structural bindings onto the
/// node's own keys, the rest into extras.
fn write_components(
    object: &mut Map<String, Value>,
    core_id: usize,
    node: &Node,
    avatar: &Avatar,
    binding: &GlbBinding,
) -> Result<(), AdapterError> {
    // Structural geometry: the first mesh-bearing component.
    let geometry = node
        .components
        .iter()
        .find(|component| component.mesh.is_some());
    match geometry {
        Some(component) => {
            let mesh_id = component.mesh.expect("mesh-bearing");
            let (side, mesh_index) = binding.mesh_home[mesh_id];
            if side != Side::Target {
                return Err(AdapterError::CrossFileMesh {
                    node_path: avatar.path_of(core_id),
                });
            }
            object.insert("mesh".to_string(), json!(mesh_index));
        }
        None => {
            object.remove("mesh");
        }
    }
    // Skin and morph weights ride on the renderer.
    let renderer = node
        .components
        .iter()
        .find(|component| component.kind.is_renderer());
    match renderer {
        Some(renderer) => {
            if renderer.kind == CompKind::SkinnedMeshRenderer {
                if let Some(&skin) = binding.target_skins.get(&core_id) {
                    object.insert("skin".to_string(), json!(skin));
                }
            } else {
                object.remove("skin");
            }
            if !renderer.blend_weights.is_empty() {
                object.insert(
                    "weights".to_string(),
                    Value::Array(
                        renderer
                            .blend_weights
                            .iter()
                            .map(|weight| json!(*weight as f64))
                            .collect(),
                    ),
                );
            } else {
                object.remove("weights");
            }
        }
        None => {
            object.remove("skin");
            object.remove("weights");
        }
    }

    // Extras: generic components in full; the plain fields of
    // structural components alongside their kind and occurrence
    // (bindings are structural and never serialize here). The
    // Animator is represented by the animations array.
    let mut entries: Vec<Value> = Vec::new();
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    for component in &node.components {
        let token = kind_token(&component.kind);
        let occurrence = {
            let entry = occurrences.entry(token.clone()).or_insert(0);
            let value = *entry;
            *entry += 1;
            value
        };
        if component.kind == CompKind::Animator {
            continue;
        }
        let carries =
            !component.kind.is_geometry() || !component.fields.is_empty() || component.missing;
        if !carries {
            continue;
        }
        let mut fields = Map::new();
        for (name, value) in &component.fields {
            fields.insert(name.clone(), encode_field(value, avatar));
        }
        let mut entry = Map::new();
        entry.insert("kind".to_string(), json!(token));
        entry.insert("occurrence".to_string(), json!(occurrence));
        if component.missing {
            entry.insert("missing".to_string(), json!(true));
        }
        if !fields.is_empty() {
            entry.insert("fields".to_string(), Value::Object(fields));
        }
        entries.push(Value::Object(entry));
    }
    let extras = object
        .entry("extras".to_string())
        .or_insert_with(|| json!({}));
    if entries.is_empty() {
        if let Some(extras_object) = extras.as_object_mut() {
            extras_object.remove(EXTRAS_KEY);
        }
    } else {
        extras[EXTRAS_KEY] = json!({ "components": entries });
    }
    Ok(())
}

/// Patch each renderer's materials onto its mesh's primitives
/// in the output document. A mesh shared by several renderers
/// takes the last renderer's list (glTF shares meshes; the
/// transfer model does not).
fn patch_mesh_materials(
    json: &mut Value,
    avatar: &Avatar,
    binding: &GlbBinding,
    material_out: &HashMap<u32, usize>,
) {
    let mut patches: Vec<(usize, Vec<usize>)> = Vec::new();
    for node in avatar.nodes.iter().flatten() {
        let Some(renderer) = node
            .components
            .iter()
            .find(|component| component.kind.is_renderer())
        else {
            continue;
        };
        let Some(mesh_id) = renderer.mesh else {
            continue;
        };
        let (side, mesh_index) = binding.mesh_home[mesh_id];
        if side != Side::Target {
            continue;
        }
        let materials: Vec<usize> = renderer
            .materials
            .iter()
            .filter_map(|id| material_out.get(id).copied())
            .collect();
        patches.push((mesh_index, materials));
    }
    if let Some(meshes) = json.get_mut("meshes").and_then(Value::as_array_mut) {
        for (mesh_index, materials) in patches {
            let Some(mesh) = meshes.get_mut(mesh_index) else {
                continue;
            };
            if let Some(primitives) = mesh.get_mut("primitives").and_then(Value::as_array_mut) {
                for (primitive, material) in primitives.iter_mut().zip(materials.iter()) {
                    primitive["material"] = json!(material);
                }
            }
        }
    }
}

/// Encode one field value into the extras JSON form (the mirror
/// of `import::decode_field`). Controller references have no
/// glTF home and are dropped to a null marker — they never
/// occur in extras-carried fields in practice, and the
/// Animator's own controller is structural, not a field.
fn encode_field(value: &FieldValue, avatar: &Avatar) -> Value {
    match value {
        FieldValue::Float(v) => json!(*v as f64),
        FieldValue::Int(v) => json!({ "$int": v }),
        FieldValue::Bool(v) => json!(v),
        FieldValue::Text(v) => json!(v),
        FieldValue::Ref(Ref::Node(id)) => json!({ "$node": avatar.path_of(*id) }),
        FieldValue::Ref(Ref::Asset(id)) => json!({ "$asset": id }),
        FieldValue::Ref(Ref::Controller(_)) => Value::Null,
        FieldValue::Ref(Ref::Component { node, index }) => {
            let target = avatar.node(*node);
            let component = &target.components[*index];
            let kind = component.kind.clone();
            let occurrence = target
                .components
                .iter()
                .take(*index)
                .filter(|c| c.kind == kind)
                .count();
            json!({
                "$component": [avatar.path_of(*node), kind_token(&kind), occurrence]
            })
        }
        FieldValue::RefList(refs) => {
            let items: Vec<Value> = refs
                .iter()
                .map(|r| encode_field(&FieldValue::Ref(r.clone()), avatar))
                .collect();
            json!({ "$refs": items })
        }
    }
}

/// Animations out: the target's own animations, index-remapped,
/// minus any the transferred controller replaces by name; then
/// the controller's clips, cloned from their owning file with
/// each channel re-pointed at the node its binding path names
/// in the output tree.
#[allow(clippy::too_many_arguments)]
fn write_animations(
    json: &mut Value,
    source: &GlbFile,
    original: &GlbFile,
    avatar: &Avatar,
    assets: &Assets,
    binding: &GlbBinding,
    old_to_new: &HashMap<usize, usize>,
) -> Result<(), AdapterError> {
    let (order, _) = avatar.path_map();
    let mut path_to_new: HashMap<String, usize> = HashMap::new();
    for (position, (path, _)) in order.iter().enumerate() {
        path_to_new.insert(path.clone(), position);
    }

    // The controller the root animator now wears, and its clips.
    let mut controller_clips: Vec<usize> = Vec::new();
    if let Some(animator) = avatar
        .node(avatar.root)
        .components
        .iter()
        .find(|component| component.kind == CompKind::Animator)
    {
        if let Some(controller_id) = animator.controller {
            let controller = &assets.controllers[controller_id];
            for layer in &controller.layers {
                collect_clips(&layer.state_machine, &mut controller_clips);
            }
        }
    }
    let controller_clip_names: HashSet<String> = controller_clips
        .iter()
        .map(|&clip_id| assets.clips[clip_id].name.clone())
        .collect();

    let mut animations_out: Vec<Value> = Vec::new();
    if let Some(animations) = original.json.get("animations").and_then(Value::as_array) {
        for animation in animations {
            let name = animation
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if controller_clip_names.contains(name) {
                continue;
            }
            let mut animation = animation.clone();
            let mut channels: Vec<Value> = Vec::new();
            if let Some(old_channels) = animation.get("channels").and_then(Value::as_array) {
                for channel in old_channels {
                    let old_node = channel
                        .get("target")
                        .and_then(|target| target.get("node"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    if let Some(&new_node) = old_to_new.get(&old_node) {
                        let mut channel = channel.clone();
                        channel["target"]["node"] = json!(new_node);
                        channels.push(channel);
                    }
                    // A channel whose node was deleted is dropped.
                }
            }
            if channels.is_empty() {
                continue;
            }
            animation["channels"] = Value::Array(channels);
            animations_out.push(animation);
        }
    }

    for &clip_id in &controller_clips {
        let clip = &assets.clips[clip_id];
        // Clips the core cloned during adaptation (§9) have no
        // home entry of their own: they resolve through their
        // origin clip, whose name is theirs minus one `_ADT`.
        let home_id = if clip_id < binding.clip_home.len() {
            clip_id
        } else {
            let origin_name = clip.name.strip_suffix("_ADT").unwrap_or(&clip.name);
            (0..binding.clip_home.len())
                .find(|&id| assets.clips[id].name == origin_name)
                .ok_or(AdapterError::UnresolvableAnimPath {
                    clip: clip.name.clone(),
                    path: String::new(),
                })?
        };
        let (side, anim_index) = binding.clip_home[home_id];
        let home_json = match side {
            Side::Target => &original.json,
            Side::Source => &source.json,
        };
        let animation = home_json
            .get("animations")
            .and_then(Value::as_array)
            .and_then(|animations| animations.get(anim_index))
            .cloned()
            .ok_or(AdapterError::IndexOutOfRange {
                array: "animations",
                index: anim_index,
            })?;
        let mut animation = animation;
        animation["name"] = json!(clip.name);
        // Channels and bindings were built in the same order at
        // import; adaptation clones preserve that order.
        let old_channels = animation
            .get("channels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if old_channels.len() != clip.bindings.len() {
            return Err(AdapterError::UnresolvableAnimPath {
                clip: clip.name.clone(),
                path: String::new(),
            });
        }
        let mut channels: Vec<Value> = Vec::new();
        for (channel, binding) in old_channels.iter().zip(clip.bindings.iter()) {
            let new_node =
                path_to_new
                    .get(&binding.path)
                    .ok_or(AdapterError::UnresolvableAnimPath {
                        clip: clip.name.clone(),
                        path: binding.path.clone(),
                    })?;
            let mut channel = channel.clone();
            channel["target"]["node"] = json!(new_node);
            channels.push(channel);
        }
        animation["channels"] = Value::Array(channels);
        animations_out.push(animation);
    }

    if animations_out.is_empty() {
        if let Some(object) = json.as_object_mut() {
            object.remove("animations");
        }
    } else {
        json["animations"] = Value::Array(animations_out);
    }
    Ok(())
}

fn collect_clips(machine: &StateMachine, out: &mut Vec<usize>) {
    for state in &machine.states {
        collect_motion(&state.motion, out);
    }
    for child in &machine.children {
        collect_clips(child, out);
    }
}

fn collect_motion(motion: &Motion, out: &mut Vec<usize>) {
    match motion {
        Motion::None => {}
        Motion::Clip(id) => out.push(*id),
        Motion::BlendTree(children) => {
            for child in children {
                collect_motion(child, out);
            }
        }
    }
}

/// Remap the `node` fields inside VRMC_vrm humanoid bones and
/// expression morph-target binds.
fn remap_vrm_node_fields(vrm: &mut Value, old_to_new: &HashMap<usize, usize>) {
    if let Some(bones) = vrm
        .get_mut("humanoid")
        .and_then(|humanoid| humanoid.get_mut("humanBones"))
        .and_then(Value::as_object_mut)
    {
        for (_, bone) in bones.iter_mut() {
            remap_node_field(bone, old_to_new);
        }
    }
    for section in ["preset", "custom"] {
        if let Some(expressions) = vrm
            .get_mut("expressions")
            .and_then(|expressions| expressions.get_mut(section))
            .and_then(Value::as_object_mut)
        {
            for (_, expression) in expressions.iter_mut() {
                if let Some(binds) = expression
                    .get_mut("morphTargetBinds")
                    .and_then(Value::as_array_mut)
                {
                    for bind in binds.iter_mut() {
                        remap_node_field(bind, old_to_new);
                    }
                }
            }
        }
    }
}

fn remap_node_field(object: &mut Value, old_to_new: &HashMap<usize, usize>) {
    if let Some(node) = object.get("node").and_then(Value::as_u64) {
        if let Some(&new) = old_to_new.get(&(node as usize)) {
            object["node"] = json!(new);
        }
    }
}
