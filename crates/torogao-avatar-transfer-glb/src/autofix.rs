//! Humanoid autofix binding (SPEC §10): the source mapping
//! comes from the source file's `VRMC_vrm` humanoid bones, the
//! target's automatic mapping from the `torogao-vrm` bone
//! crosswalk resolved against target node names, and the core's
//! scored claim pass does the rest. The binding works on the
//! GLB documents directly — node names are all it needs.

use torogao_avatar_transfer::humanoid::{
    HumanBoneEntry, HumanLimit, MappingOutcome, build_valid_human_mapping,
};
use torogao_vrm::bones::BONE_DEFS;
use torogao_vrm::glb::GlbFile;

/// The source humanoid mapping: one entry per `VRMC_vrm`
/// humanoid bone, its bone name being the name of the node the
/// bone binds in the source file. Bone limits are not part of
/// the VRM declaration, so entries carry the core's default
/// limit (the seat-era binding invented ±180° defaults here;
/// nothing in the binding consumes limits, and the core's
/// default is the honest value).
pub fn source_human_mapping(glb: &GlbFile) -> Vec<HumanBoneEntry> {
    let mut entries = Vec::new();
    let bones = glb
        .json
        .get("extensions")
        .and_then(|extensions| extensions.get("VRMC_vrm"))
        .and_then(|vrm| vrm.get("humanoid"))
        .and_then(|humanoid| humanoid.get("humanBones"))
        .and_then(|bones| bones.as_object());
    if let Some(bones) = bones {
        for (human_name, bone) in bones {
            let node_index = bone.get("node").and_then(|n| n.as_u64()).unwrap_or(0) as usize;
            let bone_name = glb
                .json
                .get("nodes")
                .and_then(|nodes| nodes.as_array())
                .and_then(|nodes| nodes.get(node_index))
                .and_then(|node| node.get("name"))
                .and_then(|name| name.as_str())
                .unwrap_or_default()
                .to_string();
            entries.push(HumanBoneEntry {
                human_name: human_name.clone(),
                bone_name,
                limit: HumanLimit::default(),
            });
        }
    }
    entries
}

/// Every node name in the file: the target skeleton, for
/// autofix purposes.
pub fn skeleton_names(glb: &GlbFile) -> Vec<String> {
    glb.json
        .get("nodes")
        .and_then(|nodes| nodes.as_array())
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|node| node.get("name"))
                .filter_map(|name| name.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The target's automatic mapping: for each VRM humanoid bone
/// name, the target node named either by that VRM name or by
/// its torogao-humanoid/1 counterpart in the `torogao-vrm`
/// crosswalk, when such a node exists.
pub fn automatic_mapping(glb: &GlbFile) -> Vec<HumanBoneEntry> {
    let names = skeleton_names(glb);
    let mut entries = Vec::new();
    for def in BONE_DEFS {
        let candidate = [def.vrm, def.torogao]
            .into_iter()
            .find(|candidate| names.iter().any(|name| name == candidate));
        if let Some(candidate) = candidate {
            entries.push(HumanBoneEntry {
                human_name: def.vrm.to_string(),
                bone_name: candidate.to_string(),
                limit: HumanLimit::default(),
            });
        }
    }
    entries
}

/// Run the core's humanoid autofix for a GLB pair: build a
/// valid mapping for the target skeleton from the source's VRM
/// humanoid mapping, falling back to the crosswalk-derived
/// automatic mapping. (The core's validator takes the target
/// skeleton names and a fallback name list; the binding has
/// one name set — the target file's node names — and passes
/// it for both, the seat-era form.)
pub fn autofix_humanoid(source: &GlbFile, target: &GlbFile) -> MappingOutcome {
    let names = skeleton_names(target);
    build_valid_human_mapping(
        &source_human_mapping(source),
        &automatic_mapping(target),
        &names,
        &names,
    )
}
