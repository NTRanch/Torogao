//! The live scene tree: an arena of nodes instantiated from a
//! scene definition, with NodePath lookup, groups, and a
//! property bag per node.
//!
//! Instantiation is bounded and total: a scene that instances
//! itself (directly or through a chain) is refused at the
//! depth bound, a node whose parent path does not resolve is
//! refused, and an instanced scene the registry cannot provide
//! is refused — each as a named [`SceneError`], never a panic
//! and never a partial tree handed back as success.

use std::collections::{BTreeMap, BTreeSet};

use crate::registry::Registry;
use crate::scene::SceneDef;
use crate::value::Value;

/// The largest scene-instancing depth. Godot refuses recursive
/// instancing; this core refuses at an explicit bound so the
/// refusal is a contract, not a stack overflow.
pub const MAX_INSTANCE_DEPTH: usize = 32;

/// A node handle in a [`SceneTree`].
pub type NodeId = usize;

/// A runtime failure in the scene core.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneError {
    /// A node path did not resolve.
    NodeNotFound { path: String },
    /// A scene-instancing chain exceeded the depth bound.
    InstanceDepth { path: String },
    /// A definition is malformed for runtime use.
    Definition { message: String },
    /// A resource the registry was asked for is absent.
    ResourceMissing { path: String },
    /// A signal connection could not be bound or made.
    Signal { message: String },
    /// An animation could not be bound or played.
    Animation { message: String },
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SceneError::NodeNotFound { path } => write!(f, "node not found: {path}"),
            SceneError::InstanceDepth { path } => {
                write!(f, "scene instancing depth bound hit at {path}")
            }
            SceneError::Definition { message } => write!(f, "definition error: {message}"),
            SceneError::ResourceMissing { path } => write!(f, "resource missing: {path}"),
            SceneError::Signal { message } => write!(f, "signal error: {message}"),
            SceneError::Animation { message } => write!(f, "animation error: {message}"),
        }
    }
}

impl std::error::Error for SceneError {}

/// One live node.
#[derive(Clone, Debug)]
pub struct LiveNode {
    pub name: String,
    pub type_name: String,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub props: BTreeMap<String, Value>,
    pub groups: BTreeSet<String>,
    /// True when this node is the root of an instantiated scene.
    pub instance_root: bool,
}

/// A live scene tree.
#[derive(Clone, Debug, Default)]
pub struct SceneTree {
    nodes: Vec<Option<LiveNode>>,
    root: Option<NodeId>,
    /// Scene definitions interned by instantiation, in first-
    /// use order. `node_def[i]` is the index of the definition
    /// that declared node `i` — a node's resource references
    /// (SubResource / ExtResource ids) only resolve against
    /// their own definition, so consumers like animation
    /// binding need this provenance once instances nest.
    defs: Vec<SceneDef>,
    node_def: Vec<Option<usize>>,
}

impl SceneTree {
    pub fn new() -> SceneTree {
        SceneTree::default()
    }

    pub fn root(&self) -> Option<NodeId> {
        self.root
    }

    pub fn node(&self, id: NodeId) -> Option<&LiveNode> {
        self.nodes.get(id).and_then(|n| n.as_ref())
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut LiveNode> {
        self.nodes.get_mut(id).and_then(|n| n.as_mut())
    }

    /// The number of live nodes.
    pub fn len(&self) -> usize {
        self.nodes.iter().filter(|n| n.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn alloc(&mut self, node: LiveNode) -> NodeId {
        self.nodes.push(Some(node));
        self.node_def.push(None);
        self.nodes.len() - 1
    }

    /// Intern a scene definition, returning its index.
    fn intern_def(&mut self, def: &SceneDef) -> usize {
        if let Some(idx) = self.defs.iter().position(|d| d == def) {
            return idx;
        }
        self.defs.push(def.clone());
        self.defs.len() - 1
    }

    /// Record which interned definition declared `id`.
    fn stamp_def(&mut self, id: NodeId, def_idx: usize) {
        if let Some(slot) = self.node_def.get_mut(id) {
            *slot = Some(def_idx);
        }
    }

    /// The scene definition that declared node `id`, when the
    /// node came from an instantiation (runtime-created nodes
    /// have none). Resource references in the node's
    /// properties resolve against this definition.
    pub fn def_for_node(&self, id: NodeId) -> Option<&SceneDef> {
        self.node_def
            .get(id)
            .copied()
            .flatten()
            .and_then(|idx| self.defs.get(idx))
    }

    /// Instantiate a scene definition as this tree's root.
    /// The tree must be empty.
    pub fn instantiate(
        &mut self,
        def: &SceneDef,
        registry: &Registry,
    ) -> Result<NodeId, SceneError> {
        if self.root.is_some() {
            return Err(SceneError::Definition {
                message: "tree already has a root".to_string(),
            });
        }
        let root = build_subtree(self, def, registry, 0, None)?;
        self.root = Some(root);
        Ok(root)
    }

    /// The root-relative path of a node (`.` for the root,
    /// `A/B` below it) — the form scene files write.
    pub fn path_of(&self, id: NodeId) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        let mut current = id;
        loop {
            let node = self.node(current)?;
            if node.parent.is_none() {
                break;
            }
            parts.push(node.name.as_str());
            current = node.parent?;
        }
        parts.reverse();
        if parts.is_empty() {
            Some(".".to_string())
        } else {
            Some(parts.join("/"))
        }
    }

    /// Resolve a scene-relative path from the root.
    pub fn get_node(&self, path: &str) -> Option<NodeId> {
        let root = self.root?;
        self.get_node_from(root, path)
    }

    /// Resolve `path` relative to `base`: `.` is the base
    /// itself, `..` its parent, name segments descend.
    pub fn get_node_from(&self, base: NodeId, path: &str) -> Option<NodeId> {
        if path.is_empty() || path == "." {
            return self.node(base).map(|_| base);
        }
        let mut current = base;
        for segment in path.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    current = self.node(current)?.parent?;
                }
                name => {
                    let node = self.node(current)?;
                    let mut found = None;
                    for child in &node.children {
                        if let Some(child_node) = self.node(*child) {
                            if child_node.name == name {
                                found = Some(*child);
                                break;
                            }
                        }
                    }
                    current = found?;
                }
            }
        }
        Some(current)
    }

    /// Create a node at runtime under `parent` (the script-side
    /// `add_child` shape).
    pub fn create_node(
        &mut self,
        parent: NodeId,
        name: &str,
        type_name: &str,
    ) -> Result<NodeId, SceneError> {
        if self.node(parent).is_none() {
            return Err(SceneError::NodeNotFound {
                path: format!("#{parent}"),
            });
        }
        let id = self.alloc(LiveNode {
            name: name.to_string(),
            type_name: type_name.to_string(),
            parent: Some(parent),
            children: Vec::new(),
            props: BTreeMap::new(),
            groups: BTreeSet::new(),
            instance_root: false,
        });
        if let Some(p) = self.node_mut(parent) {
            p.children.push(id);
        }
        Ok(id)
    }

    /// Remove a node and its whole subtree.
    pub fn remove_node(&mut self, id: NodeId) {
        let Some(node) = self.node(id).cloned() else {
            return;
        };
        if let Some(parent) = node.parent {
            if let Some(p) = self.node_mut(parent) {
                p.children.retain(|c| *c != id);
            }
        }
        if self.root == Some(id) {
            self.root = None;
        }
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(slot) = self.nodes.get_mut(current) {
                if let Some(taken) = slot.take() {
                    stack.extend(taken.children.iter().copied());
                }
            }
        }
    }

    /// Every live node in `group`, in arena order.
    pub fn nodes_in_group(&self, group: &str) -> Vec<NodeId> {
        let mut out = Vec::new();
        for (id, slot) in self.nodes.iter().enumerate() {
            if let Some(node) = slot {
                if node.groups.contains(group) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// A node's property, when set.
    pub fn get_prop(&self, id: NodeId, key: &str) -> Option<&Value> {
        self.node(id)?.props.get(key)
    }

    /// Set a node's property.
    pub fn set_prop(&mut self, id: NodeId, key: &str, value: Value) -> Result<(), SceneError> {
        match self.node_mut(id) {
            Some(node) => {
                node.props.insert(key.to_string(), value);
                Ok(())
            }
            None => Err(SceneError::NodeNotFound {
                path: format!("#{id}"),
            }),
        }
    }

    /// Set a property addressed as `property` or
    /// `property:sub` (a component of a vector/colour value),
    /// the form animation track paths use.
    pub fn set_prop_path(
        &mut self,
        id: NodeId,
        property: &str,
        sub: Option<&str>,
        value: Value,
    ) -> Result<(), SceneError> {
        let Some(sub) = sub else {
            return self.set_prop(id, property, value);
        };
        let current =
            self.get_prop(id, property)
                .cloned()
                .ok_or_else(|| SceneError::NodeNotFound {
                    path: format!("#{id}:{property}"),
                })?;
        let component = value.as_f64().ok_or_else(|| SceneError::Definition {
            message: format!("sub-property {property}:{sub} needs a numeric value"),
        })?;
        let updated = match current {
            Value::Vector2(mut v) => {
                match sub {
                    "x" => v.x = component,
                    "y" => v.y = component,
                    other => {
                        return Err(SceneError::Definition {
                            message: format!("Vector2 has no component {other:?}"),
                        });
                    }
                }
                Value::Vector2(v)
            }
            Value::Vector3(mut v) => {
                match sub {
                    "x" => v[0] = component,
                    "y" => v[1] = component,
                    "z" => v[2] = component,
                    other => {
                        return Err(SceneError::Definition {
                            message: format!("Vector3 has no component {other:?}"),
                        });
                    }
                }
                Value::Vector3(v)
            }
            Value::Vector4(mut v) => {
                match sub {
                    "x" => v[0] = component,
                    "y" => v[1] = component,
                    "z" => v[2] = component,
                    "w" => v[3] = component,
                    other => {
                        return Err(SceneError::Definition {
                            message: format!("Vector4 has no component {other:?}"),
                        });
                    }
                }
                Value::Vector4(v)
            }
            Value::Colour(mut c) => {
                match sub {
                    "r" => c.r = component,
                    "g" => c.g = component,
                    "b" => c.b = component,
                    "a" => c.a = component,
                    other => {
                        return Err(SceneError::Definition {
                            message: format!("Color has no component {other:?}"),
                        });
                    }
                }
                Value::Colour(c)
            }
            other => {
                return Err(SceneError::Definition {
                    message: format!(
                        "property {property} of shape {other:?} has no sub-components"
                    ),
                });
            }
        };
        self.set_prop(id, property, updated)
    }
}

/// Build one scene definition's nodes into `tree`, under
/// `anchor` (None for a fresh root). Returns the subtree root.
fn build_subtree(
    tree: &mut SceneTree,
    def: &SceneDef,
    registry: &Registry,
    depth: usize,
    anchor: Option<NodeId>,
) -> Result<NodeId, SceneError> {
    if depth > MAX_INSTANCE_DEPTH {
        return Err(SceneError::InstanceDepth {
            path: def
                .nodes
                .first()
                .map(|n| n.name.clone())
                .unwrap_or_default(),
        });
    }
    let def_idx = tree.intern_def(def);
    // Def-relative path -> node id, for every node this subtree
    // creates (including the insides of instanced children).
    // The root's key is "."; descendants are "A", "A/B", ... —
    // the form scene files write.
    let mut by_path: BTreeMap<String, NodeId> = BTreeMap::new();
    let mut subtree_root: Option<NodeId> = None;

    for node_def in &def.nodes {
        let full_path = match &node_def.parent {
            None => ".".to_string(),
            Some(parent) => {
                if parent == "." {
                    node_def.name.clone()
                } else {
                    format!("{parent}/{}", node_def.name)
                }
            }
        };
        if let Some(ext_id) = &node_def.instance {
            // Instancing: build the referenced scene under the
            // anchor this node's parent resolves to, then rename
            // its root and apply this node's overrides.
            let ext = def
                .ext_resource(ext_id)
                .ok_or_else(|| SceneError::Definition {
                    message: format!("node {:?}: unknown ext_resource {ext_id}", node_def.name),
                })?;
            let scene_path = ext.path.clone().ok_or_else(|| SceneError::Definition {
                message: format!("node {:?}: instanced resource has no path", node_def.name),
            })?;
            let inner = registry
                .scene(&scene_path)
                .ok_or_else(|| SceneError::ResourceMissing {
                    path: scene_path.clone(),
                })?;
            let parent_id = resolve_parent(tree, &by_path, anchor, node_def)?;
            let inner_root = build_subtree(tree, inner, registry, depth + 1, parent_id)?;
            if let Some(root_node) = tree.node_mut(inner_root) {
                root_node.name = node_def.name.clone();
                root_node.instance_root = true;
                for (k, v) in &node_def.props {
                    root_node.props.insert(k.clone(), v.clone());
                }
                for g in &node_def.groups {
                    root_node.groups.insert(g.clone());
                }
            }
            register_subtree_paths(tree, inner_root, &full_path, &mut by_path);
            if node_def.parent.is_none() {
                subtree_root = Some(inner_root);
            }
            continue;
        }
        let type_name = node_def
            .type_name
            .clone()
            .unwrap_or_else(|| "Node".to_string());
        let id = tree.alloc(LiveNode {
            name: node_def.name.clone(),
            type_name,
            parent: None,
            children: Vec::new(),
            props: node_def.props.iter().cloned().collect(),
            groups: node_def.groups.iter().cloned().collect(),
            instance_root: false,
        });
        tree.stamp_def(id, def_idx);
        match node_def.parent {
            None => {
                subtree_root = Some(id);
                if let Some(anchor_id) = anchor {
                    tree.node_mut(id).expect("fresh node").parent = Some(anchor_id);
                    if let Some(a) = tree.node_mut(anchor_id) {
                        a.children.push(id);
                    }
                }
            }
            Some(_) => {
                let parent_id =
                    resolve_parent(tree, &by_path, anchor, node_def)?.ok_or_else(|| {
                        SceneError::NodeNotFound {
                            path: node_def.parent.clone().unwrap_or_default(),
                        }
                    })?;
                tree.node_mut(id).expect("fresh node").parent = Some(parent_id);
                if let Some(p) = tree.node_mut(parent_id) {
                    p.children.push(id);
                }
            }
        }
        by_path.insert(full_path, id);
    }
    subtree_root.ok_or_else(|| SceneError::Definition {
        message: "scene definition produced no root".to_string(),
    })
}

/// Resolve a node definition's parent to a live node id.
fn resolve_parent(
    tree: &SceneTree,
    by_path: &BTreeMap<String, NodeId>,
    anchor: Option<NodeId>,
    node_def: &crate::scene::NodeDef,
) -> Result<Option<NodeId>, SceneError> {
    match &node_def.parent {
        None => Ok(anchor),
        Some(parent) => by_path
            .get(parent)
            .copied()
            .map(Some)
            .ok_or_else(|| SceneError::NodeNotFound {
                path: parent.clone(),
            })
            .or_else(|e| {
                // The parent may be a node of an enclosing scene
                // reached through the anchor chain; fall back to
                // a tree lookup from the anchor.
                if let Some(anchor_id) = anchor {
                    tree.get_node_from(anchor_id, parent).map(Some).ok_or(e)
                } else {
                    Err(e)
                }
            }),
    }
}

/// The path of `id` relative to `base` (`.` when they are the
/// same node), or None when `id` is not under `base`.
fn rel_path(tree: &SceneTree, base: NodeId, id: NodeId) -> Option<String> {
    if base == id {
        return Some(".".to_string());
    }
    let mut parts: Vec<String> = Vec::new();
    let mut current = id;
    loop {
        let node = tree.node(current)?;
        parts.push(node.name.clone());
        match node.parent {
            Some(p) if p == base => {
                parts.reverse();
                return Some(parts.join("/"));
            }
            Some(p) => current = p,
            None => return None,
        }
    }
}

/// After an instanced subtree is built, record every one of its
/// nodes under its path in the enclosing scene (the instance
/// node's own def-relative path, extended by each descendant's
/// path relative to the instance root), so later node
/// definitions can parent into it (Godot's editable-children
/// overrides).
fn register_subtree_paths(
    tree: &SceneTree,
    subtree_root: NodeId,
    instance_path: &str,
    by_path: &mut BTreeMap<String, NodeId>,
) {
    let mut stack = vec![subtree_root];
    while let Some(id) = stack.pop() {
        if let Some(node) = tree.node(id) {
            stack.extend(node.children.iter().copied());
        }
        if let Some(rel) = rel_path(tree, subtree_root, id) {
            let key = if rel == "." {
                instance_path.to_string()
            } else if instance_path == "." {
                rel
            } else {
                format!("{instance_path}/{rel}")
            };
            by_path.insert(key, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use crate::scene::define;
    use crate::text::parse;

    fn scene(text: &str) -> SceneDef {
        match define(&parse(text).expect("parse")).expect("define") {
            crate::scene::FileDef::Scene(def) => def,
            other => panic!("expected scene, got {other:?}"),
        }
    }

    const SIMPLE: &str = "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node2D\"]\n\n[node name=\"Child\" type=\"Sprite2D\" parent=\".\"]\nposition = Vector2(1, 2)\n\n[node name=\"Grand\" type=\"Node\" parent=\"Child\"]\n";

    #[test]
    fn instantiates_a_tree_with_paths() {
        let def = scene(SIMPLE);
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        let root = tree.instantiate(&def, &registry).expect("instantiate");
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.path_of(root).as_deref(), Some("."));
        let grand = tree.get_node("Child/Grand").expect("grand");
        assert_eq!(tree.path_of(grand).as_deref(), Some("Child/Grand"));
        let child = tree.get_node("Child").expect("child");
        assert_eq!(
            tree.get_prop(child, "position"),
            Some(&Value::Vector2(crate::value::Vec2 { x: 1.0, y: 2.0 }))
        );
    }

    #[test]
    fn missing_parent_is_refused() {
        let def = scene(
            "[gd_scene format=3]\n\n[node name=\"Root\" type=\"Node\"]\n\n[node name=\"Orphan\" type=\"Node\" parent=\"Nope\"]\n",
        );
        let registry = Registry::new();
        let mut tree = SceneTree::new();
        assert!(tree.instantiate(&def, &registry).is_err());
    }

    #[test]
    fn cyclic_instancing_is_refused_at_the_bound() {
        // Scene A instances itself through the registry.
        let def = scene(
            "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://a.tscn\" id=\"1\"]\n\n[node name=\"Root\" type=\"Node\" instance=ExtResource(\"1\")]\n",
        );
        let mut registry = Registry::new();
        registry.insert_scene("res://a.tscn", def.clone());
        let mut tree = SceneTree::new();
        let result = tree.instantiate(&def, &registry);
        assert!(
            matches!(result, Err(SceneError::InstanceDepth { .. })),
            "got {result:?}"
        );
    }

    #[test]
    fn nodes_remember_their_declaring_definition() {
        let inner = scene(
            "[gd_scene format=3]\n\n[node name=\"Inner\" type=\"Node2D\"]\n\n[node name=\"Leaf\" type=\"Sprite2D\" parent=\".\"]\n",
        );
        let outer = scene(
            "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://inner.tscn\" id=\"1\"]\n\n[node name=\"Root\" type=\"Node\"]\n\n[node name=\"Placed\" type=\"Node\" parent=\".\" instance=ExtResource(\"1\")]\n",
        );
        let mut registry = Registry::new();
        registry.insert_scene("res://inner.tscn", inner.clone());
        let mut tree = SceneTree::new();
        let root = tree.instantiate(&outer, &registry).expect("instantiate");
        // The outer root belongs to the outer definition; the
        // instanced subtree's nodes belong to the inner one.
        assert_eq!(tree.def_for_node(root), Some(&outer));
        let leaf = tree.get_node("Placed/Leaf").expect("leaf");
        assert_eq!(tree.def_for_node(leaf), Some(&inner));
        // A runtime-created node has no declaring definition.
        let made = tree.create_node(root, "Made", "Node").expect("create");
        assert_eq!(tree.def_for_node(made), None);
    }

    #[test]
    fn instancing_merges_the_referenced_scene() {
        let inner = scene(
            "[gd_scene format=3]\n\n[node name=\"Inner\" type=\"Node2D\"]\n\n[node name=\"Leaf\" type=\"Sprite2D\" parent=\".\"]\n",
        );
        let outer = scene(
            "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://inner.tscn\" id=\"1\"]\n\n[node name=\"Root\" type=\"Node\"]\n\n[node name=\"Placed\" type=\"Node\" parent=\".\" instance=ExtResource(\"1\")]\n",
        );
        let mut registry = Registry::new();
        registry.insert_scene("res://inner.tscn", inner);
        let mut tree = SceneTree::new();
        tree.instantiate(&outer, &registry).expect("instantiate");
        assert_eq!(tree.len(), 3);
        let leaf = tree.get_node("Placed/Leaf").expect("leaf under instance");
        assert_eq!(tree.node(leaf).expect("node").type_name, "Sprite2D");
    }
}
