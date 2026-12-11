//! Animator controller adaptation: when a transfer changes any
//! node's path, controllers referenced by copied components are
//! cloned into the library and their clips' curve-binding paths
//! rewritten from source paths to target paths.
//!
//! Cloning is append-only: originals are never mutated, a shared
//! clip cache guarantees one clone per original clip across the
//! whole pass, and a cloned asset's name is the original's name
//! plus the `_ADT` suffix. Override controllers are rebuilt over
//! the cloned base with their override clips remapped through the
//! same cache.

use crate::matching::{Matches, build_path_map, path_of};
use crate::model::{
    AssetLibrary, Clip, ClipId, Component, Controller, ControllerId, ControllerKind, Layer, Motion,
    NodeId, Scene, StateMachine,
};
use std::collections::BTreeMap;

/// The suffix appended to cloned controller and clip names.
pub const CLONE_SUFFIX: &str = "_ADT";

/// Build the path remap: for every source node that has a match,
/// its source path maps to its target node's path in the target
/// scene. Entries whose path does not change are included (the
/// adaptation pass decides from the whole map whether anything
/// actually moved).
pub fn build_path_remap(
    source: &Scene,
    target: &Scene,
    matches: &Matches,
) -> BTreeMap<String, String> {
    let source_paths = build_path_map(source);
    // Match values are unique, so the inversion is total.
    let source_to_target: BTreeMap<NodeId, NodeId> = matches
        .iter()
        .map(|(target_id, source_id)| (*source_id, *target_id))
        .collect();
    let mut remap = BTreeMap::new();
    for (path, &source_id) in &source_paths {
        if let Some(&target_id) = source_to_target.get(&source_id) {
            remap.insert(path.clone(), path_of(target, target_id));
        }
    }
    remap
}

/// Clone a clip with its binding paths rewritten through
/// `path_remap` (only entries whose path actually changes are
/// rewritten; other bindings are preserved verbatim). Results are
/// cached per original clip.
pub fn clone_and_remap_clip(
    assets: &mut AssetLibrary,
    original: ClipId,
    path_remap: &BTreeMap<String, String>,
    clip_cache: &mut BTreeMap<ClipId, ClipId>,
) -> ClipId {
    if let Some(&cached) = clip_cache.get(&original) {
        return cached;
    }
    let source = assets.clips[original].clone();
    let mut bindings = source.bindings.clone();
    for binding in &mut bindings {
        if let Some(new_path) = path_remap.get(&binding.path) {
            if *new_path != binding.path {
                binding.path = new_path.clone();
            }
        }
    }
    let clone = Clip {
        name: format!("{}{CLONE_SUFFIX}", source.name),
        bindings,
    };
    let new_id = assets.clips.len();
    assets.clips.push(clone);
    clip_cache.insert(original, new_id);
    new_id
}

/// Clone a controller (and, for an override controller, its base
/// first) with all motions' clips remapped. Results are cached per
/// original controller; the clip cache is shared with the caller.
pub fn clone_and_remap_controller(
    assets: &mut AssetLibrary,
    original: ControllerId,
    path_remap: &BTreeMap<String, String>,
    clip_cache: &mut BTreeMap<ClipId, ClipId>,
    controller_cache: &mut BTreeMap<ControllerId, ControllerId>,
) -> ControllerId {
    if let Some(&cached) = controller_cache.get(&original) {
        return cached;
    }
    let source = assets.controllers[original].clone();
    let kind = match &source.kind {
        ControllerKind::Base { layers } => {
            let mut layers: Vec<Layer> = layers.clone();
            for layer in &mut layers {
                remap_state_machine(&mut layer.state_machine, assets, path_remap, clip_cache);
            }
            ControllerKind::Base { layers }
        }
        ControllerKind::Override { base, overrides } => {
            let new_base =
                clone_and_remap_controller(assets, *base, path_remap, clip_cache, controller_cache);
            let mut new_overrides: Vec<(ClipId, Option<ClipId>)> =
                Vec::with_capacity(overrides.len());
            for &(key, value) in overrides {
                let new_key = clip_cache.get(&key).copied().unwrap_or(key);
                let new_value =
                    value.map(|clip| clone_and_remap_clip(assets, clip, path_remap, clip_cache));
                new_overrides.push((new_key, new_value));
            }
            ControllerKind::Override {
                base: new_base,
                overrides: new_overrides,
            }
        }
    };
    let clone = Controller {
        name: format!("{}{CLONE_SUFFIX}", source.name),
        kind,
    };
    let new_id = assets.controllers.len();
    assets.controllers.push(clone);
    controller_cache.insert(original, new_id);
    new_id
}

fn remap_state_machine(
    machine: &mut StateMachine,
    assets: &mut AssetLibrary,
    path_remap: &BTreeMap<String, String>,
    clip_cache: &mut BTreeMap<ClipId, ClipId>,
) {
    for state in &mut machine.states {
        if let Some(motion) = &mut state.motion {
            remap_motion(motion, assets, path_remap, clip_cache);
        }
    }
    for child in &mut machine.children {
        remap_state_machine(child, assets, path_remap, clip_cache);
    }
}

fn remap_motion(
    motion: &mut Motion,
    assets: &mut AssetLibrary,
    path_remap: &BTreeMap<String, String>,
    clip_cache: &mut BTreeMap<ClipId, ClipId>,
) {
    match motion {
        Motion::Clip(clip) => {
            *clip = clone_and_remap_clip(assets, *clip, path_remap, clip_cache);
        }
        Motion::BlendTree { children } => {
            for child in children {
                remap_motion(child, assets, path_remap, clip_cache);
            }
        }
    }
}

/// Adapt the controllers referenced by copied animator components.
/// If no path in the remap actually changes, nothing is cloned and
/// the count is zero — the mechanism's early-out. Returns how many
/// animator components received a cloned controller.
pub fn adapt_copied_animation_controllers(
    target: &mut Scene,
    assets: &mut AssetLibrary,
    copied_instances: &[(NodeId, usize, bool)],
    path_remap: &BTreeMap<String, String>,
) -> usize {
    if !path_remap.iter().any(|(from, to)| from != to) {
        return 0;
    }
    let mut clip_cache: BTreeMap<ClipId, ClipId> = BTreeMap::new();
    let mut controller_cache: BTreeMap<ControllerId, ControllerId> = BTreeMap::new();
    let mut adapted = 0usize;
    for &(node_id, component_index, _) in copied_instances {
        let controller = match &target.nodes[node_id].components[component_index] {
            Component::Animator(animator) => animator.controller,
            _ => None,
        };
        let Some(controller) = controller else {
            continue;
        };
        let cloned = clone_and_remap_controller(
            assets,
            controller,
            path_remap,
            &mut clip_cache,
            &mut controller_cache,
        );
        if cloned != controller {
            if let Component::Animator(animator) =
                &mut target.nodes[node_id].components[component_index]
            {
                animator.controller = Some(cloned);
            }
            adapted += 1;
        }
    }
    adapted
}
