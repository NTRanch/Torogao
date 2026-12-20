//! Humanoid autofix binding (SPEC §10): the source mapping
//! comes from the source file's `VRMC_vrm` humanoid bones, the
//! target's automatic mapping from the `torogao-vrm` bone
//! crosswalk resolved against target node names, and the core's
//! scored claim pass does the rest.

use std::collections::HashSet;

use crate::{AutofixResult, HumanEntry, build_valid_human_mapping};
use serde_json::Value;

use torogao_vrm::glb::GlbFile;

/// The source humanoid mapping: one entry per `VRMC_vrm`
/// humanoid bone, its bone name being the name of the node the
/// bone binds in the source file.
pub fn source_human_mapping(glb: &GlbFile) -> Vec<HumanEntry> {
    let mut entries = Vec::new();
    let bones = glb
        .json
        .get("extensions")
        .and_then(|extensions| extensions.get("VRMC_vrm"))
        .and_then(|vrm| vrm.get("humanoid"))
        .and_then(|humanoid| humanoid.get("humanBones"))
        .and_then(Value::as_object);
    if let Some(bones) = bones {
        for (human_name, bone) in bones {
            let node_index = bone.get("node").and_then(Value::as_u64).unwrap_or(0) as usize;
            let bone_name = glb
                .json
                .get("nodes")
                .and_then(Value::as_array)
                .and_then(|nodes| nodes.get(node_index))
                .and_then(|node| node.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            entries.push(HumanEntry::new(human_name, &bone_name));
        }
    }
    entries
}

/// Every node name in the file: the target skeleton, for
/// autofix purposes.
pub fn skeleton_names(glb: &GlbFile) -> HashSet<String> {
    glb.json
        .get("nodes")
        .and_then(Value::as_array)
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| node.get("name"))
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The target's automatic mapping: for each VRM humanoid bone
/// name, the target node named either by that VRM name or by
/// its torogao-humanoid/1 counterpart in the `torogao-vrm`
/// crosswalk, when such a node exists.
pub fn automatic_mapping(glb: &GlbFile) -> Vec<HumanEntry> {
    let names = skeleton_names(glb);
    let mut entries = Vec::new();
    for def in torogao_vrm::bones::BONE_DEFS {
        let vrm_name = def.vrm;
        let candidate = [vrm_name, def.torogao]
            .into_iter()
            .find(|candidate| names.contains(*candidate));
        if let Some(candidate) = candidate {
            entries.push(HumanEntry::new(vrm_name, candidate));
        }
    }
    entries
}

/// Run the core's humanoid autofix for a GLB pair: build a
/// valid mapping for the target skeleton from the source's VRM
/// humanoid mapping, falling back to the crosswalk-derived
/// automatic mapping.
pub fn autofix_humanoid(source: &GlbFile, target: &GlbFile) -> AutofixResult {
    build_valid_human_mapping(
        &source_human_mapping(source),
        &automatic_mapping(target),
        &skeleton_names(target),
    )
}
