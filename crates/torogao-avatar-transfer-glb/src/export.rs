//! Core model → GLB: write the transferred target scene back
//! into the target file's glTF document. Geometry buffers,
//! accessors, and the binary chunk pass through untouched; the
//! node array is rebuilt from the core tree with every index
//! reference (children, skins, animations, VRM humanoid bones
//! and expression binds) remapped to match.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};
use torogao_avatar_transfer::animation::CLONE_SUFFIX;
use torogao_avatar_transfer::matching::path_of;
use torogao_avatar_transfer::model::{
    AssetLibrary, Component, ControllerKind, Motion, Node, RefValue, Scene,
};
use torogao_vrm::glb::GlbFile;

use crate::import::{EXTRAS_KEY, FIELD_TAG, GlbBinding, fields_kind_of, fields_type_name};
use crate::{AdapterError, Side, dfs_order};

/// Write the transferred target scene into a copy of the
/// target file's document. The source document is needed
/// because the adapted animation clips are cloned from the
/// file that owns them.
pub fn export_target(
    source: &GlbFile,
    original: &GlbFile,
    scene: &Scene,
    assets: &AssetLibrary,
    binding: &GlbBinding,
) -> Result<GlbFile, AdapterError> {
    let mut json = original.json.clone();

    // New node indices, in the core tree's depth-first order.
    let order = dfs_order(scene);
    let mut path_position: HashMap<String, usize> = HashMap::new();
    let mut new_index: HashMap<usize, usize> = HashMap::new();
    for (position, (path, core_id)) in order.iter().enumerate() {
        path_position.insert(path.clone(), position);
        new_index.insert(*core_id, position);
    }
    // Old glTF index → new index, for skins/animations/VRM.
    // Built through paths, the binding's node identity.
    let mut old_to_new: HashMap<usize, usize> = HashMap::new();
    for (path, &old) in &binding.target_home {
        if let Some(&new) = path_position.get(path) {
            old_to_new.insert(old, new);
        }
    }

    let material_out = resolve_materials(source, original, scene, binding, &mut json)?;

    // Rebuild the node array.
    let old_nodes = original
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes_out: Vec<Value> = Vec::with_capacity(order.len());
    for (path, core_id) in &order {
        let node = &scene.nodes[*core_id];
        let mut node_json = match binding.target_home.get(path) {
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
        write_components(object, path, node, scene, binding)?;
        nodes_out.push(node_json);
    }
    json["nodes"] = Value::Array(nodes_out);

    // Renderer materials land on their meshes' primitives —
    // glTF keeps materials there, not on nodes.
    patch_mesh_materials(&mut json, scene, binding, &material_out);

    // Scene roots.
    let scene_index = original
        .json
        .get("scene")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let scene_roots: Vec<Value> = if binding.target_synthetic_root {
        scene.nodes[0]
            .children
            .iter()
            .map(|child| json!(new_index[child]))
            .collect()
    } else {
        vec![json!(new_index[&0])]
    };
    if let Some(scenes) = json.get_mut("scenes").and_then(Value::as_array_mut) {
        if let Some(scene_json) = scenes.get_mut(scene_index) {
            scene_json["nodes"] = Value::Array(scene_roots);
        }
    }

    // Skins: remap joint and skeleton indices through paths.
    let old_path_of: HashMap<usize, &String> = binding
        .target_home
        .iter()
        .map(|(path, &old)| (old, path))
        .collect();
    if let Some(skins) = json.get_mut("skins").and_then(Value::as_array_mut) {
        for (skin_index, skin) in skins.iter_mut().enumerate() {
            if let Some(joints) = skin.get_mut("joints").and_then(Value::as_array_mut) {
                for joint in joints.iter_mut() {
                    let old = joint.as_u64().unwrap_or(0) as usize;
                    let new = old_path_of
                        .get(&old)
                        .and_then(|path| path_position.get(*path))
                        .ok_or(AdapterError::DeletedSkinJoint {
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
        scene,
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
    let transform = &node.transform;
    if transform.position != [0.0; 3] {
        object.insert("translation".to_string(), json!(transform.position));
    } else {
        object.remove("translation");
    }
    if transform.rotation_xyzw != [0.0, 0.0, 0.0, 1.0] {
        object.insert("rotation".to_string(), json!(transform.rotation_xyzw));
    } else {
        object.remove("rotation");
    }
    if transform.scale != [1.0; 3] {
        object.insert("scale".to_string(), json!(transform.scale));
    } else {
        object.remove("scale");
    }
}

/// Resolve every material name used by a live renderer to an
/// index in the output document's material array, appending a
/// clone of the owning file's material JSON when the target
/// file has no material of that name.
fn resolve_materials(
    source: &GlbFile,
    original: &GlbFile,
    scene: &Scene,
    binding: &GlbBinding,
    json: &mut Value,
) -> Result<HashMap<String, usize>, AdapterError> {
    let mut used: Vec<&str> = Vec::new();
    for node in &scene.nodes {
        for component in &node.components {
            if let Some(materials) = renderer_materials(component) {
                for material in materials {
                    if !used.contains(&material.as_str()) {
                        used.push(material.as_str());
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
    let mut resolved: HashMap<String, usize> = HashMap::new();
    for name in used {
        if let Some(pos) = materials_out
            .iter()
            .position(|m| m.get("name").and_then(Value::as_str) == Some(name))
        {
            resolved.insert(name.to_string(), pos);
            continue;
        }
        let registry_id = binding
            .material_names
            .iter()
            .position(|n| n == name)
            .ok_or_else(|| AdapterError::UnknownMaterial {
                name: name.to_string(),
            })?;
        let (side, index) = binding.material_home[registry_id];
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
        resolved.insert(name.to_string(), materials_out.len() - 1);
    }
    if !materials_out.is_empty() {
        json["materials"] = Value::Array(materials_out);
    }
    Ok(resolved)
}

/// The material names of a renderer component, if it is one.
fn renderer_materials(component: &Component) -> Option<&Vec<String>> {
    match component {
        Component::SkinnedMeshRenderer(renderer) => Some(&renderer.materials),
        Component::MeshRenderer { materials, .. } => Some(materials),
        _ => None,
    }
}

/// The first renderer component on a node, as (is_skinned,
/// materials).
fn first_renderer(node: &Node) -> Option<(bool, &Vec<String>)> {
    for component in &node.components {
        match component {
            Component::SkinnedMeshRenderer(renderer) => {
                return Some((true, &renderer.materials));
            }
            Component::MeshRenderer { materials, .. } => return Some((false, materials)),
            _ => {}
        }
    }
    None
}

/// Write one node's components: structural bindings onto the
/// node's own keys, the rest into extras.
fn write_components(
    object: &mut Map<String, Value>,
    path: &str,
    node: &Node,
    scene: &Scene,
    binding: &GlbBinding,
) -> Result<(), AdapterError> {
    // Structural geometry: the first mesh-bearing component.
    let geometry_mesh = node
        .components
        .iter()
        .find_map(|component| component.referenced_mesh());
    match geometry_mesh {
        Some(mesh_id) => {
            let &(side, mesh_index) =
                binding
                    .mesh_home
                    .get(mesh_id)
                    .ok_or(AdapterError::IndexOutOfRange {
                        array: "meshes",
                        index: mesh_id,
                    })?;
            if side != Side::Target {
                return Err(AdapterError::CrossFileMesh {
                    node_path: path.to_string(),
                });
            }
            object.insert("mesh".to_string(), json!(mesh_index));
        }
        None => {
            object.remove("mesh");
        }
    }
    // Skin and morph weights ride on the renderer.
    match first_renderer(node) {
        Some((true, _)) => {
            // The first renderer is the skinned one; its weights
            // are the core's.
            let weights = node
                .components
                .iter()
                .find_map(|component| match component {
                    Component::SkinnedMeshRenderer(renderer) => {
                        Some(renderer.blendshape_weights.clone())
                    }
                    _ => None,
                });
            if let Some(&skin) = binding.target_skins.get(path) {
                object.insert("skin".to_string(), json!(skin));
            }
            match weights {
                Some(weights) if !weights.is_empty() => {
                    object.insert("weights".to_string(), json!(weights));
                }
                _ => {
                    object.remove("weights");
                }
            }
        }
        Some((false, _)) => {
            object.remove("skin");
            match binding.target_weights.get(path) {
                Some(weights) if !weights.is_empty() => {
                    object.insert("weights".to_string(), json!(weights));
                }
                _ => {
                    object.remove("weights");
                }
            }
        }
        None => {
            object.remove("skin");
            object.remove("weights");
        }
    }

    // Extras: generic components in full; the plain fields of
    // structural components alongside their kind and occurrence
    // (bindings are structural and never serialize here; the
    // fields themselves ride on companion generics — see the
    // crate docs). The Animator is represented by the
    // animations array.
    //
    // Companion fields per (kind token, occurrence), gathered
    // before the entry walk.
    let mut companions: HashMap<String, Vec<&Vec<(String, RefValue)>>> = HashMap::new();
    for component in &node.components {
        if let Component::Generic(generic) = component {
            if fields_kind_of(&generic.type_name).is_some() {
                companions
                    .entry(generic.type_name.clone())
                    .or_default()
                    .push(&generic.fields);
            }
        }
    }
    let mut entries: Vec<Value> = Vec::new();
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    for component in &node.components {
        let token = component.type_name().to_string();
        let occurrence = {
            let entry = occurrences.entry(token.clone()).or_insert(0);
            let value = *entry;
            *entry += 1;
            value
        };
        match component {
            Component::Animator(_) => continue,
            Component::Generic(generic) => {
                if fields_kind_of(&generic.type_name).is_some() {
                    continue; // merged into its structural entry
                }
                entries.push(extras_entry(&token, occurrence, &generic.fields, scene));
            }
            Component::MissingScript => {
                // Missingness has no extras form in this binding:
                // import never creates these, and a hand-built
                // one is not written back (crate docs).
                continue;
            }
            _ => {
                // Structural kinds: an entry exists only when a
                // companion carries fields for this occurrence.
                let fields = companions
                    .get(&fields_type_name(&token))
                    .and_then(|by_occurrence| by_occurrence.get(occurrence))
                    .copied();
                if let Some(fields) = fields {
                    if !fields.is_empty() {
                        entries.push(extras_entry(&token, occurrence, fields, scene));
                    }
                }
            }
        }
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

/// One extras component entry in the import format.
fn extras_entry(
    token: &str,
    occurrence: usize,
    fields: &[(String, RefValue)],
    scene: &Scene,
) -> Value {
    let mut entry = Map::new();
    entry.insert("kind".to_string(), json!(token));
    entry.insert("occurrence".to_string(), json!(occurrence));
    if !fields.is_empty() {
        let mut field_map = Map::new();
        for (name, value) in fields {
            field_map.insert(name.clone(), encode_field(value, scene));
        }
        entry.insert("fields".to_string(), Value::Object(field_map));
    }
    Value::Object(entry)
}

/// Patch each renderer's materials onto its mesh's primitives
/// in the output document. A mesh shared by several renderers
/// takes the last renderer's list (glTF shares meshes; the
/// transfer model does not).
fn patch_mesh_materials(
    json: &mut Value,
    scene: &Scene,
    binding: &GlbBinding,
    material_out: &HashMap<String, usize>,
) {
    let mut patches: Vec<(usize, Vec<usize>)> = Vec::new();
    for node in &scene.nodes {
        let Some((_, materials)) = first_renderer(node) else {
            continue;
        };
        let Some(mesh_id) = node
            .components
            .iter()
            .find_map(|component| component.referenced_mesh())
        else {
            continue;
        };
        let Some(&(side, mesh_index)) = binding.mesh_home.get(mesh_id) else {
            continue;
        };
        if side != Side::Target {
            continue;
        }
        let resolved: Vec<usize> = materials
            .iter()
            .filter_map(|name| material_out.get(name).copied())
            .collect();
        patches.push((mesh_index, resolved));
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

/// Encode one field value into the extras JSON form (the
/// mirror of `import::decode_field`).
fn encode_field(value: &RefValue, scene: &Scene) -> Value {
    match value {
        RefValue::None => Value::Null,
        RefValue::Node(id) => json!({ "$node": path_of(scene, *id) }),
        // glTF has one node reference form; the core's
        // Node/GameObject distinction collapses into it.
        RefValue::GameObject(id) => json!({ "$node": path_of(scene, *id) }),
        RefValue::Component(reference) => {
            json!({
                "$component": [
                    path_of(scene, reference.node),
                    reference.type_name,
                    reference.ordinal
                ]
            })
        }
        RefValue::Asset(text) => encode_asset(text),
    }
}

/// Encode an `Asset` placeholder back to its extras form:
/// the binding's tagged scalars decode to their JSON forms, a
/// bare decimal string is an `$asset` id, and anything else is
/// an `$asset` name (which the import side accepts back).
fn encode_asset(text: &str) -> Value {
    if let Some(rest) = text.strip_prefix(FIELD_TAG) {
        if let Some(int) = rest.strip_prefix("int:") {
            if let Ok(value) = int.parse::<i64>() {
                return json!({ "$int": value });
            }
        }
        if let Some(num) = rest.strip_prefix("num:") {
            if let Ok(value) = num.parse::<f64>() {
                return json!(value);
            }
        }
        if let Some(boolean) = rest.strip_prefix("bool:") {
            if let Ok(value) = boolean.parse::<bool>() {
                return json!(value);
            }
        }
        if let Some(refs) = rest.strip_prefix("refs:") {
            if let Ok(array) = serde_json::from_str::<Value>(refs) {
                return json!({ "$refs": array });
            }
        }
        if let Some(plain) = rest.strip_prefix("text:") {
            return json!(plain);
        }
        // An unparseable tag payload falls through to the
        // verbatim asset form rather than being dropped.
        return json!({ "$asset": text });
    }
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(id) = text.parse::<u64>() {
            return json!({ "$asset": id });
        }
    }
    json!({ "$asset": text })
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
    scene: &Scene,
    assets: &AssetLibrary,
    binding: &GlbBinding,
    old_to_new: &HashMap<usize, usize>,
) -> Result<(), AdapterError> {
    let order = dfs_order(scene);
    let mut path_to_new: HashMap<String, usize> = HashMap::new();
    for (position, (path, _)) in order.iter().enumerate() {
        path_to_new.insert(path.clone(), position);
    }

    // The controller the root animator now wears, and its clips.
    let mut controller_clips: Vec<usize> = Vec::new();
    if let Some(controller_id) =
        scene.nodes[0]
            .components
            .iter()
            .find_map(|component| match component {
                Component::Animator(animator) => animator.controller,
                _ => None,
            })
    {
        let mut visited: HashSet<usize> = HashSet::new();
        collect_controller_clips(assets, controller_id, &mut visited, &mut controller_clips);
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
        // Clips the core cloned during adaptation have no home
        // entry of their own: they resolve through their origin
        // clip, whose name is theirs minus one clone suffix.
        let home_id = if clip_id < binding.clip_home.len() {
            clip_id
        } else {
            let origin_name = clip.name.strip_suffix(CLONE_SUFFIX).unwrap_or(&clip.name);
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
        for (channel, curve) in old_channels.iter().zip(clip.bindings.iter()) {
            let new_node =
                path_to_new
                    .get(&curve.path)
                    .ok_or(AdapterError::UnresolvableAnimPath {
                        clip: clip.name.clone(),
                        path: curve.path.clone(),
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

/// Collect a controller's clips: a base controller's layer
/// clips, or an override controller's base clips plus its
/// replacement clips. (The binding only ever synthesizes base
/// controllers; the override walk covers hand-built models.)
fn collect_controller_clips(
    assets: &AssetLibrary,
    controller_id: usize,
    visited: &mut HashSet<usize>,
    out: &mut Vec<usize>,
) {
    if !visited.insert(controller_id) {
        return;
    }
    let Some(controller) = assets.controllers.get(controller_id) else {
        return;
    };
    match &controller.kind {
        ControllerKind::Base { layers } => {
            for layer in layers {
                collect_state_machine_clips(&layer.state_machine, out);
            }
        }
        ControllerKind::Override { base, overrides } => {
            collect_controller_clips(assets, *base, visited, out);
            for (_, replacement) in overrides {
                if let Some(clip) = replacement {
                    out.push(*clip);
                }
            }
        }
    }
}

fn collect_state_machine_clips(
    machine: &torogao_avatar_transfer::model::StateMachine,
    out: &mut Vec<usize>,
) {
    for state in &machine.states {
        if let Some(motion) = &state.motion {
            collect_motion_clips(motion, out);
        }
    }
    for child in &machine.children {
        collect_state_machine_clips(child, out);
    }
}

fn collect_motion_clips(motion: &Motion, out: &mut Vec<usize>) {
    match motion {
        Motion::Clip(id) => out.push(*id),
        Motion::BlendTree { children } => {
            for child in children {
                collect_motion_clips(child, out);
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
