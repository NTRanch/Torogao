//! Semantic selectors over mesh geometry and topology
//! (Forma/Sculta clean-room build B2, 2026-12-10).
//!
//! A selector is a *pure function* of a mesh's positions and
//! triangle indices: it is re-derived from the geometry at
//! every evaluation, carries no cached index lists, and holds
//! no state between calls. The same mesh always yields the
//! same selection, in ascending index order. This replaces raw
//! index addressing in mesh operations: an op names *what* it
//! wants (`top`, `rim(top)`, `facing(+Z)`, `highest(Y)`), and
//! the selector resolves that name against the geometry that
//! exists at evaluation time — so a selector written before an
//! edit resolves against the edited geometry, never a stale
//! snapshot.
//!
//! # Mesh model
//!
//! Selectors evaluate over [`crate::geom::PrimitiveData`], the
//! meshfit mesh representation: a position list plus a flat
//! triangle index list (three indices per face). There is no
//! stored edge list and no stored face normals in that type, so
//! both are derived here, deterministically, at evaluation
//! time: face normals from the winding cross product, and the
//! edge list by first appearance over the face list (each edge
//! stored as its sorted vertex pair). Face-normal selectors
//! therefore follow the mesh's winding — the glTF convention
//! that counter-clockwise winding is the front face.
//!
//! # Vocabulary
//!
//! | Selector | Kind | Meaning |
//! |---|---|---|
//! | `top` | faces | centroids in the top quarter slab of the bounding box along +Y |
//! | `bottom` | faces | centroids in the bottom quarter slab along −Y |
//! | `sides` | faces | face normal is horizontal-dominant (\|normal Y\| < 0.5) |
//! | `rim(s)` | edges | edges bounding the face region `s` (see [`Selector::Rim`]) |
//! | `facing(d)` / `facing(d, t)` | faces | unit face normal · direction ≥ `t` (default √½ ≈ 45°) |
//! | `highest(a)` | vertices | vertices attaining the maximum coordinate along axis `a` |
//! | `lowest(a)` | vertices | vertices attaining the minimum coordinate along axis `a` |
//! | `a \| b`, `a & b`, `a - b` | as operands | union / intersection / difference (kinds must match) |
//!
//! `top`/`bottom` are positional (centroid slab), not
//! normal-based, so they are winding-independent; `sides` uses
//! the absolute normal Y, so it is winding-independent too.
//! Only `facing` depends on winding sign.
//!
//! # Empty-selection law
//!
//! A *base* selector (named region, rim, direction, extremal)
//! that matches nothing on a mesh is an error —
//! [`SelectorError::AbsentTarget`] — naming the selector and
//! the mesh condition, never a silent empty set. The one
//! documented exception is combinator results: an intersection
//! or difference of two non-empty selections may legitimately
//! be empty (e.g. `top & bottom` on any mesh), and evaluating
//! one returns an empty [`Selection`] without error.
//!
//! # String grammar (estate-native)
//!
//! ```text
//! expr  := diff ("|" diff)*
//! diff  := inter ("-" inter)*
//! inter := atom ("&" atom)*
//! atom  := "(" expr ")"
//!        | "top" | "bottom" | "sides"
//!        | "rim" "(" expr ")"
//!        | "facing" "(" dir ["," number] ")"
//!        | "highest" "(" axis ")" | "lowest" "(" axis ")"
//! dir   := ("+" | "-") ("X" | "Y" | "Z")
//! axis  := "X" | "Y" | "Z"
//! ```
//!
//! Whitespace is allowed around tokens. The canonical form
//! (via [`std::fmt::Display`]) carries no whitespace and omits
//! the `facing` threshold when it equals the default, so
//! `parse(canonical(s)) == s` and the canonical string is a
//! fixed point. Parse failures are
//! [`SelectorError::Parse`] with the byte offset of the
//! failure and what was expected there.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;

use crate::geom::PrimitiveData;

/// Maximum byte length of a selector string accepted by the
/// parser. Selector programs are names, not documents.
pub const SELECTOR_TEXT_MAX_BYTES: usize = 4096;
/// Maximum nesting depth of a selector expression (rim /
/// parentheses / combinator operands).
pub const SELECTOR_DEPTH_MAX: usize = 32;
/// Default `facing` threshold: dot(normal, direction) must be
/// at least √½, i.e. the normal lies within 45° of the
/// direction.
pub const FACING_MIN_DOT_DEFAULT: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Fraction of the bounding-box Y extent that forms the top /
/// bottom centroid slab.
pub const REGION_SLAB_FRACTION: f32 = 0.25;
/// A face belongs to `sides` when |unit normal Y| is below
/// this bound (the normal is horizontal-dominant).
pub const SIDE_NORMAL_Y_MAX: f32 = 0.5;
/// Relative tolerance (of the axis extent) within which a
/// vertex coordinate counts as attaining an axis extreme.
pub const EXTREME_TOLERANCE_REL: f32 = 1e-5;

/// A coordinate axis of the mesh's model space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    /// X axis (index 0).
    X,
    /// Y axis (index 1); the up axis in glTF model space.
    Y,
    /// Z axis (index 2).
    Z,
}

impl Axis {
    /// Position component index for this axis.
    pub fn index(self) -> usize {
        match self {
            Axis::X => 0,
            Axis::Y => 1,
            Axis::Z => 2,
        }
    }

    /// Axis letter as written in the selector grammar.
    pub fn letter(self) -> char {
        match self {
            Axis::X => 'X',
            Axis::Y => 'Y',
            Axis::Z => 'Z',
        }
    }
}

/// A signed axis direction, e.g. `+Y` or `-Z`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Direction {
    /// The axis.
    pub axis: Axis,
    /// +1.0 for `+`, −1.0 for `−`.
    pub sign: f32,
}

impl Direction {
    /// The unit vector for this direction.
    pub fn unit(self) -> [f32; 3] {
        let mut vector = [0.0f32; 3];
        vector[self.axis.index()] = self.sign;
        vector
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.sign < 0.0 { '-' } else { '+' };
        write!(f, "{}{}", sign, self.axis.letter())
    }
}

/// Which element class a selection addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementKind {
    /// Vertices (indices into the position list).
    Vertex,
    /// Triangular faces (indices into the face list; face `i`
    /// is index triple `3i..3i+3`).
    Face,
    /// Edges (indices into the derived edge list returned by
    /// [`derived_edges`]).
    Edge,
}

impl fmt::Display for ElementKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            ElementKind::Vertex => "vertex",
            ElementKind::Face => "face",
            ElementKind::Edge => "edge",
        };
        write!(f, "{name}")
    }
}

/// A semantic selector: a typed, composable value. Construct
/// directly in code, or parse from the string grammar with
/// [`Selector::parse`].
#[derive(Debug, Clone, PartialEq)]
pub enum Selector {
    /// Faces whose centroid lies in the top quarter slab of
    /// the bounding box along +Y.
    Top,
    /// Faces whose centroid lies in the bottom quarter slab
    /// along −Y.
    Bottom,
    /// Faces whose unit normal is horizontal-dominant.
    Sides,
    /// The edge loop bounding a face region: edges incident
    /// to at least one selected face and at least one
    /// unselected face, plus open-boundary edges incident to
    /// exactly one (selected) face. The operand must be a
    /// face selector.
    Rim(Box<Selector>),
    /// Faces whose unit normal dotted with `direction` is at
    /// least `min_dot`.
    Facing {
        /// Required facing direction.
        direction: Direction,
        /// Minimum dot product, in (0, 1].
        min_dot: f32,
    },
    /// Vertices attaining the maximum coordinate along `axis`
    /// (within [`EXTREME_TOLERANCE_REL`] of the extent).
    Highest(Axis),
    /// Vertices attaining the minimum coordinate along `axis`.
    Lowest(Axis),
    /// Union of two same-kind selections.
    Union(Box<Selector>, Box<Selector>),
    /// Intersection of two same-kind selections.
    Intersect(Box<Selector>, Box<Selector>),
    /// Difference of two same-kind selections.
    Difference(Box<Selector>, Box<Selector>),
}

impl Selector {
    /// The element kind this selector addresses, when it is
    /// fixed without a mesh. `Rim` of a non-face selector and
    /// kind-mismatched combinators are evaluation errors, so
    /// this returns the kind the selector *claims*; evaluation
    /// enforces it.
    pub fn kind(&self) -> ElementKind {
        match self {
            Selector::Top | Selector::Bottom | Selector::Sides | Selector::Facing { .. } => {
                ElementKind::Face
            }
            Selector::Rim(_) => ElementKind::Edge,
            Selector::Highest(_) | Selector::Lowest(_) => ElementKind::Vertex,
            Selector::Union(inner, _)
            | Selector::Intersect(inner, _)
            | Selector::Difference(inner, _) => inner.kind(),
        }
    }

    /// Parse a selector from the string grammar documented in
    /// this module. Bounded: at most
    /// [`SELECTOR_TEXT_MAX_BYTES`] bytes and
    /// [`SELECTOR_DEPTH_MAX`] nesting levels.
    pub fn parse(text: &str) -> Result<Selector, SelectorError> {
        if text.len() > SELECTOR_TEXT_MAX_BYTES {
            return Err(SelectorError::Parse {
                position: SELECTOR_TEXT_MAX_BYTES,
                detail: format!(
                    "selector text is {} bytes, over the {SELECTOR_TEXT_MAX_BYTES}-byte budget",
                    text.len()
                ),
            });
        }
        let mut parser = Parser {
            bytes: text.as_bytes(),
            position: 0,
            depth: 0,
        };
        let selector = parser.parse_expr()?;
        parser.skip_space();
        if parser.position != parser.bytes.len() {
            return Err(parser.error_here("end of selector"));
        }
        Ok(selector)
    }

    /// Evaluate this selector against a mesh, deriving the
    /// selection from the mesh's current geometry and
    /// topology. Pure: no caching, no state.
    pub fn evaluate(&self, mesh: &PrimitiveData) -> Result<Selection, SelectorError> {
        let view = MeshView::build(mesh)?;
        let (selection, _may_be_empty) = self.eval(&view)?;
        Ok(selection)
    }

    fn eval(&self, view: &MeshView) -> Result<(Selection, bool), SelectorError> {
        match self {
            Selector::Top => self.eval_region(view, Region::Top),
            Selector::Bottom => self.eval_region(view, Region::Bottom),
            Selector::Sides => self.eval_region(view, Region::Sides),
            Selector::Rim(inner) => self.eval_rim(view, inner),
            Selector::Facing { direction, min_dot } => {
                let unit = direction.unit();
                let mut indices = Vec::new();
                for (face, normal) in view.normals.iter().enumerate() {
                    if dot(*normal, unit) >= *min_dot {
                        indices.push(face);
                    }
                }
                self.finish(indices, ElementKind::Face, view)
            }
            Selector::Highest(axis) => self.eval_extreme(view, *axis, true),
            Selector::Lowest(axis) => self.eval_extreme(view, *axis, false),
            Selector::Union(left, right) => self.eval_combine(view, left, right, Combine::Union),
            Selector::Intersect(left, right) => {
                self.eval_combine(view, left, right, Combine::Intersect)
            }
            Selector::Difference(left, right) => {
                self.eval_combine(view, left, right, Combine::Difference)
            }
        }
    }

    /// Apply the empty-selection law to a base selector's
    /// result: empty is an `AbsentTarget` error.
    fn finish(
        &self,
        indices: Vec<usize>,
        kind: ElementKind,
        view: &MeshView,
    ) -> Result<(Selection, bool), SelectorError> {
        if indices.is_empty() {
            return Err(SelectorError::AbsentTarget {
                selector: self.to_string(),
                condition: view.condition_summary(),
            });
        }
        Ok((Selection { kind, indices }, false))
    }

    fn eval_region(
        &self,
        view: &MeshView,
        region: Region,
    ) -> Result<(Selection, bool), SelectorError> {
        let [min, max] = view.bounds;
        let extent_y = max[1] - min[1];
        let mut indices = Vec::new();
        for face in 0..view.face_count {
            let hit = match region {
                Region::Top => {
                    extent_y > 0.0
                        && view.centroid(face)[1] >= max[1] - REGION_SLAB_FRACTION * extent_y
                }
                Region::Bottom => {
                    extent_y > 0.0
                        && view.centroid(face)[1] <= min[1] + REGION_SLAB_FRACTION * extent_y
                }
                Region::Sides => view.normals[face][1].abs() < SIDE_NORMAL_Y_MAX,
            };
            if hit {
                indices.push(face);
            }
        }
        if matches!(region, Region::Top | Region::Bottom) && extent_y <= 0.0 {
            return Err(SelectorError::AbsentTarget {
                selector: self.to_string(),
                condition: format!(
                    "mesh has zero Y extent (all {} vertices at y={}); no top/bottom slab exists",
                    view.mesh.positions.len(),
                    min[1]
                ),
            });
        }
        self.finish(indices, ElementKind::Face, view)
    }

    fn eval_extreme(
        &self,
        view: &MeshView,
        axis: Axis,
        highest: bool,
    ) -> Result<(Selection, bool), SelectorError> {
        let component = axis.index();
        let [min, max] = view.bounds;
        let extent = max[component] - min[component];
        let tolerance = extent * EXTREME_TOLERANCE_REL + 1e-7;
        let extreme = if highest {
            max[component]
        } else {
            min[component]
        };
        let mut indices = Vec::new();
        for (vertex, position) in view.mesh.positions.iter().enumerate() {
            if (position[component] - extreme).abs() <= tolerance {
                indices.push(vertex);
            }
        }
        self.finish(indices, ElementKind::Vertex, view)
    }

    fn eval_rim(
        &self,
        view: &MeshView,
        inner: &Selector,
    ) -> Result<(Selection, bool), SelectorError> {
        let (region, _may_be_empty) = inner.eval(view)?;
        if region.kind != ElementKind::Face {
            return Err(SelectorError::KindMismatch {
                selector: self.to_string(),
                detail: format!(
                    "rim operand must select faces, but `{inner}` selects {}s",
                    region.kind
                ),
            });
        }
        let mut selected = vec![false; view.face_count];
        for &face in &region.indices {
            selected[face] = true;
        }
        // Incident face count per derived edge, and how many of
        // those faces are selected.
        let mut incident = vec![0usize; view.edges.len()];
        let mut incident_selected = vec![0usize; view.edges.len()];
        for face in 0..view.face_count {
            for corner in 0..3 {
                let a = view.mesh.indices[3 * face + corner] as usize;
                let b = view.mesh.indices[3 * face + (corner + 1) % 3] as usize;
                let edge = view.edge_index[&sorted_pair(a, b)];
                incident[edge] += 1;
                if selected[face] {
                    incident_selected[edge] += 1;
                }
            }
        }
        let mut indices = Vec::new();
        for edge in 0..view.edges.len() {
            let bounds_region = incident_selected[edge] > 0
                && (incident_selected[edge] < incident[edge] || incident[edge] == 1);
            if bounds_region {
                indices.push(edge);
            }
        }
        self.finish(indices, ElementKind::Edge, view)
    }

    fn eval_combine(
        &self,
        view: &MeshView,
        left: &Selector,
        right: &Selector,
        combine: Combine,
    ) -> Result<(Selection, bool), SelectorError> {
        let (left_sel, _) = left.eval(view)?;
        let (right_sel, _) = right.eval(view)?;
        if left_sel.kind != right_sel.kind {
            return Err(SelectorError::KindMismatch {
                selector: self.to_string(),
                detail: format!(
                    "operands select different kinds: `{left}` selects {}s, \
                     `{right}` selects {}s",
                    left_sel.kind, right_sel.kind
                ),
            });
        }
        let indices = match combine {
            Combine::Union => union_sorted(&left_sel.indices, &right_sel.indices),
            Combine::Intersect => intersect_sorted(&left_sel.indices, &right_sel.indices),
            Combine::Difference => difference_sorted(&left_sel.indices, &right_sel.indices),
        };
        // Combinator results may legitimately be empty (see the
        // module's empty-selection law).
        let may_be_empty = matches!(combine, Combine::Intersect | Combine::Difference);
        Ok((
            Selection {
                kind: left_sel.kind,
                indices,
            },
            may_be_empty,
        ))
    }
}

#[derive(Debug, Clone, Copy)]
enum Region {
    Top,
    Bottom,
    Sides,
}

#[derive(Debug, Clone, Copy)]
enum Combine {
    Union,
    Intersect,
    Difference,
}

/// Precedence used by the canonical `Display` form so it can
/// parenthesise exactly where re-parsing needs it.
fn precedence(selector: &Selector) -> u8 {
    match selector {
        Selector::Union(..) => 1,
        Selector::Difference(..) => 2,
        Selector::Intersect(..) => 3,
        _ => 4,
    }
}

fn fmt_child(f: &mut fmt::Formatter<'_>, child: &Selector, parent_precedence: u8) -> fmt::Result {
    if precedence(child) < parent_precedence {
        write!(f, "({child})")
    } else {
        write!(f, "{child}")
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Selector::Top => write!(f, "top"),
            Selector::Bottom => write!(f, "bottom"),
            Selector::Sides => write!(f, "sides"),
            Selector::Rim(inner) => write!(f, "rim({inner})"),
            Selector::Facing { direction, min_dot } => {
                if (*min_dot - FACING_MIN_DOT_DEFAULT).abs() < 1e-6 {
                    write!(f, "facing({direction})")
                } else {
                    write!(f, "facing({direction},{min_dot:.4})")
                }
            }
            Selector::Highest(axis) => write!(f, "highest({})", axis.letter()),
            Selector::Lowest(axis) => write!(f, "lowest({})", axis.letter()),
            Selector::Union(left, right) => {
                fmt_child(f, left, 1)?;
                write!(f, "|")?;
                fmt_child(f, right, 1)
            }
            Selector::Difference(left, right) => {
                fmt_child(f, left, 2)?;
                write!(f, "-")?;
                fmt_child(f, right, 2)
            }
            Selector::Intersect(left, right) => {
                fmt_child(f, left, 3)?;
                write!(f, "&")?;
                fmt_child(f, right, 3)
            }
        }
    }
}

impl std::str::FromStr for Selector {
    type Err = SelectorError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Selector::parse(text)
    }
}

/// The result of evaluating a selector: an element kind plus
/// the selected element indices, sorted ascending, duplicate
/// free. Indices are meaningful only against the mesh the
/// selection was evaluated on — they are an *output*, never a
/// stored addressing scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// Which element class `indices` addresses.
    pub kind: ElementKind,
    /// Selected element indices, ascending.
    pub indices: Vec<usize>,
}

impl Selection {
    /// True when the selection is empty. Only combinator
    /// results may legitimately be empty (module docs).
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The distinct vertex indices this selection touches:
    /// itself for a vertex selection, face corners for a face
    /// selection, edge endpoints for an edge selection.
    pub fn vertices(&self, mesh: &PrimitiveData) -> Vec<usize> {
        let mut vertices: Vec<usize> = match self.kind {
            ElementKind::Vertex => self.indices.clone(),
            ElementKind::Face => {
                let mut found = Vec::new();
                for &face in &self.indices {
                    for corner in 0..3 {
                        found.push(mesh.indices[3 * face + corner] as usize);
                    }
                }
                found
            }
            ElementKind::Edge => {
                let edges = derived_edges(mesh);
                let mut found = Vec::new();
                for &edge in &self.indices {
                    found.push(edges[edge][0] as usize);
                    found.push(edges[edge][1] as usize);
                }
                found
            }
        };
        vertices.sort_unstable();
        vertices.dedup();
        vertices
    }
}

/// Derive a mesh's edge list deterministically: undirected
/// vertex pairs in order of first appearance over the face
/// list, each pair sorted ascending. Edge indices in a
/// [`Selection`] address this list.
pub fn derived_edges(mesh: &PrimitiveData) -> Vec<[u32; 2]> {
    let mut edges: Vec<[u32; 2]> = Vec::new();
    let mut index_of: HashMap<(usize, usize), usize> = HashMap::new();
    for face in mesh.indices.chunks_exact(3) {
        for corner in 0..3 {
            let pair = sorted_pair(face[corner] as usize, face[(corner + 1) % 3] as usize);
            if let Entry::Vacant(slot) = index_of.entry(pair) {
                slot.insert(edges.len());
                edges.push([pair.0 as u32, pair.1 as u32]);
            }
        }
    }
    edges
}

fn sorted_pair(a: usize, b: usize) -> (usize, usize) {
    if a <= b { (a, b) } else { (b, a) }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn union_sorted(left: &[usize], right: &[usize]) -> Vec<usize> {
    let mut merged = Vec::with_capacity(left.len() + right.len());
    merged.extend_from_slice(left);
    merged.extend_from_slice(right);
    merged.sort_unstable();
    merged.dedup();
    merged
}

fn intersect_sorted(left: &[usize], right: &[usize]) -> Vec<usize> {
    left.iter()
        .filter(|index| right.binary_search(index).is_ok())
        .copied()
        .collect()
}

fn difference_sorted(left: &[usize], right: &[usize]) -> Vec<usize> {
    left.iter()
        .filter(|index| right.binary_search(index).is_err())
        .copied()
        .collect()
}

/// Everything a selector evaluation derives from a mesh, built
/// once per evaluation and dropped after it: bounds, face
/// normals, centroids, and the derived edge list. Nothing here
/// outlives the call — that is what makes selectors pure.
struct MeshView<'a> {
    mesh: &'a PrimitiveData,
    face_count: usize,
    bounds: [[f32; 3]; 2],
    normals: Vec<[f32; 3]>,
    edges: Vec<[u32; 2]>,
    edge_index: HashMap<(usize, usize), usize>,
}

impl<'a> MeshView<'a> {
    fn build(mesh: &'a PrimitiveData) -> Result<MeshView<'a>, SelectorError> {
        if mesh.positions.is_empty() {
            return Err(SelectorError::EmptyMesh);
        }
        for (vertex, position) in mesh.positions.iter().enumerate() {
            if !position.iter().all(|component| component.is_finite()) {
                return Err(SelectorError::InvalidMesh {
                    detail: format!("position {vertex} is not finite: {position:?}"),
                });
            }
        }
        if mesh.indices.len() % 3 != 0 {
            return Err(SelectorError::InvalidMesh {
                detail: format!(
                    "index list length {} is not a multiple of 3 (triangles only)",
                    mesh.indices.len()
                ),
            });
        }
        for (slot, &vertex) in mesh.indices.iter().enumerate() {
            if vertex as usize >= mesh.positions.len() {
                return Err(SelectorError::InvalidMesh {
                    detail: format!(
                        "index slot {slot} references vertex {vertex}, \
                         but the mesh has {} vertices",
                        mesh.positions.len()
                    ),
                });
            }
        }
        let mut min = mesh.positions[0];
        let mut max = mesh.positions[0];
        for position in &mesh.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(position[axis]);
                max[axis] = max[axis].max(position[axis]);
            }
        }
        let face_count = mesh.indices.len() / 3;
        let mut normals = Vec::with_capacity(face_count);
        for face in 0..face_count {
            normals.push(face_normal(mesh, face)?);
        }
        let edges = derived_edges(mesh);
        let mut edge_index = HashMap::with_capacity(edges.len());
        for (index, edge) in edges.iter().enumerate() {
            edge_index.insert((edge[0] as usize, edge[1] as usize), index);
        }
        Ok(MeshView {
            mesh,
            face_count,
            bounds: [min, max],
            normals,
            edges,
            edge_index,
        })
    }

    fn centroid(&self, face: usize) -> [f32; 3] {
        let mut centroid = [0.0f32; 3];
        for corner in 0..3 {
            let position = self.mesh.positions[self.mesh.indices[3 * face + corner] as usize];
            for axis in 0..3 {
                centroid[axis] += position[axis] / 3.0;
            }
        }
        centroid
    }

    fn condition_summary(&self) -> String {
        format!(
            "mesh has {} vertices, {} faces, bounds min {:?} max {:?}",
            self.mesh.positions.len(),
            self.face_count,
            self.bounds[0],
            self.bounds[1]
        )
    }
}

fn face_normal(mesh: &PrimitiveData, face: usize) -> Result<[f32; 3], SelectorError> {
    let a = mesh.positions[mesh.indices[3 * face] as usize];
    let b = mesh.positions[mesh.indices[3 * face + 1] as usize];
    let c = mesh.positions[mesh.indices[3 * face + 2] as usize];
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let cross = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    let length = dot(cross, cross).sqrt();
    if length <= 1e-12 {
        return Err(SelectorError::InvalidMesh {
            detail: format!("face {face} is degenerate (zero-area); it has no normal"),
        });
    }
    Ok([cross[0] / length, cross[1] / length, cross[2] / length])
}

/// Demonstration mesh operation consuming a selector instead of
/// raw indices: displace every vertex the selection touches by
/// `delta`, returning how many distinct vertices moved.
///
/// No pre-existing meshfit operation accepted an index
/// selection to mutate (the crate's ops are whole-mesh stages),
/// so this is the minimal op that proves the integration
/// shape: resolve the selector against the mesh *as it is now*,
/// then act on the resolved vertices. A selector that fails
/// (absent target, kind mismatch) fails the op before any
/// vertex moves — validate, then commit.
pub fn displace_selected(
    mesh: &mut PrimitiveData,
    selector: &Selector,
    delta: [f32; 3],
) -> Result<usize, SelectorError> {
    if !delta.iter().all(|component| component.is_finite()) {
        return Err(SelectorError::InvalidMesh {
            detail: format!("displacement delta is not finite: {delta:?}"),
        });
    }
    let selection = selector.evaluate(mesh)?;
    let vertices = selection.vertices(mesh);
    for &vertex in &vertices {
        for axis in 0..3 {
            mesh.positions[vertex][axis] += delta[axis];
        }
    }
    Ok(vertices.len())
}

/// Every way selector parsing or evaluation can refuse.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectorError {
    /// The selector string is malformed. `position` is the
    /// byte offset at which parsing failed; `detail` says what
    /// was expected there.
    Parse {
        /// Byte offset into the input string.
        position: usize,
        /// What was expected at that offset.
        detail: String,
    },
    /// A base selector matched nothing on this mesh.
    AbsentTarget {
        /// The selector's canonical string.
        selector: String,
        /// The mesh condition that makes the target absent.
        condition: String,
    },
    /// A combinator or `rim` operand selected the wrong
    /// element kind.
    KindMismatch {
        /// The offending selector's canonical string.
        selector: String,
        /// Which kinds collided.
        detail: String,
    },
    /// The mesh has no vertices at all.
    EmptyMesh,
    /// The mesh geometry is not selector-evaluable (non-finite
    /// positions, a non-triangle index list, an out-of-range
    /// index, a degenerate face).
    InvalidMesh {
        /// The specific defect.
        detail: String,
    },
}

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelectorError::Parse { position, detail } => {
                write!(f, "selector parse error at byte {position}: {detail}")
            }
            SelectorError::AbsentTarget {
                selector,
                condition,
            } => {
                write!(
                    f,
                    "selector `{selector}` matched nothing: {condition}; \
                     an absent target is an error, not an empty selection"
                )
            }
            SelectorError::KindMismatch { selector, detail } => {
                write!(f, "selector `{selector}` kind mismatch: {detail}")
            }
            SelectorError::EmptyMesh => {
                write!(f, "selector evaluated on a mesh with no vertices")
            }
            SelectorError::InvalidMesh { detail } => {
                write!(f, "mesh is not selector-evaluable: {detail}")
            }
        }
    }
}

impl std::error::Error for SelectorError {}

/// Recursive-descent parser for the selector grammar. Depth is
/// counted explicitly and capped at [`SELECTOR_DEPTH_MAX`];
/// recursion depth follows the counted depth, so the cap is
/// also the stack bound.
struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    depth: usize,
}

impl Parser<'_> {
    fn error_here(&self, expected: &str) -> SelectorError {
        let found = match self.bytes.get(self.position) {
            Some(byte) => format!("found `{}`", *byte as char),
            None => "found end of input".to_string(),
        };
        SelectorError::Parse {
            position: self.position,
            detail: format!("expected {expected}, {found}"),
        }
    }

    fn skip_space(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            self.position += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_space();
        self.bytes.get(self.position).copied()
    }

    fn expect(&mut self, byte: u8, expected: &str) -> Result<(), SelectorError> {
        if self.peek() == Some(byte) {
            self.position += 1;
            Ok(())
        } else {
            Err(self.error_here(expected))
        }
    }

    fn parse_expr(&mut self) -> Result<Selector, SelectorError> {
        self.depth += 1;
        if self.depth > SELECTOR_DEPTH_MAX {
            return Err(SelectorError::Parse {
                position: self.position,
                detail: format!("nesting deeper than the {SELECTOR_DEPTH_MAX}-level budget"),
            });
        }
        let result = self.parse_union();
        self.depth -= 1;
        result
    }

    fn parse_union(&mut self) -> Result<Selector, SelectorError> {
        let mut left = self.parse_difference()?;
        while self.peek() == Some(b'|') {
            self.position += 1;
            let right = self.parse_difference()?;
            left = Selector::Union(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_difference(&mut self) -> Result<Selector, SelectorError> {
        let mut left = self.parse_intersect()?;
        while self.peek() == Some(b'-') {
            self.position += 1;
            let right = self.parse_intersect()?;
            left = Selector::Difference(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_intersect(&mut self) -> Result<Selector, SelectorError> {
        let mut left = self.parse_atom()?;
        while self.peek() == Some(b'&') {
            self.position += 1;
            let right = self.parse_atom()?;
            left = Selector::Intersect(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_atom(&mut self) -> Result<Selector, SelectorError> {
        match self.peek() {
            Some(b'(') => {
                self.position += 1;
                let inner = self.parse_expr()?;
                self.expect(b')', "`)` closing the group")?;
                Ok(inner)
            }
            Some(byte) if byte.is_ascii_alphabetic() => self.parse_named(),
            _ => Err(self.error_here("a selector (`top`, `rim(...)`, `facing(...)`, ...)")),
        }
    }

    fn parse_ident(&mut self) -> String {
        let start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        {
            self.position += 1;
        }
        String::from_utf8_lossy(&self.bytes[start..self.position]).into_owned()
    }

    fn parse_named(&mut self) -> Result<Selector, SelectorError> {
        let start = self.position;
        let name = self.parse_ident();
        match name.as_str() {
            "top" => Ok(Selector::Top),
            "bottom" => Ok(Selector::Bottom),
            "sides" => Ok(Selector::Sides),
            "rim" => {
                self.expect(b'(', "`(` after `rim`")?;
                let inner = self.parse_expr()?;
                self.expect(b')', "`)` closing `rim(...)`")?;
                Ok(Selector::Rim(Box::new(inner)))
            }
            "facing" => {
                self.expect(b'(', "`(` after `facing`")?;
                let direction = self.parse_direction()?;
                let min_dot = if self.peek() == Some(b',') {
                    self.position += 1;
                    self.parse_threshold()?
                } else {
                    FACING_MIN_DOT_DEFAULT
                };
                self.expect(b')', "`)` closing `facing(...)`")?;
                Ok(Selector::Facing { direction, min_dot })
            }
            "highest" | "lowest" => {
                self.expect(b'(', "`(` after the extremal selector name")?;
                let axis = self.parse_axis()?;
                self.expect(b')', "`)` closing the extremal selector")?;
                if name == "highest" {
                    Ok(Selector::Highest(axis))
                } else {
                    Ok(Selector::Lowest(axis))
                }
            }
            _ => Err(SelectorError::Parse {
                position: start,
                detail: format!(
                    "unknown selector name `{name}`; known names are \
                     top, bottom, sides, rim, facing, highest, lowest"
                ),
            }),
        }
    }

    fn parse_direction(&mut self) -> Result<Direction, SelectorError> {
        let sign = match self.peek() {
            Some(b'+') => {
                self.position += 1;
                1.0
            }
            Some(b'-') => {
                self.position += 1;
                -1.0
            }
            _ => return Err(self.error_here("a direction sign (`+` or `-`)")),
        };
        let axis = self.parse_axis()?;
        Ok(Direction { axis, sign })
    }

    fn parse_axis(&mut self) -> Result<Axis, SelectorError> {
        match self.peek() {
            Some(b'X') => {
                self.position += 1;
                Ok(Axis::X)
            }
            Some(b'Y') => {
                self.position += 1;
                Ok(Axis::Y)
            }
            Some(b'Z') => {
                self.position += 1;
                Ok(Axis::Z)
            }
            _ => Err(self.error_here("an axis letter (`X`, `Y`, or `Z`)")),
        }
    }

    fn parse_threshold(&mut self) -> Result<f32, SelectorError> {
        let start = self.position;
        self.skip_space();
        let digits_start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
        {
            self.position += 1;
        }
        let text = String::from_utf8_lossy(&self.bytes[digits_start..self.position]).into_owned();
        let value: f32 = text.parse().map_err(|_| SelectorError::Parse {
            position: start,
            detail: format!("expected a numeric threshold in (0, 1], found `{text}`"),
        })?;
        if !value.is_finite() || value <= 0.0 || value > 1.0 {
            return Err(SelectorError::Parse {
                position: start,
                detail: format!("threshold {value} is outside (0, 1]"),
            });
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::box_mesh;

    fn mesh_from(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> PrimitiveData {
        PrimitiveData {
            positions,
            normals: None,
            uvs: None,
            indices,
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    fn box_data(size: [f32; 3]) -> PrimitiveData {
        let (positions, indices) = box_mesh(size);
        mesh_from(positions, indices)
    }

    /// An outward-wound unit box (normals point away from the
    /// interior), for the winding-sensitive `facing` tests.
    fn outward_box() -> PrimitiveData {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let indices = vec![
            0, 2, 1, 0, 3, 2, // back (-Z)
            4, 5, 6, 4, 6, 7, // front (+Z)
            0, 1, 5, 0, 5, 4, // bottom (-Y)
            3, 7, 6, 3, 6, 2, // top (+Y)
            0, 4, 7, 0, 7, 3, // left (-X)
            1, 2, 6, 1, 6, 5, // right (+X)
        ];
        mesh_from(positions, indices)
    }

    fn parse(text: &str) -> Selector {
        Selector::parse(text).expect("test selector parses")
    }

    // ---- validation: named regions on the box fixture ----

    #[test]
    fn top_and_bottom_select_the_slab_faces() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        // box_mesh face order: back 0-1, front 2-3, left 4-5,
        // right 6-7, top 8-9, bottom 10-11.
        assert_eq!(parse("top").evaluate(&mesh).unwrap().indices, vec![8, 9]);
        assert_eq!(
            parse("bottom").evaluate(&mesh).unwrap().indices,
            vec![10, 11]
        );
    }

    #[test]
    fn sides_select_the_horizontal_normal_faces() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        assert_eq!(
            parse("sides").evaluate(&mesh).unwrap().indices,
            vec![0, 1, 2, 3, 4, 5, 6, 7]
        );
    }

    #[test]
    fn rim_of_top_is_the_top_perimeter_loop() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        let selection = parse("rim(top)").evaluate(&mesh).unwrap();
        assert_eq!(selection.kind, ElementKind::Edge);
        let edges = derived_edges(&mesh);
        let mut pairs: Vec<[u32; 2]> = selection.indices.iter().map(|&edge| edges[edge]).collect();
        pairs.sort_unstable();
        assert_eq!(pairs, vec![[2, 3], [2, 6], [3, 7], [6, 7]]);
    }

    #[test]
    fn facing_selects_faces_toward_the_direction() {
        let mesh = outward_box();
        // Outward box face order: back 0-1, front 2-3,
        // bottom 4-5, top 6-7, left 8-9, right 10-11.
        assert_eq!(
            parse("facing(+Y)").evaluate(&mesh).unwrap().indices,
            vec![6, 7]
        );
        assert_eq!(
            parse("facing(-Z)").evaluate(&mesh).unwrap().indices,
            vec![0, 1]
        );
        // A loose threshold admits the perpendicular faces too
        // (dot 0 >= -0.5 is false; use threshold semantics:
        // dot >= 0.0 admits everything not facing away).
        let wide = Selector::Facing {
            direction: Direction {
                axis: Axis::Y,
                sign: 1.0,
            },
            min_dot: 0.0,
        };
        assert_eq!(wide.evaluate(&mesh).unwrap().indices.len(), 10);
    }

    #[test]
    fn extremal_selectors_pick_the_extreme_vertices() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        assert_eq!(
            parse("highest(Y)").evaluate(&mesh).unwrap().indices,
            vec![2, 3, 6, 7]
        );
        assert_eq!(
            parse("lowest(Y)").evaluate(&mesh).unwrap().indices,
            vec![0, 1, 4, 5]
        );
        assert_eq!(
            parse("highest(X)").evaluate(&mesh).unwrap().indices,
            vec![1, 2, 5, 6]
        );
    }

    #[test]
    fn combinators_compose_same_kind_selections() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        assert_eq!(
            parse("top|bottom").evaluate(&mesh).unwrap().indices,
            vec![8, 9, 10, 11]
        );
        assert_eq!(
            parse("sides-top").evaluate(&mesh).unwrap().indices,
            vec![0, 1, 2, 3, 4, 5, 6, 7]
        );
        assert_eq!(
            parse("rim(top|sides)").evaluate(&mesh).unwrap().kind,
            ElementKind::Edge
        );
    }

    // ---- validation: determinism and stability ----

    #[test]
    fn evaluation_is_deterministic() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        for text in ["top", "rim(top)", "highest(Y)", "sides|top"] {
            let selector = parse(text);
            assert_eq!(
                selector.evaluate(&mesh).unwrap(),
                selector.evaluate(&mesh).unwrap(),
                "selector {text} is not deterministic"
            );
        }
    }

    #[test]
    fn selection_is_stable_across_a_serialise_round_trip() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        // Serialise the geometry through JSON and rebuild the
        // mesh value from the parsed form: a no-op round trip.
        let positions_json = serde_json::to_string(&mesh.positions).unwrap();
        let indices_json = serde_json::to_string(&mesh.indices).unwrap();
        let positions: Vec<[f32; 3]> = serde_json::from_str(&positions_json).unwrap();
        let indices: Vec<u32> = serde_json::from_str(&indices_json).unwrap();
        let rebuilt = mesh_from(positions, indices);
        let cloned = mesh.clone();
        for text in [
            "top",
            "bottom",
            "sides",
            "rim(top)",
            "highest(Y)",
            "lowest(Z)",
        ] {
            let selector = parse(text);
            let expected = selector.evaluate(&mesh).unwrap();
            assert_eq!(selector.evaluate(&rebuilt).unwrap(), expected, "{text}");
            assert_eq!(selector.evaluate(&cloned).unwrap(), expected, "{text}");
        }
    }

    #[test]
    fn parser_round_trips_through_the_canonical_string() {
        for canonical in [
            "top",
            "bottom",
            "sides",
            "rim(top)",
            "facing(+Y)",
            "facing(-Z,0.9000)",
            "highest(Y)",
            "lowest(X)",
            "top|bottom",
            "top&bottom",
            "sides-top",
            "rim(top|sides)",
            "(top|bottom)&sides",
        ] {
            let selector = parse(canonical);
            assert_eq!(selector.to_string(), canonical, "canonical form drifted");
            assert_eq!(parse(&selector.to_string()), selector);
        }
        // Whitespace and a redundant group canonicalise away.
        assert_eq!(parse(" rim( top ) ").to_string(), "rim(top)");
        assert_eq!(parse("facing( +Y , 0.9 )").to_string(), "facing(+Y,0.9000)");
    }

    // ---- validation: the demonstration op ----

    #[test]
    fn displace_selected_moves_only_the_selected_vertices() {
        let mut mesh = box_data([2.0, 3.0, 2.0]);
        let moved = displace_selected(&mut mesh, &parse("highest(Y)"), [0.0, 1.0, 0.0]).unwrap();
        assert_eq!(moved, 4);
        for vertex in [2, 3, 6, 7] {
            assert_eq!(mesh.positions[vertex][1], 4.0);
        }
        for vertex in [0, 1, 4, 5] {
            assert_eq!(mesh.positions[vertex][1], 0.0);
        }
        // A rim selection moves the rim loop's endpoints.
        let mut mesh = box_data([2.0, 3.0, 2.0]);
        let moved = displace_selected(&mut mesh, &parse("rim(top)"), [0.0, 0.5, 0.0]).unwrap();
        assert_eq!(moved, 4);
        assert_eq!(mesh.positions[2][1], 3.5);
        assert_eq!(mesh.positions[0][1], 0.0);
    }

    // ---- adversarial ----

    #[test]
    fn absent_targets_fail_loudly() {
        // A single horizontal triangle: it is its own top and
        // bottom slab, but nothing on it is a side, and no rim
        // region distinct from it exists for `sides`.
        let flat = mesh_from(
            vec![[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 1.0]],
            vec![0, 1, 2],
        );
        let error = parse("sides").evaluate(&flat).unwrap_err();
        match &error {
            SelectorError::AbsentTarget {
                selector,
                condition,
            } => {
                assert_eq!(selector, "sides");
                assert!(condition.contains("1 faces"), "condition: {condition}");
            }
            other => panic!("expected AbsentTarget, got {other:?}"),
        }
        assert!(parse("rim(sides)").evaluate(&flat).is_err());
        // A threshold no face meets is likewise absent, named:
        // the flat triangle's normal points along -Y, so a
        // +Y threshold of exactly 1.0 can never be met.
        let error = parse("facing(+Y,1.0000)").evaluate(&flat).unwrap_err();
        assert!(matches!(error, SelectorError::AbsentTarget { .. }));
        // An empty mesh refuses by name, not by empty result.
        let empty = mesh_from(Vec::new(), Vec::new());
        assert_eq!(parse("top").evaluate(&empty), Err(SelectorError::EmptyMesh));
    }

    #[test]
    fn combinator_emptiness_is_legitimate_and_documented() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        // top and bottom are both non-empty and disjoint: the
        // intersection is legitimately empty, not an error.
        let selection = parse("top&bottom").evaluate(&mesh).unwrap();
        assert!(selection.is_empty());
        assert_eq!(selection.kind, ElementKind::Face);
        let selection = parse("top-top").evaluate(&mesh).unwrap();
        assert!(selection.is_empty());
    }

    #[test]
    fn kind_mismatches_are_errors() {
        let mesh = box_data([2.0, 3.0, 2.0]);
        let error = parse("top|highest(Y)").evaluate(&mesh).unwrap_err();
        assert!(
            matches!(error, SelectorError::KindMismatch { .. }),
            "{error}"
        );
        let error = parse("rim(highest(Y))").evaluate(&mesh).unwrap_err();
        assert!(
            matches!(error, SelectorError::KindMismatch { .. }),
            "{error}"
        );
    }

    #[test]
    fn malformed_selector_strings_are_rejected_precisely() {
        for (text, position) in [
            ("facing(Y)", 7),  // missing direction sign
            ("highest(Q)", 8), // unknown axis
            ("middle", 0),     // unknown name
            ("top)", 3),       // trailing junk
            ("", 0),           // empty input
        ] {
            match Selector::parse(text) {
                Err(SelectorError::Parse {
                    position: at,
                    detail,
                }) => {
                    assert_eq!(at, position, "input {text:?}: {detail}");
                }
                other => panic!("input {text:?}: expected parse error, got {other:?}"),
            }
        }
        for text in [
            "rim(top",           // unclosed call
            "facing(+Y,1.5)",    // threshold out of range
            "facing(+Y,0)",      // threshold out of range
            "facing(+Y,banana)", // non-numeric threshold
            "top|",              // dangling operator
            "rim()",             // empty operand
        ] {
            assert!(
                matches!(Selector::parse(text), Err(SelectorError::Parse { .. })),
                "input {text:?} must be a parse error"
            );
        }
        // Nesting past the depth budget is refused, not recursed.
        let deep = format!("{}top{}", "rim(".repeat(40), ")".repeat(40));
        assert!(matches!(
            Selector::parse(&deep),
            Err(SelectorError::Parse { .. })
        ));
        // Over-budget input is refused before parsing.
        let long = "top|".repeat(2000);
        assert!(matches!(
            Selector::parse(&long),
            Err(SelectorError::Parse { .. })
        ));
    }

    #[test]
    fn selectors_resolve_against_new_geometry_after_an_edit() {
        let mut mesh = box_data([2.0, 3.0, 2.0]);
        let selector = parse("highest(Y)");
        assert_eq!(selector.evaluate(&mesh).unwrap().indices, vec![2, 3, 6, 7]);
        // Edit the geometry: raise vertex 0 above every other.
        // The same selector value, re-evaluated, must follow
        // the new geometry — there is no cache to go stale.
        mesh.positions[0][1] = 9.0;
        assert_eq!(selector.evaluate(&mesh).unwrap().indices, vec![0]);
        // And the op built on it acts on the new extreme.
        let moved = displace_selected(&mut mesh, &selector, [0.0, 1.0, 0.0]).unwrap();
        assert_eq!(moved, 1);
        assert_eq!(mesh.positions[0][1], 10.0);
    }

    #[test]
    fn invalid_meshes_are_refused_not_panicked() {
        // Out-of-range index.
        let broken = mesh_from(vec![[0.0, 0.0, 0.0]], vec![0, 1, 2]);
        assert!(matches!(
            parse("top").evaluate(&broken),
            Err(SelectorError::InvalidMesh { .. })
        ));
        // Non-finite position.
        let nan = mesh_from(
            vec![[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![0, 1, 2],
        );
        assert!(matches!(
            parse("top").evaluate(&nan),
            Err(SelectorError::InvalidMesh { .. })
        ));
        // Degenerate (zero-area) face.
        let degenerate = mesh_from(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            vec![0, 1, 2],
        );
        assert!(matches!(
            parse("sides").evaluate(&degenerate),
            Err(SelectorError::InvalidMesh { .. })
        ));
    }
}
