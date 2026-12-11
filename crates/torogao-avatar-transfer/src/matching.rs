//! Hierarchy matching: transform-path maps, exact-path matching
//! with a unique-name fallback, adding missing objects, and
//! removing extra objects with rig protection.
//!
//! A node's transform path is its chain of names below the root,
//! joined with `/`; the root's own path is `""`. Paths are the
//! identity the whole transfer keys on.

use crate::model::{Component, Node, NodeId, PathMap, Scene};
use std::collections::{BTreeMap, HashSet};

/// Matches are keyed by target node, valued by source node.
pub type Matches = BTreeMap<NodeId, NodeId>;

/// Build the path map of a scene by a pre-order walk in child
/// order. If two nodes share one path (duplicate sibling names),
/// the later visit overwrites the earlier entry — the same
/// resolution the mechanism's dictionary assignment produces.
pub fn build_path_map(scene: &Scene) -> PathMap {
    let mut map = PathMap::new();
    // Explicit stack, children pushed in reverse so visits happen
    // in child order; depth is bounded by the node count, which
    // validation capped before any transfer runs.
    let mut stack: Vec<(NodeId, String)> = vec![(0, String::new())];
    while let Some((id, path)) = stack.pop() {
        map.insert(path.clone(), id);
        let node = &scene.nodes[id];
        for &child in node.children.iter().rev() {
            let child_path = if path.is_empty() {
                node_child_name(scene, child)
            } else {
                format!("{path}/{}", node_child_name(scene, child))
            };
            stack.push((child, child_path));
        }
    }
    map
}

fn node_child_name(scene: &Scene, child: NodeId) -> String {
    scene.nodes[child].name.clone()
}

/// The transform path of one node relative to the scene root.
pub fn path_of(scene: &Scene, mut node: NodeId) -> String {
    let mut names: Vec<&str> = Vec::new();
    while node != 0 {
        names.push(&scene.nodes[node].name);
        node = scene.nodes[node]
            .parent
            .expect("validated scene: non-root node has a parent");
    }
    names.reverse();
    names.join("/")
}

/// Match target nodes to source nodes. Pass 1 matches identical
/// paths. Pass 2 matches by name, but only for names that occur
/// exactly once among the still-unmatched sources and exactly once
/// among the still-unmatched targets — an ambiguous name matches
/// nothing.
pub fn build_matches(
    source: &Scene,
    target: &Scene,
    source_paths: &PathMap,
    target_paths: &PathMap,
) -> Matches {
    let mut matches = Matches::new();
    let mut matched_sources: HashSet<NodeId> = HashSet::new();
    for (path, &target_id) in target_paths {
        if let Some(&source_id) = source_paths.get(path) {
            matches.insert(target_id, source_id);
            matched_sources.insert(source_id);
        }
    }
    let unique_sources = unique_unmatched_names(source, source_paths, &matched_sources);
    let matched_targets: HashSet<NodeId> = matches.keys().copied().collect();
    let unique_targets = unique_unmatched_names(target, target_paths, &matched_targets);
    for (name, target_id) in &unique_targets {
        if let Some(&source_id) = unique_sources.get(name) {
            matches.insert(*target_id, source_id);
        }
    }
    matches
}

/// Names occurring exactly once among the nodes not yet matched,
/// mapped to their node.
fn unique_unmatched_names(
    scene: &Scene,
    paths: &PathMap,
    matched: &HashSet<NodeId>,
) -> BTreeMap<String, NodeId> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut single: BTreeMap<String, NodeId> = BTreeMap::new();
    for &id in paths.values() {
        if matched.contains(&id) {
            continue;
        }
        let name = &scene.nodes[id].name;
        let count = counts.entry(name.clone()).or_insert(0);
        *count += 1;
        single.insert(name.clone(), id);
    }
    single.retain(|name, _| counts.get(name) == Some(&1));
    single
}

/// Collect the rig transforms of a scene: every skinned renderer's
/// root bone and bones, each with all its ancestors up to and
/// including the root. These nodes (and only these, plus matched
/// nodes and the root) survive extra-object removal.
pub fn collect_rig_transforms(scene: &Scene) -> HashSet<NodeId> {
    let mut protected: HashSet<NodeId> = HashSet::new();
    for node in &scene.nodes {
        for component in &node.components {
            if let Component::SkinnedMeshRenderer(renderer) = component {
                if let Some(root_bone) = renderer.root_bone {
                    add_with_ancestors(scene, root_bone, &mut protected);
                }
                for bone in renderer.bones.iter().flatten() {
                    add_with_ancestors(scene, *bone, &mut protected);
                }
            }
        }
    }
    protected
}

fn add_with_ancestors(scene: &Scene, mut node: NodeId, protected: &mut HashSet<NodeId>) {
    loop {
        protected.insert(node);
        if node == 0 {
            break;
        }
        node = scene.nodes[node]
            .parent
            .expect("validated scene: non-root node has a parent");
    }
}

/// Remove every target node that is neither matched, nor the root,
/// nor rig-protected. Removal is by topmost extra node: an extra
/// node's whole subtree goes with it, including any matched or
/// protected descendants (the caller rebuilds matches afterwards,
/// exactly as the mechanism does). References from surviving
/// components to removed nodes are nulled, the way a destroyed
/// object's references read as null. Returns the number of nodes
/// removed.
pub fn remove_extra_objects(scene: &mut Scene, matches: &Matches) -> usize {
    let protected = collect_rig_transforms(scene);
    let matched: HashSet<NodeId> = matches.keys().copied().collect();
    let is_extra =
        |id: NodeId| -> bool { id != 0 && !matched.contains(&id) && !protected.contains(&id) };
    let mut removed: HashSet<NodeId> = HashSet::new();
    for id in 0..scene.nodes.len() {
        if !is_extra(id) {
            continue;
        }
        let parent_is_extra = scene.nodes[id].parent.is_some_and(is_extra);
        if !parent_is_extra {
            collect_subtree(scene, id, &mut removed);
        }
    }
    if removed.is_empty() {
        return 0;
    }
    let count = removed.len();
    rebuild_without(scene, &removed);
    count
}

fn collect_subtree(scene: &Scene, root: NodeId, out: &mut HashSet<NodeId>) {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        out.insert(id);
        stack.extend(scene.nodes[id].children.iter().copied());
    }
}

/// Rebuild the arena without `removed`, remapping node indices and
/// every node reference inside surviving components. References to
/// removed nodes become unbound (`None` / [`RefValue::None`]).
fn rebuild_without(scene: &mut Scene, removed: &HashSet<NodeId>) {
    let mut remap: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    let mut nodes: Vec<Node> = Vec::with_capacity(scene.nodes.len() - removed.len());
    for (old_id, node) in scene.nodes.iter().enumerate() {
        if removed.contains(&old_id) {
            continue;
        }
        let new_id = nodes.len();
        remap.insert(old_id, new_id);
        let mut node = node.clone();
        node.parent = node.parent.and_then(|parent| remap.get(&parent).copied());
        node.children.retain(|child| !removed.contains(child));
        nodes.push(node);
    }
    // Children were retained by old id; translate them now that the
    // full remap is known.
    for node in &mut nodes {
        node.children = node
            .children
            .iter()
            .map(|child| remap[child])
            .collect::<Vec<NodeId>>();
    }
    for node in &mut nodes {
        for component in &mut node.components {
            remap_component_nodes(component, &remap);
        }
    }
    scene.nodes = nodes;
}

fn remap_component_nodes(component: &mut Component, remap: &BTreeMap<NodeId, NodeId>) {
    use crate::model::RefValue;
    match component {
        Component::SkinnedMeshRenderer(renderer) => {
            renderer.root_bone = renderer
                .root_bone
                .and_then(|bone| remap.get(&bone).copied());
            for bone in &mut renderer.bones {
                *bone = bone.and_then(|bone| remap.get(&bone).copied());
            }
        }
        Component::Generic(generic) => {
            for (_, value) in &mut generic.fields {
                match value {
                    RefValue::Node(node) | RefValue::GameObject(node) => match remap.get(node) {
                        Some(&new_id) => *node = new_id,
                        None => *value = RefValue::None,
                    },
                    RefValue::Component(reference) => match remap.get(&reference.node) {
                        Some(&new_id) => reference.node = new_id,
                        None => *value = RefValue::None,
                    },
                    RefValue::None | RefValue::Asset(_) => {}
                }
            }
        }
        _ => {}
    }
}

/// Add target objects for source nodes that have no match, when
/// their parent does. Source paths are processed parents-first;
/// ties break by path so the order is deterministic (the
/// mechanism's own order at equal depth is dictionary order, which
/// no parity fixture depends on). A created node copies the source
/// node's local transform, layer, static flag and tag, starts
/// active (the main transfer loop applies the source's active
/// state to matched pairs afterwards), and is registered in
/// `matches`. Returns the set of created target nodes.
pub fn add_missing_objects(
    source: &Scene,
    target: &mut Scene,
    matches: &mut Matches,
) -> HashSet<NodeId> {
    let source_paths = build_path_map(source);
    let mut ordered: Vec<(&String, &NodeId)> = source_paths.iter().collect();
    ordered.sort_by(|a, b| {
        let depth_a = a.0.matches('/').count();
        let depth_b = b.0.matches('/').count();
        depth_a.cmp(&depth_b).then_with(|| a.0.cmp(b.0))
    });
    let mut source_to_target: BTreeMap<NodeId, NodeId> = matches
        .iter()
        .map(|(target_id, source_id)| (*source_id, *target_id))
        .collect();
    let mut created: HashSet<NodeId> = HashSet::new();
    for (path, &source_id) in ordered {
        if path.is_empty() || source_to_target.contains_key(&source_id) {
            continue;
        }
        let source_node = &source.nodes[source_id];
        let Some(parent_source) = source_node.parent else {
            continue;
        };
        let Some(&parent_target) = source_to_target.get(&parent_source) else {
            continue;
        };
        let mut node = Node::new(&source_node.name);
        node.transform = source_node.transform;
        node.layer = source_node.layer;
        node.is_static = source_node.is_static;
        node.tag = source_node.tag.clone();
        let new_id = target.add_node(parent_target, node);
        matches.insert(new_id, source_id);
        source_to_target.insert(source_id, new_id);
        created.insert(new_id);
    }
    created
}
