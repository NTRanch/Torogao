//! The document: a store of named, immutable part values plus
//! scalar variables — and the mesh operations that produce new
//! part values from old ones.
//!
//! Parts sit behind `Arc`, so cloning a `Document` (for a
//! transaction's working copy, a checkpoint, or a command's
//! before-image) shares every unmodified part and copies only
//! the map. Nothing in this module mutates a mesh in place.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::mesh::{Face, Mesh};
use crate::selector::SelectorError;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    parts: BTreeMap<String, Arc<Mesh>>,
    scalars: BTreeMap<String, f64>,
}

impl Document {
    pub fn new() -> Document {
        Document::default()
    }

    pub fn part(&self, name: &str) -> Option<Arc<Mesh>> {
        self.parts.get(name).cloned()
    }

    pub fn insert_part(&mut self, name: &str, mesh: Arc<Mesh>) {
        self.parts.insert(name.to_string(), mesh);
    }

    pub fn remove_part(&mut self, name: &str) -> Option<Arc<Mesh>> {
        self.parts.remove(name)
    }

    pub fn part_names(&self) -> impl Iterator<Item = &str> {
        self.parts.keys().map(|k| k.as_str())
    }

    pub fn scalar(&self, key: &str) -> Option<f64> {
        self.scalars.get(key).copied()
    }

    pub fn set_scalar(&mut self, key: &str, value: f64) {
        self.scalars.insert(key.to_string(), value);
    }

    pub fn remove_scalar(&mut self, key: &str) -> Option<f64> {
        self.scalars.remove(key)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpError {
    Selector(SelectorError),
    /// The operation's own preconditions failed (for example a
    /// non-positive extrusion distance).
    Refused(String),
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpError::Selector(e) => write!(f, "{e}"),
            OpError::Refused(why) => write!(f, "operation refused: {why}"),
        }
    }
}

impl std::error::Error for OpError {}

impl From<SelectorError> for OpError {
    fn from(e: SelectorError) -> OpError {
        OpError::Selector(e)
    }
}

/// Raise the selected faces along their mean normal by
/// `distance`, building side walls over the selection's
/// boundary edges. This is the prototype's tag-propagation
/// demonstration: the raised cap keeps its faces' tags, and
/// every new wall face is tagged `wall`, so a later
/// `Selector::Tagged("wall")` addresses exactly the faces this
/// operation created — by role, not by index.
pub fn extrude_faces(
    mesh: &Mesh,
    selected: &BTreeSet<usize>,
    distance: f64,
) -> Result<Mesh, OpError> {
    if !distance.is_finite() || distance <= 0.0 {
        return Err(OpError::Refused(format!(
            "extrusion distance must be positive and finite, got {distance}"
        )));
    }
    // Mean normal of the selection, normalised.
    let mut n = [0.0; 3];
    for &fi in selected {
        let fnorm = mesh.face_normal(fi);
        n[0] += fnorm[0];
        n[1] += fnorm[1];
        n[2] += fnorm[2];
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len == 0.0 {
        return Err(OpError::Refused(
            "selection normals cancel out; no extrusion direction".to_string(),
        ));
    }
    let dir = [n[0] / len, n[1] / len, n[2] / len];
    let offset = [dir[0] * distance, dir[1] * distance, dir[2] * distance];

    // One displaced copy per vertex used by a selected face.
    let mut copy_of: BTreeMap<u32, u32> = BTreeMap::new();
    let mut verts: Vec<[f64; 3]> = mesh.verts.clone();
    for &fi in selected {
        for v in mesh.faces[fi].verts {
            if let std::collections::btree_map::Entry::Vacant(e) = copy_of.entry(v) {
                let p = mesh.verts[v as usize];
                let idx = verts.len() as u32;
                verts.push([p[0] + offset[0], p[1] + offset[1], p[2] + offset[2]]);
                e.insert(idx);
            }
        }
    }

    // Boundary edges of the selection: directed edges of a
    // selected face whose reverse is not an edge of another
    // selected face.
    let mut directed: BTreeSet<(u32, u32)> = BTreeSet::new();
    for &fi in selected {
        let f = &mesh.faces[fi];
        for i in 0..3 {
            directed.insert((f.verts[i], f.verts[(i + 1) % 3]));
        }
    }

    let mut faces: Vec<Face> = Vec::with_capacity(mesh.faces.len() + directed.len() * 2);
    for (fi, f) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) {
            let mut cap = f.clone();
            cap.verts = [
                copy_of[&f.verts[0]],
                copy_of[&f.verts[1]],
                copy_of[&f.verts[2]],
            ];
            faces.push(cap);
        } else {
            faces.push(f.clone());
        }
    }
    for (a, b) in &directed {
        if directed.contains(&(*b, *a)) {
            continue; // interior edge between two selected faces
        }
        let (a2, b2) = (copy_of[a], copy_of[b]);
        faces.push(Face::new([*a, *b, b2]).with_tag("wall"));
        faces.push(Face::new([*a, b2, a2]).with_tag("wall"));
    }
    Ok(Mesh { verts, faces })
}

/// Add `tag` to every face in `selected`.
pub fn tag_faces(mesh: &Mesh, selected: &BTreeSet<usize>, tag: &str) -> Mesh {
    let mut out = mesh.clone();
    for &fi in selected {
        out.faces[fi].tags.insert(tag.to_string());
    }
    out
}
