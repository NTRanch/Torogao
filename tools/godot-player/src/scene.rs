//! The unified scene model: one node tree + declared connections,
//! produced from either a text `.tscn` or a binary PackedScene
//! (`.scn`). The stepper consumes only this model, so both scene
//! dialects play by the same rules.

use crate::rsrc::Rsrc;
use crate::variant::Variant;

/// A reference to a resource outside the node tree itself.
#[derive(Debug, Clone, PartialEq)]
pub enum ResRef {
    /// Index into `Scene::ext_resources`.
    Ext(usize),
    /// Index into `Scene::sub_resources`.
    Sub(usize),
}

#[derive(Debug, Clone)]
pub struct SubResource {
    pub class: String,
    pub properties: Vec<(String, Variant)>,
}

impl SubResource {
    pub fn get(&self, name: &str) -> Option<&Variant> {
        self.properties
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub name: String,
    /// Native class (`Node2D`, `Timer`, …) when not an instance.
    pub class: Option<String>,
    /// The scene resource this node instances, when it is one.
    pub instance: Option<ResRef>,
    pub properties: Vec<(String, Variant)>,
    pub groups: Vec<String>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn get(&self, name: &str) -> Option<&Variant> {
        self.properties
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }
    /// Node count of this subtree, self included.
    pub fn subtree_count(&self) -> usize {
        1 + self.children.iter().map(Node::subtree_count).sum::<usize>()
    }
    /// Paths of every node in this subtree, pre-order, relative to
    /// this node ("." for itself).
    pub fn paths(&self) -> Vec<String> {
        let mut out = vec![".".to_string()];
        for child in &self.children {
            collect_paths(child, &child.name, &mut out);
        }
        out
    }
    /// Find a node by scene path ("." is the root; otherwise
    /// "A/B/C" names from the root).
    pub fn find(&self, path: &str) -> Option<&Node> {
        if path == "." || path.is_empty() {
            return Some(self);
        }
        let mut cur = self;
        for part in path.split('/') {
            cur = cur.children.iter().find(|c| c.name == part)?;
        }
        Some(cur)
    }
}

fn collect_paths(node: &Node, path: &str, out: &mut Vec<String>) {
    out.push(path.to_string());
    for child in &node.children {
        collect_paths(child, &format!("{path}/{}", child.name), out);
    }
}

#[derive(Debug, Clone)]
pub struct Connection {
    pub signal: String,
    /// Scene path of the emitting node ("." = root).
    pub from_path: String,
    pub to_path: String,
    pub method: String,
    pub flags: i64,
    pub binds: Vec<Variant>,
    pub unbinds: i64,
}

/// A node record whose declared parent path does not resolve
/// inside its own file: an edit addressed into an instanced
/// scene's interior (the text format's editable-instance form).
/// The stepper resolves these after instancing expansion; a
/// record with neither class nor instance is a property override
/// of the interior node at `parent_path`/`name`, and one with a
/// class or instance is an addition under it.
#[derive(Debug, Clone)]
pub struct DetachedNode {
    pub parent_path: String,
    pub node: Node,
}

#[derive(Debug)]
pub struct Scene {
    /// The `res://` path this scene was loaded from (or the pack
    /// entry path when no res:// form exists).
    pub source_path: String,
    /// (class, path) per external resource, in table order.
    pub ext_resources: Vec<(String, String)>,
    pub sub_resources: Vec<SubResource>,
    pub root: Node,
    pub connections: Vec<Connection>,
    /// Editable-instance records (text scenes only; always empty
    /// for PackedScene, whose writer bakes edits into the tree).
    pub detached: Vec<DetachedNode>,
}

impl Scene {
    pub fn node_count(&self) -> usize {
        self.root.subtree_count()
    }
}

/// Decode the PackedScene held in an RSRC document.
///
/// The `_bundled` layout (bundled version 3) was proven against
/// real corpus scenes in the G-T16 recon: the `nodes` and `conns`
/// integer streams must consume **exactly** — a desync is a named
/// error, never a partial tree.
pub fn from_packed_scene(doc: &Rsrc, source_path: &str) -> Result<Scene, String> {
    let packed = doc
        .resources
        .iter()
        .find(|r| r.class == "PackedScene")
        .ok_or("RSRC document holds no PackedScene resource")?;
    let bundled = packed
        .get("_bundled")
        .ok_or("PackedScene resource has no _bundled property")?;
    let ext_resources = doc
        .ext_resources
        .iter()
        .map(|e| (e.class.clone(), e.path.clone()))
        .collect();
    let sub_resources = doc
        .resources
        .iter()
        .map(|r| SubResource {
            class: r.class.clone(),
            properties: r.properties.clone(),
        })
        .collect();
    from_bundled(bundled, ext_resources, sub_resources, source_path)
}

/// Decode a PackedScene from its `_bundled` dictionary plus the
/// resource tables of the file that carries it (the tables are
/// parameters because a PackedScene can also live as a
/// sub-resource of another scene file).
pub fn from_bundled(
    bundled: &Variant,
    ext_resources: Vec<(String, String)>,
    sub_resources: Vec<SubResource>,
    source_path: &str,
) -> Result<Scene, String> {
    let names = match bundled.get("names") {
        Some(Variant::PackedStrings(v)) => v.clone(),
        _ => return Err("PackedScene _bundled.names is not a PackedStringArray".to_string()),
    };
    let variants = match bundled.get("variants") {
        Some(Variant::Array(v)) => v.clone(),
        _ => return Err("PackedScene _bundled.variants is not an Array".to_string()),
    };
    let node_count = match bundled.get("node_count") {
        Some(Variant::Int(i)) => *i as usize,
        _ => return Err("PackedScene _bundled.node_count is not an int".to_string()),
    };
    let nodes_raw = match bundled.get("nodes") {
        Some(Variant::PackedI32(v)) => v.clone(),
        _ => return Err("PackedScene _bundled.nodes is not a PackedInt32Array".to_string()),
    };
    let conn_count = match bundled.get("conn_count") {
        Some(Variant::Int(i)) => *i as usize,
        _ => return Err("PackedScene _bundled.conn_count is not an int".to_string()),
    };
    let conns_raw = match bundled.get("conns") {
        Some(Variant::PackedI32(v)) => v.clone(),
        _ => return Err("PackedScene _bundled.conns is not a PackedInt32Array".to_string()),
    };
    let name_at = |idx: i32| -> Result<String, String> {
        names
            .get(idx as usize)
            .cloned()
            .ok_or_else(|| format!("PackedScene names index {idx} out of range"))
    };
    let variant_at = |idx: i32| -> Result<Variant, String> {
        variants
            .get(idx as usize)
            .cloned()
            .ok_or_else(|| format!("PackedScene variants index {idx} out of range"))
    };

    // Flat node records first; the tree is assembled by parent
    // index afterwards.
    struct Flat {
        parent: i32,
        class: Option<String>,
        instance: Option<ResRef>,
        name: String,
        properties: Vec<(String, Variant)>,
        groups: Vec<String>,
    }
    let mut flat: Vec<Flat> = Vec::with_capacity(node_count);
    let mut pos = 0usize;
    let next = |raw: &Vec<i32>, pos: &mut usize| -> Result<i32, String> {
        let v = raw
            .get(*pos)
            .copied()
            .ok_or("PackedScene nodes stream ended early")?;
        *pos += 1;
        Ok(v)
    };
    for _ in 0..node_count {
        let parent = next(&nodes_raw, &mut pos)?;
        let _owner = next(&nodes_raw, &mut pos)?;
        let type_idx = next(&nodes_raw, &mut pos)?;
        let name_idx = next(&nodes_raw, &mut pos)?;
        let inst_idx = next(&nodes_raw, &mut pos)?;
        let (class, instance) = if type_idx == i32::MAX {
            let v = variant_at(inst_idx)?;
            let r = match v {
                Variant::ObjectExternalIndex(i) => ResRef::Ext(i),
                Variant::ObjectInternal(i) => ResRef::Sub(i),
                other => {
                    return Err(format!(
                        "instanced node's instance variant is {}, not a resource reference",
                        other.render()
                    ));
                }
            };
            (None, Some(r))
        } else {
            (Some(name_at(type_idx)?), None)
        };
        let prop_count = next(&nodes_raw, &mut pos)?;
        if prop_count < 0 {
            return Err("PackedScene node property count is negative".to_string());
        }
        let mut properties = Vec::with_capacity(prop_count as usize);
        for _ in 0..prop_count {
            let pn = next(&nodes_raw, &mut pos)?;
            let pv = next(&nodes_raw, &mut pos)?;
            // Bit 30 of a property name index is the writer's
            // flag for "this property's value is a NodePath"
            // (proven on corpus scenes: the flagged names are
            // exactly the NodePath-valued exports). The value
            // itself stays a NodePath variant; the flag is not
            // part of the index.
            properties.push((name_at(pn & !(1 << 30))?, variant_at(pv)?));
        }
        let group_count = next(&nodes_raw, &mut pos)?;
        if group_count < 0 {
            return Err("PackedScene node group count is negative".to_string());
        }
        let mut groups = Vec::with_capacity(group_count as usize);
        for _ in 0..group_count {
            let g = next(&nodes_raw, &mut pos)?;
            groups.push(name_at(g)?);
        }
        flat.push(Flat {
            parent,
            class,
            instance,
            name: name_at(name_idx)?,
            properties,
            groups,
        });
    }
    if pos != nodes_raw.len() {
        return Err(format!(
            "PackedScene nodes stream desync: consumed {pos} of {} ints",
            nodes_raw.len()
        ));
    }
    // Node paths from the parent chain, for connections.
    let mut paths: Vec<String> = Vec::with_capacity(flat.len());
    for (i, f) in flat.iter().enumerate() {
        if f.parent < 0 {
            paths.push(".".to_string());
        } else {
            let parent_path = paths
                .get(f.parent as usize)
                .ok_or_else(|| format!("PackedScene node {i} parent index out of range"))?;
            if parent_path == "." {
                paths.push(f.name.clone());
            } else {
                paths.push(format!("{parent_path}/{}", f.name));
            }
        }
    }
    // Assemble the tree. Nodes arrive in tree order (parents
    // before children) in every writer Godot ships; assembly is by
    // index regardless.
    fn assemble(flat: &[Flat], idx: usize) -> Node {
        let f = &flat[idx];
        let mut node = Node {
            name: f.name.clone(),
            class: f.class.clone(),
            instance: f.instance.clone(),
            properties: f.properties.clone(),
            groups: f.groups.clone(),
            children: Vec::new(),
        };
        for (j, child) in flat.iter().enumerate() {
            if child.parent == idx as i32 {
                node.children.push(assemble(flat, j));
            }
        }
        node
    }
    let root_idx = flat
        .iter()
        .position(|f| f.parent < 0)
        .ok_or("PackedScene has no root node")?;
    let root = assemble(&flat, root_idx);

    let mut connections = Vec::with_capacity(conn_count);
    let mut cpos = 0usize;
    for _ in 0..conn_count {
        let from = next(&conns_raw, &mut cpos)?;
        let to = next(&conns_raw, &mut cpos)?;
        let signal = next(&conns_raw, &mut cpos)?;
        let method = next(&conns_raw, &mut cpos)?;
        let flags = next(&conns_raw, &mut cpos)?;
        let bind_count = next(&conns_raw, &mut cpos)?;
        if bind_count < 0 {
            return Err("PackedScene connection bind count is negative".to_string());
        }
        let mut binds = Vec::with_capacity(bind_count as usize);
        for _ in 0..bind_count {
            let b = next(&conns_raw, &mut cpos)?;
            binds.push(variant_at(b)?);
        }
        let unbinds = next(&conns_raw, &mut cpos)?;
        let from_path = paths
            .get(from as usize)
            .cloned()
            .ok_or_else(|| format!("PackedScene connection from-node {from} out of range"))?;
        let to_path = paths
            .get(to as usize)
            .cloned()
            .ok_or_else(|| format!("PackedScene connection to-node {to} out of range"))?;
        connections.push(Connection {
            signal: name_at(signal)?,
            from_path,
            to_path,
            method: name_at(method)?,
            flags: flags as i64,
            binds,
            unbinds: unbinds as i64,
        });
    }
    if cpos != conns_raw.len() {
        return Err(format!(
            "PackedScene conns stream desync: consumed {cpos} of {} ints",
            conns_raw.len()
        ));
    }

    Ok(Scene {
        source_path: source_path.to_string(),
        ext_resources,
        sub_resources,
        root,
        connections,
        detached: Vec::new(),
    })
}
