//! Scene graph (parity row 5): consumption of the recovered
//! scene structure — GameObject / Transform / Renderer /
//! MeshFilter payloads (`fathom-unity-*/1`) — as the player's
//! presentation structure, instead of purely hard-coded estate
//! framing.
//!
//! Measurement (2026-12-27, Lane D): level0 carries 8,620
//! objects; the payload classes the extractor emits reconcile
//! as 2,119 GameObjects = 2,119 Transforms, 1,733 renderers
//! (MeshRenderer class), 1,179 MeshFilters, 25 SpriteRenderers,
//! 101 MonoBehaviours, 15 AudioSources, 9 Cameras (component
//! census over the GameObject payloads). Beyond the 236 pose
//! bindings already at parity, the graph carries: a 5-root
//! hierarchy — `ClassRoom`, `Field`, `EventSystem`,
//! `MainSystem`, `UI` — whose roots ARE the game's phase
//! containers; 1,956 of 2,119 transforms are non-identity
//! (position / rotation / scale the phase drivers never read);
//! renderer sorting orders (1,654 at 0, the rest spread to 17)
//! and 23 distinct materials; and 389 distinct mesh references
//! from level0 MeshFilters (all file_id 2 = resources.assets,
//! the join key into [`crate::mesh_catalog`]). The prefab
//! payloads held in Bank 1 (resources + sharedassets0) carry
//! the same classes for 650 further GameObjects.
//!
//! What this module does NOT carry, named: MonoBehaviour
//! instance payloads are not emitted by the extractor for
//! level0 (the four refused classes of the census §5 stand),
//! so per-instance script state is not in the graph; the
//! phase drivers' behaviour remains estate code driven over
//! this structure.

use std::collections::BTreeMap;
use std::path::Path;

use crate::part_rig::{Json, parse_json};

fn jf(v: &Json) -> Option<f64> {
    match v {
        Json::Float(f) => Some(*f),
        Json::Int(i) => Some(*i as f64),
        _ => None,
    }
}

fn jvec3(v: &Json) -> Option<[f64; 3]> {
    let a = v.as_arr()?;
    if a.len() != 3 {
        return None;
    }
    Some([jf(&a[0])?, jf(&a[1])?, jf(&a[2])?])
}

fn jvec4(v: &Json) -> Option<[f64; 4]> {
    let a = v.as_arr()?;
    if a.len() != 4 {
        return None;
    }
    Some([jf(&a[0])?, jf(&a[1])?, jf(&a[2])?, jf(&a[3])?])
}

/// One scene node: a GameObject with its Transform.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneNode {
    pub name: String,
    pub game_object_id: i64,
    pub transform_id: i64,
    pub layer: i64,
    pub is_active: bool,
    /// Parent transform path id; 0 = scene root.
    pub parent_transform_id: i64,
    pub local_position: [f64; 3],
    pub local_rotation: [f64; 4],
    pub local_scale: [f64; 3],
    /// Component class names on this object, in file order.
    pub components: Vec<String>,
    /// Mesh path id when a MeshFilter is attached (join key
    /// into the mesh catalog), else None.
    pub mesh_path_id: Option<i64>,
    /// Renderer sorting order when a renderer is attached.
    pub sorting_order: Option<i64>,
}

/// A loaded scene graph over one payload root (the extractor's
/// output layout: `gameobjects/`, `transforms/`, `renderers/`,
/// `meshfilters/` subdirectories, possibly nested per source).
#[derive(Clone, Debug, Default)]
pub struct SceneGraph {
    pub nodes: Vec<SceneNode>,
    by_transform: BTreeMap<i64, usize>,
    children: BTreeMap<i64, Vec<usize>>,
}

fn collect_json(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_json(&path, out);
        } else if path.extension().is_some_and(|e| e == "json")
            && path.file_name().is_some_and(|n| n != "manifest.json")
        {
            out.push(path);
        }
    }
}

fn load_kind(root: &Path, kind: &str) -> Result<Vec<Json>, String> {
    let mut files = Vec::new();
    collect_json(&root.join(kind), &mut files);
    files.sort();
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("scene {kind} {}: {e}", file.display()))?;
        out.push(parse_json(&text)?);
    }
    Ok(out)
}

impl SceneGraph {
    /// Load a scene graph from an extractor payload root.
    pub fn load(root: &Path) -> Result<SceneGraph, String> {
        // MeshFilter path id -> mesh path id; renderer
        // game-object path id -> sorting order.
        let mut filter_mesh: BTreeMap<i64, i64> = BTreeMap::new();
        for doc in load_kind(root, "meshfilters")? {
            let id = doc.get("path_id").and_then(Json::as_int).unwrap_or(0);
            let mesh = doc
                .get("mesh")
                .and_then(|m| m.get("path_id"))
                .and_then(Json::as_int)
                .unwrap_or(0);
            if id != 0 && mesh != 0 {
                filter_mesh.insert(id, mesh);
            }
        }
        let mut renderer_sort: BTreeMap<i64, i64> = BTreeMap::new();
        for doc in load_kind(root, "renderers")? {
            let go = doc
                .get("game_object")
                .and_then(|g| g.get("path_id"))
                .and_then(Json::as_int)
                .unwrap_or(0);
            if go != 0 {
                renderer_sort.insert(
                    go,
                    doc.get("sorting_order").and_then(Json::as_int).unwrap_or(0),
                );
            }
        }
        // Transform path id -> the transform document facts.
        struct Tr {
            parent: i64,
            pos: [f64; 3],
            rot: [f64; 4],
            scale: [f64; 3],
        }
        let mut transforms: BTreeMap<i64, Tr> = BTreeMap::new();
        for doc in load_kind(root, "transforms")? {
            let Some(id) = doc.get("path_id").and_then(Json::as_int) else {
                continue;
            };
            transforms.insert(
                id,
                Tr {
                    parent: doc
                        .get("father")
                        .and_then(|f| f.get("path_id"))
                        .and_then(Json::as_int)
                        .unwrap_or(0),
                    pos: doc
                        .get("local_position")
                        .and_then(jvec3)
                        .unwrap_or([0.0; 3]),
                    rot: doc
                        .get("local_rotation")
                        .and_then(jvec4)
                        .unwrap_or([0.0, 0.0, 0.0, 1.0]),
                    scale: doc.get("local_scale").and_then(jvec3).unwrap_or([1.0; 3]),
                },
            );
        }
        let mut graph = SceneGraph::default();
        for doc in load_kind(root, "gameobjects")? {
            let Some(go_id) = doc.get("path_id").and_then(Json::as_int) else {
                continue;
            };
            let mut transform_id = 0i64;
            let mut components = Vec::new();
            let mut mesh_path_id = None;
            if let Some(comps) = doc.get("components").and_then(Json::as_arr) {
                for comp in comps {
                    let class = comp
                        .get("class")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string();
                    let cid = comp.get("path_id").and_then(Json::as_int).unwrap_or(0);
                    match class.as_str() {
                        "Transform" => transform_id = cid,
                        "MeshFilter" => mesh_path_id = filter_mesh.get(&cid).copied(),
                        _ => {}
                    }
                    components.push(class);
                }
            }
            let tr = transforms.get(&transform_id);
            let node = SceneNode {
                name: doc
                    .get("name")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string(),
                game_object_id: go_id,
                transform_id,
                layer: doc.get("layer").and_then(Json::as_int).unwrap_or(0),
                is_active: doc
                    .get("is_active")
                    .and_then(Json::as_bool)
                    .unwrap_or(false),
                parent_transform_id: tr.map_or(0, |t| t.parent),
                local_position: tr.map_or([0.0; 3], |t| t.pos),
                local_rotation: tr.map_or([0.0, 0.0, 0.0, 1.0], |t| t.rot),
                local_scale: tr.map_or([1.0; 3], |t| t.scale),
                components,
                mesh_path_id,
                sorting_order: renderer_sort.get(&go_id).copied(),
            };
            let idx = graph.nodes.len();
            graph.by_transform.insert(node.transform_id, idx);
            graph
                .children
                .entry(node.parent_transform_id)
                .or_default()
                .push(idx);
            graph.nodes.push(node);
        }
        Ok(graph)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Scene roots (parent transform id 0), in file order.
    #[must_use]
    pub fn roots(&self) -> Vec<&SceneNode> {
        self.children
            .get(&0)
            .map(|idxs| idxs.iter().map(|&i| &self.nodes[i]).collect())
            .unwrap_or_default()
    }

    /// Direct children of the named node.
    #[must_use]
    pub fn children_of(&self, name: &str) -> Vec<&SceneNode> {
        let Some(node) = self.nodes.iter().find(|n| n.name == name) else {
            return Vec::new();
        };
        self.children
            .get(&node.transform_id)
            .map(|idxs| idxs.iter().map(|&i| &self.nodes[i]).collect())
            .unwrap_or_default()
    }

    /// Distinct mesh path ids referenced by this graph's
    /// MeshFilters, ascending — the scene's mesh consumption
    /// set for [`crate::mesh_catalog::MeshCatalog`].
    #[must_use]
    pub fn mesh_refs(&self) -> Vec<i64> {
        let mut refs: Vec<i64> = self.nodes.iter().filter_map(|n| n.mesh_path_id).collect();
        refs.sort_unstable();
        refs.dedup();
        refs
    }

    /// Nodes in renderer draw order: sorting order ascending,
    /// then scene order. Nodes without a renderer sort last.
    #[must_use]
    pub fn draw_order(&self) -> Vec<&SceneNode> {
        let mut idx: Vec<usize> = (0..self.nodes.len()).collect();
        idx.sort_by_key(|&i| self.nodes[i].sorting_order.unwrap_or(i64::MAX));
        idx.into_iter().map(|i| &self.nodes[i]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_root_is_an_empty_graph() {
        let dir = std::env::temp_dir().join(format!("maji-scene-{}", std::process::id()));
        let graph = SceneGraph::load(&dir).unwrap();
        assert!(graph.is_empty());
        assert!(graph.roots().is_empty());
    }
}
