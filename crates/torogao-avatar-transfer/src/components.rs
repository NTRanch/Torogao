//! Component copy, blendshape/renderer data copy, missing-script
//! handling, and reference remapping.
//!
//! Copy works per node, per component, in source order, keyed by
//! (type name, ordinal among same-type components):
//!
//! - If the target node has a component of the same type at the
//!   same ordinal, values are pasted onto it — but the target's own
//!   geometry bindings survive the paste: a skinned renderer's
//!   mesh, root bone, bones, materials and current blendshape
//!   weights; a mesh filter's and a mesh collider's mesh; a mesh
//!   renderer's materials; an animator's avatar.
//! - Otherwise the component is pasted in as new — except avatar
//!   geometry components, which are pasted in only for a newly
//!   added node whose source geometry does not reference the
//!   source model file. (The target base supplies its own body
//!   geometry; an accessory's foreign geometry may arrive with a
//!   newly added node.)
//! - Extra target components (target count above source count for
//!   a type) are removed from the end — except geometry types,
//!   which are never removed by this rule.

use crate::model::{AssetLibrary, Component, ComponentRef, MeshId, Node, NodeId, RefValue, Scene};
use std::collections::BTreeMap;

/// Whether a component references a mesh that belongs to the
/// source model file. An empty source path matches nothing.
pub fn references_source_fbx_mesh(
    component: &Component,
    source_fbx_path: &str,
    assets: &AssetLibrary,
) -> bool {
    if source_fbx_path.is_empty() {
        return false;
    }
    let Some(mesh_id) = component.referenced_mesh() else {
        return false;
    };
    match assets.meshes[mesh_id].fbx_path.as_deref() {
        Some(path) => path.to_lowercase() == source_fbx_path.to_lowercase(),
        None => false,
    }
}

/// Count missing-script components on a node.
pub fn count_missing_components(node: &Node) -> usize {
    node.components
        .iter()
        .filter(|c| matches!(c, Component::MissingScript))
        .count()
}

/// Remove missing-script components from a node; returns how many.
pub fn remove_missing_components(node: &mut Node) -> usize {
    let before = node.components.len();
    node.components
        .retain(|c| !matches!(c, Component::MissingScript));
    before - node.components.len()
}

/// The outcome of copying one node's components.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CopyOutcome {
    /// Components pasted (values or as-new).
    pub copied: usize,
    /// Extra components removed.
    pub removed: usize,
}

/// Copy one source node's components onto its matched target node.
/// `copied_instances` collects `(target node, component index,
/// pasted-as-new)` for every pasted component, in copy order, for
/// the remap pass. The third element records reference provenance:
/// a component pasted as new carries source-space references
/// throughout, while a component pasted by values keeps its
/// preserved bindings in target space — the original mechanism's
/// reference map is keyed on source objects only, so preserved
/// target references are never rewritten by its remap pass.
/// `is_new_extra_object` marks a target node the transfer created.
#[allow(clippy::too_many_arguments)]
pub fn copy_components(
    source: &Node,
    target: &mut Node,
    target_id: NodeId,
    assets: &AssetLibrary,
    remove_extra: bool,
    is_new_extra_object: bool,
    source_fbx_path: &str,
    copied_instances: &mut Vec<(NodeId, usize, bool)>,
) -> CopyOutcome {
    let source_components: Vec<&Component> = source
        .components
        .iter()
        .filter(|c| !matches!(c, Component::MissingScript))
        .collect();
    // Snapshot the target's pre-copy component identities by index;
    // extra-removal destroys snapshot entries, and pasting only ever
    // appends, so pre-copy indices stay valid throughout.
    let target_snapshot: Vec<Component> = target.components.clone();
    let node_has_fbx_geometry = source_components
        .iter()
        .any(|c| c.is_avatar_geometry() && references_source_fbx_mesh(c, source_fbx_path, assets));
    let mut outcome = CopyOutcome::default();
    let mut ordinals: BTreeMap<&str, usize> = BTreeMap::new();
    for source_component in &source_components {
        let type_name = source_component.type_name();
        let ordinal = {
            let entry = ordinals.entry(type_name).or_insert(0);
            let ordinal = *entry;
            *entry += 1;
            ordinal
        };
        if let Some(index) = nth_of_type(&target.components, type_name, ordinal) {
            paste_values(source_component, &mut target.components[index]);
            copied_instances.push((target_id, index, false));
            outcome.copied += 1;
        } else if should_paste_as_new(source_component, is_new_extra_object, node_has_fbx_geometry)
        {
            target.components.push((*source_component).clone());
            copied_instances.push((target_id, target.components.len() - 1, true));
            outcome.copied += 1;
        }
    }
    if remove_extra {
        outcome.removed = remove_extra_components(target, &target_snapshot, &source_components);
    }
    outcome
}

/// The paste-as-new gate for geometry components, stated positively.
fn should_paste_as_new(
    component: &Component,
    is_new_extra_object: bool,
    node_has_fbx_geometry: bool,
) -> bool {
    !component.is_avatar_geometry() || (is_new_extra_object && !node_has_fbx_geometry)
}

/// Index of the `ordinal`-th component of `type_name` on a node.
fn nth_of_type(components: &[Component], type_name: &str, ordinal: usize) -> Option<usize> {
    components
        .iter()
        .enumerate()
        .filter(|(_, c)| c.type_name() == type_name)
        .nth(ordinal)
        .map(|(index, _)| index)
}

/// Paste a source component's values onto a target component of
/// the same type, preserving the target-owned bindings named in
/// the module docs. The two components always share a type name:
/// the caller matched them by (type, ordinal).
fn paste_values(source: &Component, target: &mut Component) {
    match (source, target) {
        (Component::SkinnedMeshRenderer(source), Component::SkinnedMeshRenderer(target)) => {
            // Mesh, root bone, bones, weights and materials are the
            // target's own and survive; only the rest pastes.
            target.enabled = source.enabled;
        }
        (Component::MeshFilter { .. }, Component::MeshFilter { .. }) => {
            // The mesh binding is target-owned; nothing else exists.
        }
        (Component::MeshRenderer { enabled, .. }, Component::MeshRenderer { enabled: t, .. }) => {
            *t = *enabled;
        }
        (
            Component::MeshCollider {
                convex, is_trigger, ..
            },
            Component::MeshCollider {
                convex: tc,
                is_trigger: tt,
                ..
            },
        ) => {
            *tc = *convex;
            *tt = *is_trigger;
        }
        (Component::Animator(source), Component::Animator(target)) => {
            // The avatar is target-owned; controller and root
            // motion paste.
            target.controller = source.controller;
            target.apply_root_motion = source.apply_root_motion;
        }
        (Component::Generic(source), Component::Generic(target)) => {
            target.fields = source.fields.clone();
        }
        _ => {
            // Same type name by construction; the pairs above are
            // exhaustive over the model's component kinds.
            unreachable!("paste_values called on mismatched component types");
        }
    }
}

/// Remove target components whose type count exceeds the source's,
/// from the end of the snapshot order. Geometry types are exempt.
fn remove_extra_components(
    target: &mut Node,
    target_snapshot: &[Component],
    source_components: &[&Component],
) -> usize {
    let mut source_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for component in source_components {
        *source_counts.entry(component.type_name()).or_insert(0) += 1;
    }
    // Snapshot indices to destroy: for each type, the entries at
    // ordinals past the source count. (Pasting only appends, so
    // snapshot indices still address the same components.)
    let mut doomed: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, component) in target_snapshot.iter().enumerate() {
        let type_name = component.type_name();
        if component.is_avatar_geometry() || matches!(component, Component::MissingScript) {
            continue;
        }
        let ordinal = {
            let entry = seen.entry(type_name).or_insert(0);
            let ordinal = *entry;
            *entry += 1;
            ordinal
        };
        let keep = source_counts.get(type_name).copied().unwrap_or(0);
        if ordinal >= keep {
            doomed.insert(index);
        }
    }
    let removed = doomed.len();
    let mut index = 0usize;
    target.components.retain(|_| {
        let keep = !doomed.contains(&index);
        index += 1;
        keep
    });
    removed
}

/// Copy renderer materials from a source node to its matched
/// target node (the first renderer on each). Returns whether a
/// renderer pair was found and copied.
pub fn copy_renderer_data(source: &Node, target: &mut Node) -> bool {
    let Some(materials) = first_renderer_materials(source) else {
        return false;
    };
    match first_renderer_mut(target) {
        Some(target_materials) => {
            *target_materials = materials;
            true
        }
        None => false,
    }
}

fn first_renderer_materials(node: &Node) -> Option<Vec<String>> {
    for component in &node.components {
        match component {
            Component::SkinnedMeshRenderer(renderer) => return Some(renderer.materials.clone()),
            Component::MeshRenderer { materials, .. } => return Some(materials.clone()),
            _ => {}
        }
    }
    None
}

fn first_renderer_mut(node: &mut Node) -> Option<&mut Vec<String>> {
    for component in &mut node.components {
        match component {
            Component::SkinnedMeshRenderer(renderer) => return Some(&mut renderer.materials),
            Component::MeshRenderer { materials, .. } => return Some(materials),
            _ => {}
        }
    }
    None
}

/// Copy blendshape weights from the source node's skinned renderer
/// to the target's, matched by blendshape name (the meshes may
/// order or subset names differently). Returns how many weights
/// were copied.
pub fn copy_blendshape_weights(source: &Node, target: &mut Node, assets: &AssetLibrary) -> usize {
    let Some((source_mesh, source_weights)) = skinned(source) else {
        return 0;
    };
    let Some(target_mesh) = skinned_mesh_id(target) else {
        return 0;
    };
    let source_names = &assets.meshes[source_mesh].blendshape_names;
    let target_names = &assets.meshes[target_mesh].blendshape_names;
    let mut copied = 0usize;
    let mut pending: Vec<(usize, f64)> = Vec::new();
    for (source_index, name) in source_names.iter().enumerate() {
        if let Some(target_index) = target_names.iter().position(|n| n == name) {
            pending.push((target_index, weight_at(source_weights, source_index)));
            copied += 1;
        }
    }
    if let Some(target_renderer) = skinned_mut(target) {
        for (index, weight) in pending {
            set_weight(&mut target_renderer.blendshape_weights, index, weight);
        }
    }
    copied
}

fn skinned(node: &Node) -> Option<(MeshId, &[f64])> {
    for component in &node.components {
        if let Component::SkinnedMeshRenderer(renderer) = component {
            return renderer
                .mesh
                .map(|mesh| (mesh, renderer.blendshape_weights.as_slice()));
        }
    }
    None
}

fn skinned_mesh_id(node: &Node) -> Option<MeshId> {
    for component in &node.components {
        if let Component::SkinnedMeshRenderer(renderer) = component {
            return renderer.mesh;
        }
    }
    None
}

fn skinned_mut(node: &mut Node) -> Option<&mut crate::model::SkinnedMeshRenderer> {
    for component in &mut node.components {
        if let Component::SkinnedMeshRenderer(renderer) = component {
            return Some(renderer);
        }
    }
    None
}

fn weight_at(weights: &[f64], index: usize) -> f64 {
    weights.get(index).copied().unwrap_or(0.0)
}

fn set_weight(weights: &mut Vec<f64>, index: usize, weight: f64) {
    if weights.len() <= index {
        weights.resize(index + 1, 0.0);
    }
    weights[index] = weight;
}

/// Remap the object references of every copied component from
/// source-scene indices to target-scene indices, through
/// `source_to_target`. Generic-component fields always remap (a
/// paste replaces the whole field set with source-space values);
/// a renderer's bone bindings remap only for components pasted as
/// new — pasted-by-values bindings are the target's own and stay.
/// A reference whose node has no match is left unchanged (the
/// mechanism leaves the reference when no remap target exists). A
/// component reference resolves to the same-type component at the
/// same ordinal on the matched node, falling back to the first of
/// that type when the ordinal is out of range, and is left
/// unchanged when the matched node has none of that type.
pub fn remap_copied_references(
    scene: &mut Scene,
    copied_instances: &[(NodeId, usize, bool)],
    source_to_target: &BTreeMap<NodeId, NodeId>,
) {
    for &(node_id, component_index, pasted_as_new) in copied_instances {
        // Resolve generic fields first (reads the scene), then
        // apply all rewrites (mutates one component at a time).
        let resolved_fields: Option<Vec<(String, RefValue)>> =
            match &scene.nodes[node_id].components[component_index] {
                Component::Generic(generic) => Some(
                    generic
                        .fields
                        .iter()
                        .map(|(name, value)| {
                            let mut value = value.clone();
                            remap_ref_value(&mut value, scene, source_to_target);
                            (name.clone(), value)
                        })
                        .collect(),
                ),
                _ => None,
            };
        let component = &mut scene.nodes[node_id].components[component_index];
        match component {
            Component::SkinnedMeshRenderer(renderer) if pasted_as_new => {
                if let Some(bone) = renderer.root_bone {
                    if let Some(&mapped) = source_to_target.get(&bone) {
                        renderer.root_bone = Some(mapped);
                    }
                }
                for bone in renderer.bones.iter_mut().flatten() {
                    if let Some(&mapped) = source_to_target.get(bone) {
                        *bone = mapped;
                    }
                }
            }
            Component::Generic(generic) => {
                if let Some(fields) = resolved_fields {
                    generic.fields = fields;
                }
            }
            _ => {}
        }
    }
}

fn remap_ref_value(
    value: &mut RefValue,
    scene: &Scene,
    source_to_target: &BTreeMap<NodeId, NodeId>,
) {
    match value {
        RefValue::Node(node) | RefValue::GameObject(node) => {
            if let Some(&mapped) = source_to_target.get(node) {
                *node = mapped;
            }
        }
        RefValue::Component(reference) => {
            if let Some(resolved) = resolve_component_ref(reference, scene, source_to_target) {
                *reference = resolved;
            }
        }
        RefValue::None | RefValue::Asset(_) => {}
    }
}

fn resolve_component_ref(
    reference: &ComponentRef,
    scene: &Scene,
    source_to_target: &BTreeMap<NodeId, NodeId>,
) -> Option<ComponentRef> {
    let &target_node = source_to_target.get(&reference.node)?;
    let candidates: Vec<usize> = scene.nodes[target_node]
        .components
        .iter()
        .enumerate()
        .filter(|(_, c)| c.type_name() == reference.type_name)
        .map(|(index, _)| index)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let ordinal = if reference.ordinal < candidates.len() {
        reference.ordinal
    } else {
        0
    };
    Some(ComponentRef {
        node: target_node,
        type_name: reference.type_name.clone(),
        ordinal,
    })
}
