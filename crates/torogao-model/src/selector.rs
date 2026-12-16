//! Semantic selector resolution.
//!
//! A [`Selector`] is a predicate over geometric or topological
//! character — never a stored index set. It is resolved against
//! a mesh's *current* state each time an operation executes, so
//! a command that carries a selector stays correct after other
//! edits change the mesh's topology. Resolution that matches
//! nothing is a named refusal ([`SelectorError::EmptySelection`]):
//! an edit that silently does nothing is worse than one that
//! fails loudly, because the caller believes the model changed.

use std::collections::BTreeSet;
use std::fmt;

use crate::mesh::Mesh;

/// Face orientation classes, by dominant normal direction.
/// Axes: x right, y forward, z up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceDir {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
    /// Every face whose normal is horizontal-dominant.
    Sides,
    All,
}

/// Edge classes, by direction, position, or dihedral angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeClass {
    Vertical,
    Horizontal,
    /// Edges where a top face meets a side face.
    TopRim,
    /// Edges where a bottom face meets a side face.
    BottomRim,
    /// Top rim and bottom rim together — the silhouette edges
    /// of a prismatic part.
    OuterRim,
    /// Edges with exactly one incident face.
    Boundary,
    /// Edges whose dihedral angle is at least `degrees`.
    Sharp {
        degrees: f64,
    },
    All,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Selector {
    Faces(FaceDir),
    Edges(EdgeClass),
    /// Faces carrying this semantic tag (see `Face::tags`).
    Tagged(String),
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Selector::Faces(d) => write!(f, "faces:{d:?}"),
            Selector::Edges(e) => write!(f, "edges:{e:?}"),
            Selector::Tagged(t) => write!(f, "tagged:{t}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelectorError {
    /// The selector matched nothing in the mesh's current
    /// state. Carries the selector's own description so the
    /// refusal names what was asked for.
    EmptySelection { selector: String },
    /// An edge selector was used where faces were required
    /// (or the reverse).
    WrongKind {
        selector: String,
        wanted: &'static str,
    },
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelectorError::EmptySelection { selector } => {
                write!(f, "selector {selector} matched nothing; refusing to no-op")
            }
            SelectorError::WrongKind { selector, wanted } => {
                write!(f, "selector {selector} does not select {wanted}")
            }
        }
    }
}

impl std::error::Error for SelectorError {}

/// A normal counts as axis-aligned with an axis when that
/// component carries at least this fraction of its length.
const AXIS_DOMINANCE: f64 = 0.999;

fn dominant_axis(normal: [f64; 3]) -> Option<(usize, f64)> {
    let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if len == 0.0 {
        return None;
    }
    let mut best = 0usize;
    for axis in 1..3 {
        if normal[axis].abs() > normal[best].abs() {
            best = axis;
        }
    }
    if normal[best].abs() / len >= AXIS_DOMINANCE {
        Some((best, normal[best]))
    } else {
        None
    }
}

fn face_dir_of(mesh: &Mesh, face: usize) -> Option<FaceDir> {
    match dominant_axis(mesh.face_normal(face))? {
        (2, s) if s > 0.0 => Some(FaceDir::Top),
        (2, _) => Some(FaceDir::Bottom),
        (1, s) if s > 0.0 => Some(FaceDir::Back),
        (1, _) => Some(FaceDir::Front),
        (0, s) if s > 0.0 => Some(FaceDir::Right),
        (0, _) => Some(FaceDir::Left),
        _ => None,
    }
}

fn dir_matches(want: FaceDir, got: Option<FaceDir>) -> bool {
    match (want, got) {
        (FaceDir::All, _) => true,
        (FaceDir::Sides, Some(FaceDir::Front))
        | (FaceDir::Sides, Some(FaceDir::Back))
        | (FaceDir::Sides, Some(FaceDir::Left))
        | (FaceDir::Sides, Some(FaceDir::Right)) => true,
        (w, Some(g)) => w == g,
        _ => false,
    }
}

/// Resolve a face selector to face indices in the mesh's
/// current state.
pub fn resolve_faces(mesh: &Mesh, selector: &Selector) -> Result<BTreeSet<usize>, SelectorError> {
    let found: BTreeSet<usize> = match selector {
        Selector::Faces(dir) => (0..mesh.faces.len())
            .filter(|&fi| dir_matches(*dir, face_dir_of(mesh, fi)))
            .collect(),
        Selector::Tagged(tag) => (0..mesh.faces.len())
            .filter(|&fi| mesh.faces[fi].tags.contains(tag))
            .collect(),
        Selector::Edges(_) => {
            return Err(SelectorError::WrongKind {
                selector: selector.to_string(),
                wanted: "faces",
            });
        }
    };
    if found.is_empty() {
        return Err(SelectorError::EmptySelection {
            selector: selector.to_string(),
        });
    }
    Ok(found)
}

/// Resolve an edge selector to undirected edges `(min, max)`
/// in the mesh's current state.
pub fn resolve_edges(
    mesh: &Mesh,
    selector: &Selector,
) -> Result<BTreeSet<(u32, u32)>, SelectorError> {
    let class = match selector {
        Selector::Edges(class) => *class,
        _ => {
            return Err(SelectorError::WrongKind {
                selector: selector.to_string(),
                wanted: "edges",
            });
        }
    };
    let map = mesh.edge_map();
    let mut found = BTreeSet::new();
    for (edge, half) in &map {
        let a = mesh.verts[edge.0 as usize];
        let b = mesh.verts[edge.1 as usize];
        let hit = match class {
            EdgeClass::All => true,
            EdgeClass::Boundary => half.len() == 1,
            EdgeClass::Vertical | EdgeClass::Horizontal => {
                let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                match dominant_axis(d) {
                    Some((2, _)) => class == EdgeClass::Vertical,
                    Some(_) => class == EdgeClass::Horizontal,
                    None => false,
                }
            }
            EdgeClass::TopRim | EdgeClass::BottomRim | EdgeClass::OuterRim => {
                if half.len() != 2 {
                    false
                } else {
                    let dirs: Vec<Option<FaceDir>> =
                        half.iter().map(|h| face_dir_of(mesh, h.0)).collect();
                    let top_or_bottom =
                        dirs.contains(&Some(FaceDir::Top)) || dirs.contains(&Some(FaceDir::Bottom));
                    let wanted = match class {
                        EdgeClass::TopRim => dirs.contains(&Some(FaceDir::Top)),
                        EdgeClass::BottomRim => dirs.contains(&Some(FaceDir::Bottom)),
                        _ => top_or_bottom,
                    };
                    wanted && dirs.iter().any(|d| dir_matches(FaceDir::Sides, *d))
                }
            }
            EdgeClass::Sharp { degrees } => {
                if half.len() != 2 {
                    false
                } else {
                    let n0 = mesh.face_normal(half[0].0);
                    let n1 = mesh.face_normal(half[1].0);
                    let l0 = (n0[0] * n0[0] + n0[1] * n0[1] + n0[2] * n0[2]).sqrt();
                    let l1 = (n1[0] * n1[0] + n1[1] * n1[1] + n1[2] * n1[2]).sqrt();
                    if l0 == 0.0 || l1 == 0.0 {
                        false
                    } else {
                        let cos = (n0[0] * n1[0] + n0[1] * n1[1] + n0[2] * n1[2]) / (l0 * l1);
                        cos.clamp(-1.0, 1.0).acos().to_degrees() >= degrees
                    }
                }
            }
        };
        if hit {
            found.insert(*edge);
        }
    }
    if found.is_empty() {
        return Err(SelectorError::EmptySelection {
            selector: selector.to_string(),
        });
    }
    Ok(found)
}
