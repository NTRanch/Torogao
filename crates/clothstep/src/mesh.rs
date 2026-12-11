//! The validated cloth mesh: state, rest-pose data, and springs.

use crate::vec;
use crate::{ClothError, Vec3};
use std::collections::{BTreeMap, BTreeSet};

/// Minimum rest-triangle area; at or below this a triangle is
/// degenerate and its `Dm` inverse does not exist.
pub(crate) const REST_AREA_MIN: f64 = 1e-14;

/// A stitch spring binding two vertices:
/// `Psi = (k / 2) * (||xi - xj|| - rest_length)^2`.
#[derive(Debug, Clone, PartialEq)]
pub struct Stitch {
    /// First vertex index.
    pub a: usize,
    /// Second vertex index.
    pub b: usize,
    /// Rest length; non-negative and finite.
    pub rest_length: f64,
    /// Spring stiffness `k`; non-negative and finite.
    pub stiffness: f64,
}

/// An anchor spring binding a vertex toward a moving target point:
/// `Psi = (k / 2) * ||x_vertex - target||^2`. This is the
/// cloth-on-character pin mechanism.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// Bound vertex index.
    pub vertex: usize,
    /// Target point (may move between steps).
    pub target: Vec3,
    /// Spring stiffness `k`; non-negative and finite.
    pub stiffness: f64,
}

/// Per-triangle rest data: the inverse of the 2x2 rest matrix `Dm`
/// and the rest area.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TriRest {
    pub dm_inv: [[f64; 2]; 2],
    pub area: f64,
}

/// A quadratic spring derived from the mesh (bending) with unit
/// stiffness; the stiffness comes from `Params` at evaluation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UnitSpring {
    pub a: usize,
    pub b: usize,
    pub rest_length: f64,
}

/// A validated cloth. Construction checks every index, finiteness,
/// and rest-triangle non-degeneracy; a `Cloth` value is therefore
/// always safe to evaluate and step. Pinned vertices have inverse
/// mass exactly 0 and never move.
#[derive(Debug, Clone, PartialEq)]
pub struct Cloth {
    pub(crate) positions: Vec<Vec3>,
    pub(crate) velocities: Vec<Vec3>,
    pub(crate) masses: Vec<f64>,
    pub(crate) inv_masses: Vec<f64>,
    pub(crate) pinned: Vec<bool>,
    pub(crate) triangles: Vec<[usize; 3]>,
    pub(crate) tri_rest: Vec<TriRest>,
    pub(crate) bending_springs: Vec<UnitSpring>,
    pub(crate) edges: Vec<[usize; 2]>,
    pub(crate) stitches: Vec<Stitch>,
    pub(crate) anchors: Vec<Anchor>,
}

impl Cloth {
    /// Build and validate a cloth from its rest pose. The supplied
    /// positions are the rest pose: membrane `Dm` inverses,
    /// bending-spring rest lengths, and the edge set are derived
    /// from them.
    ///
    /// # Errors
    /// Typed [`ClothError`] on length mismatch, non-finite data,
    /// non-positive mass, out-of-range indices, degenerate rest
    /// triangles, or invalid spring data. No panics on bad input.
    pub fn new(
        positions: Vec<Vec3>,
        velocities: Vec<Vec3>,
        masses: Vec<f64>,
        pinned: Vec<bool>,
        triangles: Vec<[usize; 3]>,
        stitches: Vec<Stitch>,
        anchors: Vec<Anchor>,
    ) -> Result<Self, ClothError> {
        let count = positions.len();
        check_lengths(&velocities, &masses, &pinned, count)?;
        check_state(&positions, &velocities, &masses, &pinned)?;
        check_triangles(&triangles, count)?;
        check_stitches(&stitches, count)?;
        check_anchors(&anchors, count)?;
        let tri_rest = rest_data(&positions, &triangles)?;
        let bending_springs = derive_bending(&positions, &triangles);
        let edges = derive_edges(&triangles);
        let inv_masses = inv_masses(&masses, &pinned);
        Ok(Self {
            positions,
            velocities,
            masses,
            inv_masses,
            pinned,
            triangles,
            tri_rest,
            bending_springs,
            edges,
            stitches,
            anchors,
        })
    }

    /// Current positions, in vertex index order.
    pub fn positions(&self) -> &[Vec3] {
        &self.positions
    }

    /// Current velocities, in vertex index order.
    pub fn velocities(&self) -> &[Vec3] {
        &self.velocities
    }

    /// Replace velocities (e.g. to drive a vertex at a collider in
    /// a test, or to apply an external impulse between steps).
    ///
    /// # Errors
    /// [`ClothError`] on length mismatch or non-finite data;
    /// rejected input leaves the state unchanged.
    pub fn set_velocities(&mut self, velocities: Vec<Vec3>) -> Result<(), ClothError> {
        if velocities.len() != self.positions.len() {
            return Err(ClothError::LengthMismatch {
                what: "velocities",
                expected: self.positions.len(),
                actual: velocities.len(),
            });
        }
        for (index, velocity) in velocities.iter().enumerate() {
            if !vec::is_finite(*velocity) {
                return Err(ClothError::NonFinite {
                    what: "velocities",
                    index,
                });
            }
        }
        self.velocities = velocities;
        Ok(())
    }

    /// Replace every anchor's target point, in anchor order.
    /// This is the moving-pin mechanism for cloth on an animated
    /// body: anchors are authored once (vertex + stiffness) and
    /// their targets are re-driven per step as the body moves.
    /// Added for the B3/B4 scenario harness; rest data, springs,
    /// and state are untouched.
    ///
    /// # Errors
    /// [`ClothError::LengthMismatch`] when the count differs
    /// from the anchor count, [`ClothError::NonFinite`] on a
    /// non-finite target. Rejected input leaves every target
    /// unchanged.
    pub fn update_anchor_targets(&mut self, targets: &[Vec3]) -> Result<(), ClothError> {
        if targets.len() != self.anchors.len() {
            return Err(ClothError::LengthMismatch {
                what: "anchor targets",
                expected: self.anchors.len(),
                actual: targets.len(),
            });
        }
        for (index, target) in targets.iter().enumerate() {
            if !vec::is_finite(*target) {
                return Err(ClothError::NonFinite {
                    what: "anchor targets",
                    index,
                });
            }
        }
        for (anchor, target) in self.anchors.iter_mut().zip(targets.iter()) {
            anchor.target = *target;
        }
        Ok(())
    }

    /// Current anchor targets, in anchor order.
    pub fn anchor_targets(&self) -> Vec<Vec3> {
        self.anchors.iter().map(|anchor| anchor.target).collect()
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Triangle index triples.
    pub fn triangles(&self) -> &[[usize; 3]] {
        &self.triangles
    }

    /// Per-vertex masses.
    pub fn masses(&self) -> &[f64] {
        &self.masses
    }

    /// Per-vertex inverse masses; exactly 0 for pinned vertices.
    pub fn inv_masses(&self) -> &[f64] {
        &self.inv_masses
    }

    /// Per-vertex pinned flags.
    pub fn pinned(&self) -> &[bool] {
        &self.pinned
    }

    /// Whether vertex `index` is pinned. Out-of-range indices
    /// report `false` rather than panicking.
    pub fn is_pinned(&self, index: usize) -> bool {
        self.pinned.get(index).copied().unwrap_or(false)
    }
}

fn check_lengths(
    velocities: &[Vec3],
    masses: &[f64],
    pinned: &[bool],
    count: usize,
) -> Result<(), ClothError> {
    let arrays: [(&'static str, usize); 3] = [
        ("velocities", velocities.len()),
        ("masses", masses.len()),
        ("pinned", pinned.len()),
    ];
    for (what, actual) in arrays {
        if actual != count {
            return Err(ClothError::LengthMismatch {
                what,
                expected: count,
                actual,
            });
        }
    }
    Ok(())
}

fn check_state(
    positions: &[Vec3],
    velocities: &[Vec3],
    masses: &[f64],
    pinned: &[bool],
) -> Result<(), ClothError> {
    for (index, position) in positions.iter().enumerate() {
        if !vec::is_finite(*position) {
            return Err(ClothError::NonFinite {
                what: "positions",
                index,
            });
        }
        if !vec::is_finite(velocities[index]) {
            return Err(ClothError::NonFinite {
                what: "velocities",
                index,
            });
        }
        let mass = masses[index];
        if !mass.is_finite() {
            return Err(ClothError::NonFinite {
                what: "masses",
                index,
            });
        }
        if mass <= 0.0 && !pinned[index] {
            return Err(ClothError::NonPositiveMass { index, mass });
        }
    }
    Ok(())
}

fn check_index(what: &'static str, index: usize, count: usize) -> Result<(), ClothError> {
    if index >= count {
        return Err(ClothError::IndexOutOfRange {
            what,
            index,
            vertex_count: count,
        });
    }
    Ok(())
}

fn check_triangles(triangles: &[[usize; 3]], count: usize) -> Result<(), ClothError> {
    for triangle in triangles {
        for &index in triangle {
            check_index("triangle", index, count)?;
        }
    }
    Ok(())
}

fn check_stitches(stitches: &[Stitch], count: usize) -> Result<(), ClothError> {
    for stitch in stitches {
        check_index("stitch", stitch.a, count)?;
        check_index("stitch", stitch.b, count)?;
        if !stitch.rest_length.is_finite() || stitch.rest_length < 0.0 {
            return Err(ClothError::InvalidParam {
                what: "stitch rest_length",
                value: stitch.rest_length,
            });
        }
        if !stitch.stiffness.is_finite() || stitch.stiffness < 0.0 {
            return Err(ClothError::InvalidParam {
                what: "stitch stiffness",
                value: stitch.stiffness,
            });
        }
    }
    Ok(())
}

fn check_anchors(anchors: &[Anchor], count: usize) -> Result<(), ClothError> {
    for anchor in anchors {
        check_index("anchor", anchor.vertex, count)?;
        if !vec::is_finite(anchor.target) {
            return Err(ClothError::NonFinite {
                what: "anchor target",
                index: anchor.vertex,
            });
        }
        if !anchor.stiffness.is_finite() || anchor.stiffness < 0.0 {
            return Err(ClothError::InvalidParam {
                what: "anchor stiffness",
                value: anchor.stiffness,
            });
        }
    }
    Ok(())
}

fn inv_masses(masses: &[f64], pinned: &[bool]) -> Vec<f64> {
    masses
        .iter()
        .zip(pinned.iter())
        .map(|(mass, is_pinned)| {
            if *is_pinned || *mass <= 0.0 {
                0.0
            } else {
                1.0 / mass
            }
        })
        .collect()
}

/// Rest data per triangle: orthonormal rest basis, `Dm`, its
/// analytic 2x2 inverse, and the rest area.
fn rest_data(positions: &[Vec3], triangles: &[[usize; 3]]) -> Result<Vec<TriRest>, ClothError> {
    let mut rest = Vec::with_capacity(triangles.len());
    for (triangle_index, triangle) in triangles.iter().enumerate() {
        let [p0, p1, p2] = [
            positions[triangle[0]],
            positions[triangle[1]],
            positions[triangle[2]],
        ];
        let d1 = vec::sub(p1, p0);
        let d2 = vec::sub(p2, p0);
        let area = 0.5 * vec::norm(vec::cross(d1, d2));
        if area <= REST_AREA_MIN {
            return Err(ClothError::DegenerateTriangle {
                triangle: triangle_index,
                area,
            });
        }
        let e1 = vec::scale(d1, 1.0 / vec::norm(d1));
        let e2_raw = vec::sub(d2, vec::scale(e1, vec::dot(d2, e1)));
        let e2 = vec::scale(e2_raw, 1.0 / vec::norm(e2_raw));
        // Dm columns are the rest edges in the (e1, e2) basis; its
        // first column is (||d1||, 0) by construction of e1.
        let dm = [
            [vec::dot(d1, e1), vec::dot(d2, e1)],
            [vec::dot(d1, e2), vec::dot(d2, e2)],
        ];
        let det = dm[0][0] * dm[1][1] - dm[0][1] * dm[1][0];
        debug_assert!(det > 0.0, "non-degenerate triangle has positive Dm det");
        let dm_inv = [
            [dm[1][1] / det, -dm[0][1] / det],
            [-dm[1][0] / det, dm[0][0] / det],
        ];
        rest.push(TriRest { dm_inv, area });
    }
    Ok(rest)
}

/// Bending springs: for each interior edge (shared by exactly two
/// triangles), a spring between the two non-shared vertices.
/// Iteration goes through a `BTreeMap`, so the spring order is
/// sorted by edge and fully deterministic.
fn derive_bending(positions: &[Vec3], triangles: &[[usize; 3]]) -> Vec<UnitSpring> {
    let mut opposite: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for triangle in triangles {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            opposite
                .entry(key)
                .or_default()
                .push(triangle[(corner + 2) % 3]);
        }
    }
    let mut springs = Vec::new();
    for (_, vertices) in opposite {
        if vertices.len() == 2 && vertices[0] != vertices[1] {
            let (a, b) = (vertices[0], vertices[1]);
            springs.push(UnitSpring {
                a,
                b,
                rest_length: vec::norm(vec::sub(positions[a], positions[b])),
            });
        }
    }
    springs
}

/// Unique undirected edges of the triangle mesh, sorted.
fn derive_edges(triangles: &[[usize; 3]]) -> Vec<[usize; 2]> {
    let mut set: BTreeSet<[usize; 2]> = BTreeSet::new();
    for triangle in triangles {
        for corner in 0..3 {
            let a = triangle[corner];
            let b = triangle[(corner + 1) % 3];
            set.insert(if a < b { [a, b] } else { [b, a] });
        }
    }
    set.into_iter().collect()
}
