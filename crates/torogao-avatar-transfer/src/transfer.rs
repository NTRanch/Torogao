//! The transfer pipeline: the stages in the mechanism's order,
//! over a validated source scene, target scene and asset library.
//!
//! 1. Build both path maps and the matches.
//! 2. Optionally remove extra target objects (rig-protected), then
//!    rebuild the target path map and the matches.
//! 3. Optionally add missing objects, registering new matches.
//! 4. Main loop, in target path order: per node, optionally remove
//!    missing-script components; for matched pairs, optionally
//!    copy the transform (the root copies scale only), the active
//!    state, and the components.
//! 5. Optionally count (rather than remove) missing components.
//! 6. Second loop over matched pairs: optionally copy renderer
//!    materials and blendshape weights.
//! 7. Optionally (whenever components were copied) remap copied
//!    references, then adapt copied animation controllers.
//!
//! A rejected validation leaves the target untouched: both scenes
//! and the library are validated before any mutation.

use crate::animation::{adapt_copied_animation_controllers, build_path_remap};
use crate::components::{
    copy_blendshape_weights, copy_components, copy_renderer_data, count_missing_components,
    remap_copied_references, remove_missing_components,
};
use crate::error::TransferError;
use crate::matching::{add_missing_objects, build_matches, build_path_map};
use crate::model::{AssetLibrary, NodeId, Scene, validate_library};
use std::collections::BTreeMap;

/// Transfer switches, mirroring the mechanism's option set.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferOptions {
    /// Copy local transforms for matched pairs (root: scale only).
    pub copy_transforms: bool,
    /// Add target objects for unmatched source nodes.
    pub add_extra_objects: bool,
    /// Remove unmatched, unprotected target objects.
    pub remove_extra_objects: bool,
    /// Copy components for matched pairs.
    pub copy_components: bool,
    /// Copy the active state for matched pairs.
    pub copy_active_state: bool,
    /// Copy renderer materials (second loop).
    pub copy_materials: bool,
    /// Copy blendshape weights by name (second loop).
    pub copy_blendshapes: bool,
    /// Count missing-script components instead of removing them.
    pub copy_missing_components: bool,
    /// Remove extra target components during component copy.
    pub remove_extra_components: bool,
    /// Path of the source model file, for the geometry filter.
    /// Empty disables the filter.
    pub source_fbx_path: String,
}

impl Default for TransferOptions {
    /// The mechanism's defaults: everything on except
    /// count-missing mode and extra-component removal.
    fn default() -> Self {
        TransferOptions {
            copy_transforms: true,
            add_extra_objects: true,
            remove_extra_objects: true,
            copy_components: true,
            copy_active_state: true,
            copy_materials: true,
            copy_blendshapes: true,
            copy_missing_components: false,
            remove_extra_components: false,
            source_fbx_path: String::new(),
        }
    }
}

/// Counts of everything the transfer did, in the mechanism's own
/// accounting categories.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransferReport {
    /// Extra target objects removed.
    pub objects_removed: usize,
    /// Missing objects added.
    pub objects_added: usize,
    /// Transforms copied.
    pub transforms_copied: usize,
    /// Components pasted.
    pub components_copied: usize,
    /// Extra components removed.
    pub components_removed: usize,
    /// Nodes whose renderer materials were copied.
    pub renderer_data_copied: usize,
    /// Blendshape weights copied.
    pub blendshape_weights_copied: usize,
    /// Missing-script components removed.
    pub missing_components_removed: usize,
    /// Missing-script components counted (count-only mode).
    pub missing_components_counted: usize,
    /// Animator components given a cloned, path-remapped controller.
    pub controllers_adapted: usize,
}

/// Run the transfer: migrate `source`'s configuration onto
/// `target`, drawing assets from (and appending clones to)
/// `assets`.
pub fn apply_transfer(
    source: &Scene,
    target: &mut Scene,
    assets: &mut AssetLibrary,
    options: &TransferOptions,
) -> Result<TransferReport, TransferError> {
    source.validate(assets)?;
    target.validate(assets)?;
    validate_library(assets)?;
    let mut report = TransferReport::default();
    let source_paths = build_path_map(source);
    let mut target_paths = build_path_map(target);
    let mut matches = build_matches(source, target, &source_paths, &target_paths);
    if options.remove_extra_objects {
        report.objects_removed = crate::matching::remove_extra_objects(target, &matches);
        target_paths = build_path_map(target);
        matches = build_matches(source, target, &source_paths, &target_paths);
    }
    let mut new_nodes = Default::default();
    if options.add_extra_objects {
        new_nodes = add_missing_objects(source, target, &mut matches);
        report.objects_added = new_nodes.len();
        target_paths = build_path_map(target);
    }
    let mut copied_instances: Vec<(NodeId, usize, bool)> = Vec::new();
    transfer_main_loop(
        source,
        target,
        assets,
        options,
        &target_paths,
        &matches,
        &new_nodes,
        &mut copied_instances,
        &mut report,
    );
    if options.copy_components {
        let source_to_target: BTreeMap<NodeId, NodeId> =
            matches.iter().map(|(t, s)| (*s, *t)).collect();
        remap_copied_references(target, &copied_instances, &source_to_target);
        let path_remap = build_path_remap(source, target, &matches);
        report.controllers_adapted =
            adapt_copied_animation_controllers(target, assets, &copied_instances, &path_remap);
    }
    Ok(report)
}

/// Stages 4–6 of the pipeline (see the module docs). Iterating the
/// target path map (path order) keeps the loop deterministic; each
/// node's work is independent of the others.
#[allow(clippy::too_many_arguments)]
fn transfer_main_loop(
    source: &Scene,
    target: &mut Scene,
    assets: &AssetLibrary,
    options: &TransferOptions,
    target_paths: &crate::model::PathMap,
    matches: &crate::matching::Matches,
    new_nodes: &std::collections::HashSet<NodeId>,
    copied_instances: &mut Vec<(NodeId, usize, bool)>,
    report: &mut TransferReport,
) {
    let ordered_targets: Vec<NodeId> = target_paths.values().copied().collect();
    for target_id in ordered_targets {
        if options.copy_components && !options.copy_missing_components {
            report.missing_components_removed +=
                remove_missing_components(&mut target.nodes[target_id]);
        }
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        if options.copy_transforms {
            copy_transform(source, target, source_id, target_id);
            report.transforms_copied += 1;
        }
        if options.copy_active_state {
            target.nodes[target_id].active = source.nodes[source_id].active;
        }
        if options.copy_components {
            let outcome = copy_components(
                &source.nodes[source_id],
                &mut target.nodes[target_id],
                target_id,
                assets,
                options.remove_extra_components,
                new_nodes.contains(&target_id),
                &options.source_fbx_path,
                copied_instances,
            );
            report.components_copied += outcome.copied;
            report.components_removed += outcome.removed;
        }
    }
    if options.copy_components && options.copy_missing_components {
        report.missing_components_counted = target.nodes.iter().map(count_missing_components).sum();
    }
    for target_id in target_paths.values().copied().collect::<Vec<NodeId>>() {
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        if options.copy_materials
            && copy_renderer_data(&source.nodes[source_id], &mut target.nodes[target_id])
        {
            report.renderer_data_copied += 1;
        }
        if options.copy_blendshapes {
            report.blendshape_weights_copied += copy_blendshape_weights(
                &source.nodes[source_id],
                &mut target.nodes[target_id],
                assets,
            );
        }
    }
}

/// Copy one matched pair's transform. The root copies scale only —
/// its position and rotation belong to the target's placement.
fn copy_transform(source: &Scene, target: &mut Scene, source_id: NodeId, target_id: NodeId) {
    let source_transform = source.nodes[source_id].transform;
    let target_transform = &mut target.nodes[target_id].transform;
    if target_id == 0 {
        target_transform.scale = source_transform.scale;
    } else {
        *target_transform = source_transform;
    }
}
