//! TG-SCENE gate harness (not a shipped tool): loads a
//! census finding's `scene_specs` array through the
//! estate-scene-spec/1 receiver, reconciles the totals,
//! cross-checks every claimed resolution class against a
//! project inventory walked from disk, and proves
//! double-load determinism plus the set freeze hash.
//!
//! Usage: scene_spec_gate <specs.json> <inventory-root>
//! The report is one JSON object on stdout; any refusal or
//! mismatch exits non-zero with the reason on stderr.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use torogao_engine::scene_spec::{
    ProjectInventory, SceneKind, SceneSpec, count_set, freeze_hash_set, scene_spec_from_value,
    validate_resolutions,
};

fn fail(message: String) -> ExitCode {
    eprintln!("GATE FAIL: {message}");
    ExitCode::FAILURE
}

fn load_specs(path: &Path) -> Result<Vec<SceneSpec>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("specs file is not JSON: {e}"))?;
    let items = value
        .as_array()
        .ok_or_else(|| "specs file is not a JSON array".to_string())?;
    let mut specs = Vec::with_capacity(items.len());
    for item in items {
        specs.push(scene_spec_from_value(item).map_err(|e| e.to_string())?);
    }
    Ok(specs)
}

fn canonical_bytes(specs: &[SceneSpec]) -> String {
    let mut ordered: Vec<&SceneSpec> = specs.iter().collect();
    ordered.sort_by(|a, b| a.source.cmp(&b.source));
    let mut out = String::new();
    for spec in ordered {
        out.push_str(&spec.canonical_json());
        out.push('\n');
    }
    out
}

fn walk_inventory(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        return fail("usage: scene_spec_gate <specs.json> <inventory-root>".to_string());
    }
    let specs_path = Path::new(&args[1]);
    let inventory_root = Path::new(&args[2]);

    // Pass 1: parse + validate every document.
    let specs = match load_specs(specs_path) {
        Ok(specs) => specs,
        Err(message) => return fail(message),
    };
    let counts = count_set(&specs);

    // Ground truth: every claimed resolution class must
    // equal the class derived from the inventory on disk.
    let files = walk_inventory(inventory_root);
    let inventory = ProjectInventory::from_files(files);
    for spec in &specs {
        if let Err(error) = validate_resolutions(spec, &inventory) {
            return fail(error.to_string());
        }
    }

    // Determinism: a second, independent load of the same
    // file must canonicalise to the same bytes.
    let specs2 = match load_specs(specs_path) {
        Ok(specs) => specs,
        Err(message) => return fail(message),
    };
    let bytes1 = canonical_bytes(&specs);
    let bytes2 = canonical_bytes(&specs2);
    if bytes1 != bytes2 {
        return fail("double-load canonical serialisations differ".to_string());
    }
    let freeze = match freeze_hash_set(&specs) {
        Ok(hash) => hash,
        Err(error) => return fail(error.to_string()),
    };

    // Shape statistics the record cites.
    let mut scenes = 0usize;
    let mut resources = 0usize;
    let mut transforms = 0usize;
    let mut lowered = 0usize;
    let mut control_lowered = 0usize;
    let mut animation_lowered = 0usize;
    let mut parent_forward = 0usize;
    let mut max_properties = 0usize;
    let mut dangling: BTreeSet<String> = BTreeSet::new();
    // Per-type lowering coverage (the L-4 tranche's gate
    // table): [total, transform lowered, control-rect
    // lowered, animation-player lowered] per node type.
    let mut by_type: std::collections::BTreeMap<String, [usize; 4]> =
        std::collections::BTreeMap::new();
    for spec in &specs {
        match spec.kind {
            SceneKind::Scene => scenes += 1,
            SceneKind::Resource => resources += 1,
        }
        for node in &spec.nodes {
            if node.transform.is_some() {
                transforms += 1;
            }
            if node.lowered_transform().is_some() {
                lowered += 1;
            }
            if node.lowered_control_rect().is_some() {
                control_lowered += 1;
            }
            if node.lowered_animation_player().is_some() {
                animation_lowered += 1;
            }
            let entry = by_type
                .entry(node.node_type.clone().unwrap_or_else(|| "<none>".to_string()))
                .or_default();
            entry[0] += 1;
            entry[1] += usize::from(node.lowered_transform().is_some());
            entry[2] += usize::from(node.lowered_control_rect().is_some());
            entry[3] += usize::from(node.lowered_animation_player().is_some());
            if let Some(parent) = node.parent
                && parent > node.index
            {
                parent_forward += 1;
            }
            max_properties = max_properties.max(node.properties.len());
        }
        for ext in &spec.ext_resources {
            if ext.resolution == torogao_engine::scene_spec::Resolution::Dangling
                && let Some(path) = &ext.path
            {
                dangling.insert(path.clone());
            }
        }
    }

    let resolutions: serde_json::Map<String, serde_json::Value> = counts
        .resolutions
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::from(*v)))
        .collect();
    let report = serde_json::json!({
        "documents": counts.documents,
        "scenes": scenes,
        "resources": resources,
        "nodes": counts.nodes,
        "node_types": counts.node_types.len(),
        "scene_scripts": counts.scene_scripts.len(),
        "script_attachments": counts.script_attachments,
        "detached_nodes": counts.detached_nodes,
        "ext_resources": counts.ext_resources,
        "resolutions": resolutions,
        "dangling_paths": dangling.len(),
        "inventory_files": inventory.len(),
        "resolutions_validated": true,
        "transform_blocks": transforms,
        "transforms_lowered": lowered,
        "control_rects_lowered": control_lowered,
        "animation_players_lowered": animation_lowered,
        "lowering_by_type": by_type.iter().map(|(t, c)| {
            (t.clone(), serde_json::json!({
                "total": c[0],
                "transform": c[1],
                "control_rect": c[2],
                "animation_player": c[3],
            }))
        }).collect::<serde_json::Map<String, serde_json::Value>>(),
        "parent_forward_refs": parent_forward,
        "max_properties_per_node": max_properties,
        "canonical_bytes": bytes1.len(),
        "determinism": "byte-identical",
        "freeze_sha256": freeze,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("the report serialises")
    );
    ExitCode::SUCCESS
}
