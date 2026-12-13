//! B1 — invariant certificates on the mesh (clean-room build,
//! Forma/Sculta review 2026-12-10, EVALUATION §5 B1).
//!
//! Each mesh part may carry a [`MeshCertificate`]: a geometry
//! fingerprint plus two proofs that were verified at
//! certification time — the part was closed-manifold, and it was
//! free of self-intersections. The certificate is bound to the
//! geometry by the fingerprint, so any edit voids it: the edit
//! APIs on [`CertifiedMesh`] clear the certificate eagerly, and
//! a mutation that bypasses those APIs (the fields are public —
//! raw mutation cannot be made impossible) is caught at check
//! time, because validation recomputes the fingerprint of the
//! current geometry and compares. Gates then check certificate
//! state ([`judge_certificates`]) instead of recomputing the
//! proofs unconditionally: a VALID certificate short-circuits
//! both proofs; VOID / ABSENT / REFUSED parts are recomputed or
//! refused per the gate's documented policy.
//!
//! Estate-native design choices where the behavioural spec was
//! silent (flagged in the lane record):
//!
//! - **Fingerprint.** The Wrap W-5 geometry hash
//!   ([`crate::hash::geometry_hash`]): SHA-256 over a canonical
//!   byte encoding — vertex/index counts as little-endian `u64`,
//!   then each position component's IEEE-754 bit pattern as
//!   little-endian `u32`, then each index as little-endian
//!   `u32`. The encoding is a pure function of the geometry, so
//!   the same mesh fingerprints identically on every run,
//!   process, and machine, and any position or index edit —
//!   however small — changes it. SHA-256 is the estate's hash of
//!   record (S0 freeze, ceiling records); reusing it keeps one
//!   hash idiom across the pipeline.
//! - **Manifold** means closed, consistently oriented
//!   2-manifold: every undirected edge is incident to exactly
//!   two triangles, no directed edge repeats (the two incident
//!   triangles traverse a shared edge in opposite directions),
//!   and no triangle is degenerate (repeated index, or failing
//!   the dimensionless shape test of record — altitude over the
//!   longest edge under [`DEGENERATE_ALTITUDE_RATIO`] of that
//!   edge; see [`DEGENERATE_SHAPE_EPS`]). This is the S0 census's boundary/non-manifold count
//!   strengthened with the orientation condition a boolean
//!   consumer needs.
//! - **Self-intersection** is tested between every pair of
//!   triangles that share no vertex, broad-phased by a uniform
//!   AABB grid so the pair count stays bounded. Touching counts
//!   as intersecting (fail-closed: a self-touching part is not
//!   certifiably clean). Distances are evaluated in `f64` with
//!   a documented absolute epsilon; exact predicates are a
//!   named follow-on, not silently assumed.
//!
//! Budgets: certification refuses above
//! [`TRIANGLE_COUNT_MAX`] triangles or
//! [`PAIR_TEST_COUNT_MAX`] broad-phase candidate pairs, by
//! typed error — it never silently certifies a prefix.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::{MeshfitError, Result};
use crate::gates::GateEntry;
use crate::geom::{MeshPart, PrimitiveData};
use crate::hash::geometry_hash;

/// The certificate format identifier.
pub const CERT_FORMAT: &str = "meshfit-cert/1";

/// Triangle budget for one certification. Above this the
/// caller must split the part first (the S1 disposition's job).
pub const TRIANGLE_COUNT_MAX: usize = 500_000;

/// Broad-phase candidate-pair budget for the self-intersection
/// proof. Exceeding it refuses certification rather than
/// testing a subset and certifying the whole.
pub const PAIR_TEST_COUNT_MAX: usize = 2_000_000;

/// The altitude ratio below which a triangle is degenerate:
/// a triangle whose altitude over its longest edge is under
/// this fraction of that edge carries no usable surface.
/// Dimensionless — degeneracy is a shape property, not a size
/// property. This is the shape test of record, adopted from
/// `census::face_is_degenerate` (remesh stage build P0,
/// 2026-12-12): the retired absolute criterion (squared
/// double-area < 1e-12, an area floor of 0.5 mm² at metre
/// scale) was resolution-coupled — a perfect 1.2 mm grid
/// triangle sits at |cross|² ≈ 2.07e-12, only 2× above that
/// floor — and it is retired everywhere in the crate.
///
/// Why a mirror, not a call: the shared predicate lives in
/// `census.rs` only on the stage build's branch
/// (`pax/remesh-stage-20261212`); on this branch `census.rs`
/// carries no such predicate, and adding one there is the
/// stage lane's file, outside this reconciliation's scope.
/// This module also evaluates in `f64` over the `f32`
/// positions where the census predicate is `f32`. The
/// predicate below therefore mirrors
/// `census::face_is_degenerate` exactly — same constants,
/// same comparison — and must be replaced by a direct call
/// to it when the stage build lands on main.
pub const DEGENERATE_ALTITUDE_RATIO: f64 = 1e-3;

/// [`DEGENERATE_ALTITUDE_RATIO`] squared: the shape test
/// compares |cross|² against this times the longest edge
/// length to the fourth power.
pub const DEGENERATE_SHAPE_EPS: f64 = 1e-6;

/// Absolute plane-distance epsilon for the triangle-triangle
/// test, in mesh units (distances are computed in `f64`).
/// Documented limit: meshes authored far from unit scale may
/// need this revisited alongside exact predicates.
const PLANE_DISTANCE_EPS: f64 = 1e-9;

/// The manifold half of a certificate: the facts the proof
/// established, carried so a reader can audit the claim without
/// re-running it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifoldCertificate {
    /// Undirected edge count of the certified mesh.
    pub edge_count: usize,
    /// Euler characteristic V − E + F of the certified mesh
    /// (V counts every position, referenced or not).
    pub euler_characteristic: i64,
}

/// The self-intersection half of a certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfIntersectionCertificate {
    /// Candidate triangle pairs actually intersection-tested
    /// (pairs sharing a vertex are excluded by construction —
    /// adjacent triangles meet legitimately).
    pub pairs_tested: usize,
}

/// A mesh part's invariant certificate (format
/// [`CERT_FORMAT`]).
///
/// The type is only constructed by [`certify`] inside this
/// crate's own code paths; a certificate that arrives from
/// outside (deserialised from an artefact) is never trusted on
/// its face — [`certificate_state`] re-checks its format, its
/// internal counts, and its fingerprint against the geometry
/// at hand, and reports REFUSED for a record that disagrees
/// with itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshCertificate {
    /// Record format identifier ([`CERT_FORMAT`]).
    pub format: String,
    /// Geometry fingerprint (Wrap W-5 hash) of the certified
    /// geometry: `sha256:<hex>`.
    pub fingerprint: String,
    /// Position count the certificate was issued over.
    pub vertex_count: usize,
    /// Triangle count the certificate was issued over.
    pub triangle_count: usize,
    /// The manifold proof's established facts.
    pub manifold: ManifoldCertificate,
    /// The self-intersection proof's established facts.
    pub self_intersection: SelfIntersectionCertificate,
}

impl fmt::Display for MeshCertificate {
    /// The human-readable rendering (dual-usability: a gate
    /// report or a person at a terminal reads the same line
    /// the code produces).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} fingerprint={} vertices={} triangles={} \
             manifold(edges={}, euler={}) self-intersection(pairs_tested={})",
            self.format,
            self.fingerprint,
            self.vertex_count,
            self.triangle_count,
            self.manifold.edge_count,
            self.manifold.euler_characteristic,
            self.self_intersection.pairs_tested,
        )
    }
}

/// The state of a part's certificate against its current
/// geometry — the four-way distinction the gate judges on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertificateState {
    /// A certificate is carried, well-formed, and its
    /// fingerprint matches the current geometry: the proofs
    /// it records stand.
    Valid,
    /// A certificate is carried but its fingerprint does not
    /// match the current geometry: the geometry was edited
    /// after certification. The certificate is void.
    Void {
        /// The fingerprint the certificate carries.
        carried: String,
        /// The fingerprint the current geometry computes to.
        current: String,
    },
    /// No certificate is carried.
    Absent,
    /// A certificate is carried but is not well-formed
    /// (unknown format, malformed fingerprint, or counts that
    /// disagree with the geometry it claims): it is refused,
    /// never repaired into a pass.
    Refused {
        /// Why the carried record was refused.
        detail: String,
    },
}

impl CertificateState {
    /// The state's short label, as printed in gate details.
    pub fn label(&self) -> &'static str {
        match self {
            CertificateState::Valid => "VALID",
            CertificateState::Void { .. } => "VOID",
            CertificateState::Absent => "ABSENT",
            CertificateState::Refused { .. } => "REFUSED",
        }
    }

    /// True only for [`CertificateState::Valid`].
    pub fn is_valid(&self) -> bool {
        matches!(self, CertificateState::Valid)
    }
}

impl fmt::Display for CertificateState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CertificateState::Valid => write!(f, "VALID"),
            CertificateState::Void { carried, current } => {
                write!(f, "VOID (carries {carried}, geometry hashes to {current})")
            }
            CertificateState::Absent => write!(f, "ABSENT"),
            CertificateState::Refused { detail } => write!(f, "REFUSED ({detail})"),
        }
    }
}

/// Judge a carried certificate against the geometry at hand.
/// This recomputes only the fingerprint (a hash — cheap by
/// design); the proofs are never recomputed here. That is the
/// mechanism's point: validity is a hash comparison, and any
/// edit since certification — through the edit APIs or around
/// them — shows up as a fingerprint mismatch.
pub fn certificate_state(
    certificate: Option<&MeshCertificate>,
    data: &PrimitiveData,
) -> CertificateState {
    let certificate = match certificate {
        None => return CertificateState::Absent,
        Some(certificate) => certificate,
    };
    if certificate.format != CERT_FORMAT {
        return CertificateState::Refused {
            detail: format!("unknown certificate format {}", certificate.format),
        };
    }
    if !is_fingerprint_shape(&certificate.fingerprint) {
        return CertificateState::Refused {
            detail: format!("malformed fingerprint {}", certificate.fingerprint),
        };
    }
    if certificate.vertex_count != data.positions.len()
        || certificate.triangle_count != data.indices.len() / 3
    {
        return CertificateState::Refused {
            detail: format!(
                "certificate counts ({} vertices, {} triangles) disagree with \
                 the geometry ({} vertices, {} triangles)",
                certificate.vertex_count,
                certificate.triangle_count,
                data.positions.len(),
                data.indices.len() / 3,
            ),
        };
    }
    let current = geometry_hash(&data.positions, &data.indices);
    if current != certificate.fingerprint {
        return CertificateState::Void {
            carried: certificate.fingerprint.clone(),
            current,
        };
    }
    CertificateState::Valid
}

fn is_fingerprint_shape(fingerprint: &str) -> bool {
    match fingerprint.strip_prefix("sha256:") {
        Some(hex) => {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        None => false,
    }
}

/// Verify both invariants over a part's geometry and issue
/// its certificate, bound to the geometry fingerprint.
///
/// Refusals are typed and named by the check that failed
/// (`MeshfitError::CertificationRefused` with `check` =
/// `"topology"`, `"manifold"`, or `"self-intersection"`):
/// certification never returns a certificate for a part that
/// failed a check, and never a partial one.
pub fn certify(data: &PrimitiveData) -> Result<MeshCertificate> {
    check_structure(data)?;
    let manifold = verify_manifold(data)?;
    let self_intersection = verify_no_self_intersection(data)?;
    Ok(MeshCertificate {
        format: CERT_FORMAT.to_string(),
        fingerprint: geometry_hash(&data.positions, &data.indices),
        vertex_count: data.positions.len(),
        triangle_count: data.indices.len() / 3,
        manifold,
        self_intersection,
    })
}

/// Certify one named part (the artefact unit the pipeline
/// carries certificates for).
pub fn certify_part(part: &MeshPart) -> Result<MeshCertificate> {
    certify(&part.data)
}

fn refused(check: &'static str, detail: String) -> MeshfitError {
    MeshfitError::CertificationRefused { check, detail }
}

fn check_structure(data: &PrimitiveData) -> Result<()> {
    if data.positions.is_empty() || data.indices.is_empty() {
        return Err(refused(
            "topology",
            "empty geometry carries no certificate".to_string(),
        ));
    }
    if !data.indices.len().is_multiple_of(3) {
        return Err(refused(
            "topology",
            format!("index count {} is not a multiple of 3", data.indices.len()),
        ));
    }
    let triangle_count = data.indices.len() / 3;
    if triangle_count > TRIANGLE_COUNT_MAX {
        return Err(MeshfitError::TooLarge {
            what: "certification triangle count",
            limit: TRIANGLE_COUNT_MAX,
            actual: triangle_count,
        });
    }
    for (index, vertex) in data.positions.iter().enumerate() {
        if !vertex.iter().all(|component| component.is_finite()) {
            return Err(MeshfitError::NonFiniteGeometry {
                attribute: "POSITION",
                index,
            });
        }
    }
    let vertex_count = data.positions.len() as u32;
    for (slot, index) in data.indices.iter().enumerate() {
        if *index >= vertex_count {
            return Err(refused(
                "topology",
                format!(
                    "index {index} at slot {slot} is outside the vertex range \
                     0..{vertex_count}"
                ),
            ));
        }
    }
    Ok(())
}

/// The degenerate test for one face, mirroring
/// `census::face_is_degenerate` exactly (see
/// [`DEGENERATE_ALTITUDE_RATIO`] for why this is a mirror and
/// when it becomes a call). Repeated indices are the caller's
/// check, as in the census predicate. `pa`, `pb`, `pc` are the
/// face's vertex positions, already widened to `f64`.
fn triangle_is_degenerate(pa: [f64; 3], pb: [f64; 3], pc: [f64; 3]) -> bool {
    let u = sub(pb, pa);
    let v = sub(pc, pa);
    let w = sub(pc, pb);
    let cross_uv = cross(u, v);
    let area2 = dot(cross_uv, cross_uv);
    let longest2 = dot(u, u).max(dot(v, v)).max(dot(w, w));
    longest2 <= 0.0 || area2 < DEGENERATE_SHAPE_EPS * longest2 * longest2
}

/// The manifold proof: closed, consistently oriented, no
/// degenerate triangles. Counts every defect class before
/// refusing, so the refusal names the whole damage, not the
/// first instance of it.
fn verify_manifold(data: &PrimitiveData) -> Result<ManifoldCertificate> {
    let mut undirected: HashMap<(u32, u32), u32> = HashMap::new();
    let mut directed: HashMap<(u32, u32), u32> = HashMap::new();
    let mut degenerate_faces = 0usize;
    for face in data.indices.chunks_exact(3) {
        let (a, b, c) = (face[0], face[1], face[2]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let key = if u < v { (u, v) } else { (v, u) };
            *undirected.entry(key).or_insert(0) += 1;
            *directed.entry((u, v)).or_insert(0) += 1;
        }
        if a == b || b == c || a == c {
            degenerate_faces += 1;
            continue;
        }
        let pa = to_f64(data.positions[a as usize]);
        let pb = to_f64(data.positions[b as usize]);
        let pc = to_f64(data.positions[c as usize]);
        if triangle_is_degenerate(pa, pb, pc) {
            degenerate_faces += 1;
        }
    }
    let boundary_edges = undirected.values().filter(|count| **count == 1).count();
    let nonmanifold_edges = undirected.values().filter(|count| **count > 2).count();
    let orientation_conflicts = directed.values().filter(|count| **count > 1).count();
    if boundary_edges > 0
        || nonmanifold_edges > 0
        || orientation_conflicts > 0
        || degenerate_faces > 0
    {
        return Err(refused(
            "manifold",
            format!(
                "not a closed oriented manifold: {boundary_edges} boundary edges, \
                 {nonmanifold_edges} non-manifold edges, {orientation_conflicts} \
                 orientation conflicts, {degenerate_faces} degenerate faces"
            ),
        ));
    }
    let edge_count = undirected.len();
    let euler_characteristic =
        data.positions.len() as i64 - edge_count as i64 + (data.indices.len() / 3) as i64;
    Ok(ManifoldCertificate {
        edge_count,
        euler_characteristic,
    })
}

/// The self-intersection proof: every pair of triangles that
/// share no vertex is intersection-tested. Broad phase is a
/// uniform grid over triangle AABBs; candidate pairs are
/// collected into a sorted set so the tested-pair count (and
/// the first reported intersection) is a pure function of the
/// geometry.
fn verify_no_self_intersection(data: &PrimitiveData) -> Result<SelfIntersectionCertificate> {
    let triangles: Vec<[[f64; 3]; 3]> = data
        .indices
        .chunks_exact(3)
        .map(|face| {
            [
                to_f64(data.positions[face[0] as usize]),
                to_f64(data.positions[face[1] as usize]),
                to_f64(data.positions[face[2] as usize]),
            ]
        })
        .collect();
    let pairs = candidate_pairs(&triangles)?;
    let mut pairs_tested = 0usize;
    for (first, second) in pairs {
        let face_a = &data.indices[first * 3..first * 3 + 3];
        let face_b = &data.indices[second * 3..second * 3 + 3];
        if face_a.iter().any(|index| face_b.contains(index)) {
            continue;
        }
        pairs_tested += 1;
        if triangles_intersect(&triangles[first], &triangles[second]) {
            return Err(refused(
                "self-intersection",
                format!(
                    "triangles {first} and {second} intersect \
                     (share no vertex; touching counts as intersecting)"
                ),
            ));
        }
    }
    Ok(SelfIntersectionCertificate { pairs_tested })
}

fn candidate_pairs(triangles: &[[[f64; 3]; 3]]) -> Result<BTreeSet<(usize, usize)>> {
    assert!(!triangles.is_empty(), "candidate pairs over no triangles");
    let mut min = triangles[0][0];
    let mut max = triangles[0][0];
    let mut boxes: Vec<([f64; 3], [f64; 3])> = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        let mut lo = triangle[0];
        let mut hi = triangle[0];
        for point in triangle {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(point[axis]);
                hi[axis] = hi[axis].max(point[axis]);
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        boxes.push((lo, hi));
    }
    let diagonal = norm(sub(max, min));
    let cell_size = (diagonal / 32.0).max(1e-6);
    let cell_of = |point: [f64; 3]| {
        let axis = |value: f64, origin: f64| ((value - origin) / cell_size).floor() as i64;
        (
            axis(point[0], min[0]),
            axis(point[1], min[1]),
            axis(point[2], min[2]),
        )
    };
    let mut cells: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (index, (lo, hi)) in boxes.iter().enumerate() {
        let lo_cell = cell_of(*lo);
        let hi_cell = cell_of(*hi);
        for x in lo_cell.0..=hi_cell.0 {
            for y in lo_cell.1..=hi_cell.1 {
                for z in lo_cell.2..=hi_cell.2 {
                    cells.entry((x, y, z)).or_default().push(index);
                }
            }
        }
    }
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for members in cells.values() {
        for (i, first) in members.iter().enumerate() {
            for second in &members[i + 1..] {
                let pair = if first < second {
                    (*first, *second)
                } else {
                    (*second, *first)
                };
                pairs.insert(pair);
                if pairs.len() > PAIR_TEST_COUNT_MAX {
                    return Err(MeshfitError::TooLarge {
                        what: "self-intersection candidate pairs",
                        limit: PAIR_TEST_COUNT_MAX,
                        actual: pairs.len(),
                    });
                }
            }
        }
    }
    Ok(pairs)
}

fn to_f64(point: [f32; 3]) -> [f64; 3] {
    [
        f64::from(point[0]),
        f64::from(point[1]),
        f64::from(point[2]),
    ]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Triangle-triangle intersection (Möller 1997, interval form):
/// each triangle's intersection with the other's plane is a
/// segment on the planes' intersection line; the triangles
/// intersect iff the two segments overlap on that line.
/// Coplanar triangles fall to a 2D overlap test. Touching
/// counts as intersecting.
fn triangles_intersect(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> bool {
    let normal_a = cross(sub(a[1], a[0]), sub(a[2], a[0]));
    let normal_b = cross(sub(b[1], b[0]), sub(b[2], b[0]));
    // PLANE_DISTANCE_EPS is a distance in metres, so the
    // signed distances are normalised by the plane
    // normal's length: the raw dot product scales with
    // the OTHER triangle's area, which made the
    // coplanarity judgement (and the on-plane vertex
    // contributions in plane_crossing_segment) depend on
    // the pair's relative sizes — a small triangle lying
    // in a large neighbour's plane read as straddling it
    // at the snap grid's jitter, and the large triangle
    // then contributed its full projection span as its
    // crossing segment, reporting an intersection between
    // triangles separated by centimetres. A zero normal
    // (degenerate triangle) leaves the distances at
    // zero, as before.
    let scale_a = norm(normal_a);
    let scale_b = norm(normal_b);
    let scale_a = if scale_a > 0.0 { scale_a } else { 1.0 };
    let scale_b = if scale_b > 0.0 { scale_b } else { 1.0 };
    let dist_a: [f64; 3] = a.map(|point| dot(normal_b, sub(point, b[0])) / scale_b);
    if dist_a.iter().all(|d| *d > PLANE_DISTANCE_EPS)
        || dist_a.iter().all(|d| *d < -PLANE_DISTANCE_EPS)
    {
        return false;
    }
    let dist_b: [f64; 3] = b.map(|point| dot(normal_a, sub(point, a[0])) / scale_a);
    if dist_b.iter().all(|d| *d > PLANE_DISTANCE_EPS)
        || dist_b.iter().all(|d| *d < -PLANE_DISTANCE_EPS)
    {
        return false;
    }
    if dist_a.iter().all(|d| d.abs() <= PLANE_DISTANCE_EPS) {
        return triangles_overlap_coplanar(a, b, &normal_a);
    }
    let line = cross(normal_a, normal_b);
    let axis = (0..3)
        .max_by(|i, j| line[*i].abs().partial_cmp(&line[*j].abs()).expect("finite"))
        .expect("three axes");
    let project = |triangle: &[[f64; 3]; 3]| triangle.map(|point| point[axis]);
    let segment_a = plane_crossing_segment(&project(a), &dist_a);
    let segment_b = plane_crossing_segment(&project(b), &dist_b);
    match (segment_a, segment_b) {
        (Some((lo_a, hi_a)), Some((lo_b, hi_b))) => {
            lo_a <= hi_b + PLANE_DISTANCE_EPS && lo_b <= hi_a + PLANE_DISTANCE_EPS
        }
        _ => false,
    }
}

/// The interval a triangle covers on the intersection line,
/// given its vertices' projections onto the line's dominant
/// axis and their signed distances to the other triangle's
/// plane. A vertex on the plane contributes its own
/// projection; a straddling edge contributes the crossing.
fn plane_crossing_segment(projected: &[f64; 3], distances: &[f64; 3]) -> Option<(f64, f64)> {
    let mut crossings: Vec<f64> = Vec::new();
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (di, dj) = (distances[i], distances[j]);
        if di.abs() <= PLANE_DISTANCE_EPS {
            crossings.push(projected[i]);
        }
        if di * dj < 0.0 {
            let t = di / (di - dj);
            crossings.push(projected[i] + t * (projected[j] - projected[i]));
        }
    }
    crossings.sort_by(|x, y| x.partial_cmp(y).expect("finite"));
    crossings.dedup_by(|x, y| (*x - *y).abs() <= PLANE_DISTANCE_EPS);
    match crossings.len() {
        0 => None,
        1 => Some((crossings[0], crossings[0])),
        _ => Some((crossings[0], crossings[crossings.len() - 1])),
    }
}

/// 2D overlap of two coplanar triangles: any edge pair
/// crossing, or either triangle containing a vertex of the
/// other. Projection drops the normal's dominant axis.
fn triangles_overlap_coplanar(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3], normal: &[f64; 3]) -> bool {
    let axis = (0..3)
        .max_by(|i, j| {
            normal[*i]
                .abs()
                .partial_cmp(&normal[*j].abs())
                .expect("finite")
        })
        .expect("three axes");
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let project = |triangle: &[[f64; 3]; 3]| triangle.map(|point| [point[u], point[v]]);
    let a2 = project(a);
    let b2 = project(b);
    for i in 0..3 {
        for j in 0..3 {
            if segments_cross_2d(a2[i], a2[(i + 1) % 3], b2[j], b2[(j + 1) % 3]) {
                return true;
            }
        }
    }
    point_in_triangle_2d(a2[0], &b2) || point_in_triangle_2d(b2[0], &a2)
}

fn orient_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_cross_2d(p: [f64; 2], q: [f64; 2], r: [f64; 2], s: [f64; 2]) -> bool {
    let d1 = orient_2d(r, s, p);
    let d2 = orient_2d(r, s, q);
    let d3 = orient_2d(p, q, r);
    let d4 = orient_2d(p, q, s);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn point_in_triangle_2d(point: [f64; 2], triangle: &[[f64; 2]; 3]) -> bool {
    let d1 = orient_2d(triangle[0], triangle[1], point);
    let d2 = orient_2d(triangle[1], triangle[2], point);
    let d3 = orient_2d(triangle[2], triangle[0], point);
    let has_negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_negative && has_positive)
}

/// A mesh part plus the certificate it carries — the artefact
/// unit B1 adds to the pipeline.
///
/// Void-on-edit is two-layered by design:
///
/// - The edit methods ([`CertifiedMesh::edit_positions`],
///   [`CertifiedMesh::edit_indices`],
///   [`CertifiedMesh::replace_data`]) clear the certificate
///   the moment they mutate: an edited mesh presents ABSENT,
///   never a stale pass.
/// - `data` is public (the pipeline's stages hold
///   [`PrimitiveData`] fields publicly throughout the crate),
///   so a mutation *around* the edit methods cannot be
///   prevented — it is *detected*: [`CertifiedMesh::state`]
///   recomputes the fingerprint and reports VOID. A stale
///   certificate cannot validate either way.
#[derive(Debug, Clone)]
pub struct CertifiedMesh {
    /// The part's geometry. Mutating this directly voids the
    /// certificate at check time (see the type docs).
    pub data: PrimitiveData,
    certificate: Option<MeshCertificate>,
}

impl CertifiedMesh {
    /// A part carrying no certificate.
    pub fn new(data: PrimitiveData) -> CertifiedMesh {
        CertifiedMesh {
            data,
            certificate: None,
        }
    }

    /// A part with a certificate attached from outside (e.g.
    /// deserialised from an artefact). The certificate is not
    /// trusted until [`CertifiedMesh::state`] validates it
    /// against the geometry.
    pub fn with_certificate(data: PrimitiveData, certificate: MeshCertificate) -> CertifiedMesh {
        CertifiedMesh {
            data,
            certificate: Some(certificate),
        }
    }

    /// The carried certificate, when one is attached.
    pub fn certificate(&self) -> Option<&MeshCertificate> {
        self.certificate.as_ref()
    }

    /// The certificate's state against the current geometry.
    pub fn state(&self) -> CertificateState {
        certificate_state(self.certificate.as_ref(), &self.data)
    }

    /// Run both proofs over the current geometry and attach
    /// the issued certificate. On refusal the previously
    /// carried certificate is left untouched (certification
    /// does not mutate the geometry, so a still-current
    /// certificate stays exactly as valid as it was).
    pub fn certify(&mut self) -> Result<MeshCertificate> {
        let certificate = certify(&self.data)?;
        self.certificate = Some(certificate.clone());
        Ok(certificate)
    }

    /// Mutate the positions through the voiding path: the
    /// certificate is cleared before the edit lands.
    pub fn edit_positions(&mut self, edit: impl FnOnce(&mut Vec<[f32; 3]>)) {
        self.certificate = None;
        edit(&mut self.data.positions);
    }

    /// Mutate the indices through the voiding path.
    pub fn edit_indices(&mut self, edit: impl FnOnce(&mut Vec<u32>)) {
        self.certificate = None;
        edit(&mut self.data.indices);
    }

    /// Replace the geometry wholesale through the voiding
    /// path.
    pub fn replace_data(&mut self, data: PrimitiveData) {
        self.certificate = None;
        self.data = data;
    }

    /// The one-line human-readable summary a gate report or
    /// terminal prints: state plus the certificate line when
    /// one is carried.
    pub fn summary(&self) -> String {
        match &self.certificate {
            Some(certificate) => format!("{} — {certificate}", self.state()),
            None => format!("{}", self.state()),
        }
    }
}

/// How the certificate gate treats a part whose certificate
/// does not validate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateGatePolicy {
    /// VOID / ABSENT / REFUSED parts are re-proven on the
    /// spot: the gate runs certification and judges on its
    /// outcome. A part that cannot be certified fails.
    Recompute,
    /// Any part without a VALID certificate fails the gate:
    /// the artefact must arrive certified. This is the policy
    /// a boolean consumer (the spec's motivating case) uses —
    /// it never spends proof time and never accepts an
    /// uncertified input.
    Refuse,
}

/// The S5/S6 certificate gate (gate M0 in the record): judge
/// every part's certificate state.
///
/// A VALID certificate short-circuits that part's proofs —
/// only its fingerprint is recomputed. Any other state is
/// handled per `policy` (see [`CertificateGatePolicy`]).
/// The entry fails if any part fails under the policy; with
/// no parts at all the gate is `not-run`, never a pass.
pub fn judge_certificates(
    parts: &[MeshPart],
    certificates: &BTreeMap<String, MeshCertificate>,
    policy: CertificateGatePolicy,
) -> GateEntry {
    if parts.is_empty() {
        return GateEntry::not_run("no parts to judge certificates over");
    }
    let mut lines: Vec<String> = Vec::new();
    let mut per_part: Vec<Value> = Vec::new();
    let mut any_fail = false;
    for part in parts {
        let certificate = certificates.get(&part.name);
        let state = certificate_state(certificate, &part.data);
        let (outcome, passed) = match (&state, policy) {
            (CertificateState::Valid, _) => (
                "VALID — proofs short-circuited on the certificate".to_string(),
                true,
            ),
            (_, CertificateGatePolicy::Refuse) => {
                (format!("{state} — policy refuses uncertified parts"), false)
            }
            (_, CertificateGatePolicy::Recompute) => match certify(&part.data) {
                Ok(issued) => (
                    format!("{state} — recomputed: {}", issued.fingerprint),
                    true,
                ),
                Err(error) => (format!("{state} — recompute refused: {error}"), false),
            },
        };
        any_fail |= !passed;
        lines.push(format!("{}: {}", part.name, outcome));
        per_part.push(json!({
            "part": part.name,
            "state": state.label(),
            "passed": passed,
        }));
    }
    let measurements = json!({
        "policy": match policy {
            CertificateGatePolicy::Recompute => "recompute",
            CertificateGatePolicy::Refuse => "refuse",
        },
        "parts": per_part,
    });
    let detail = lines.join("; ");
    if any_fail {
        GateEntry::fail(detail, measurements)
    } else {
        GateEntry::pass(detail, measurements)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::box_mesh;

    fn primitive(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> PrimitiveData {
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

    fn certified_box() -> CertifiedMesh {
        let (positions, indices) = box_mesh([1.0, 1.0, 1.0]);
        let mut mesh = CertifiedMesh::new(primitive(positions, indices));
        mesh.certify().expect("the fixture box certifies");
        mesh
    }

    fn tetrahedron(offset: [f32; 3], base: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let positions = corners
            .iter()
            .map(|corner| {
                [
                    corner[0] + offset[0],
                    corner[1] + offset[1],
                    corner[2] + offset[2],
                ]
            })
            .collect();
        let indices = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3]
            .iter()
            .map(|index| index + base)
            .collect();
        (positions, indices)
    }

    // ---- validation ----

    #[test]
    fn box_certifies_and_validates() {
        let mesh = certified_box();
        assert_eq!(mesh.state(), CertificateState::Valid);
        let certificate = mesh.certificate().expect("certified");
        assert_eq!(certificate.format, CERT_FORMAT);
        assert_eq!(certificate.vertex_count, 8);
        assert_eq!(certificate.triangle_count, 12);
        assert_eq!(certificate.manifold.edge_count, 18);
        assert_eq!(certificate.manifold.euler_characteristic, 2);
    }

    #[test]
    fn fingerprint_is_deterministic_across_certifications() {
        let (positions, indices) = box_mesh([1.0, 2.0, 3.0]);
        let data = primitive(positions, indices);
        let first = certify(&data).expect("certifies");
        let second = certify(&data).expect("certifies");
        assert_eq!(first, second);
        assert_eq!(
            serde_json::to_string(&first).expect("serializes"),
            serde_json::to_string(&second).expect("serializes"),
        );
        assert_eq!(
            first.fingerprint,
            geometry_hash(&data.positions, &data.indices)
        );
    }

    #[test]
    fn valid_certificate_survives_serialisation_round_trip() {
        let mesh = certified_box();
        let certificate = mesh.certificate().expect("certified").clone();
        let json_text = serde_json::to_string(&certificate).expect("serializes");
        let restored: MeshCertificate = serde_json::from_str(&json_text).expect("deserializes");
        assert_eq!(restored, certificate);
        let rejoined = CertifiedMesh::with_certificate(mesh.data.clone(), restored);
        assert_eq!(rejoined.state(), CertificateState::Valid);
    }

    #[test]
    fn certificate_and_state_render_human_readable() {
        let mesh = certified_box();
        let rendered = format!("{}", mesh.certificate().expect("certified"));
        assert!(rendered.contains(CERT_FORMAT), "{rendered}");
        assert!(rendered.contains("sha256:"), "{rendered}");
        assert!(
            rendered.contains("manifold(edges=18, euler=2)"),
            "{rendered}"
        );
        assert!(mesh.summary().starts_with("VALID"), "{}", mesh.summary());
    }

    #[test]
    fn gate_valid_certificate_short_circuits_under_refuse_policy() {
        let mesh = certified_box();
        let part = MeshPart {
            name: "box#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: mesh.data.clone(),
        };
        let mut certificates = BTreeMap::new();
        certificates.insert(
            "box#0".to_string(),
            mesh.certificate().expect("certified").clone(),
        );
        // The Refuse policy spends no proof time at all: a pass
        // here is only possible via the certificate.
        let entry = judge_certificates(
            std::slice::from_ref(&part),
            &certificates,
            CertificateGatePolicy::Refuse,
        );
        assert_eq!(entry.status, "pass", "{}", entry.detail);
        assert!(entry.detail.contains("short-circuited"), "{}", entry.detail);
    }

    #[test]
    fn gate_recompute_policy_certifies_an_absent_certificate() {
        let (positions, indices) = box_mesh([1.0, 1.0, 1.0]);
        let part = MeshPart {
            name: "box#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: primitive(positions, indices),
        };
        let entry = judge_certificates(
            std::slice::from_ref(&part),
            &BTreeMap::new(),
            CertificateGatePolicy::Recompute,
        );
        assert_eq!(entry.status, "pass", "{}", entry.detail);
        assert!(entry.detail.contains("recomputed"), "{}", entry.detail);
    }

    #[test]
    fn gate_refuse_policy_rejects_an_absent_certificate() {
        let (positions, indices) = box_mesh([1.0, 1.0, 1.0]);
        let part = MeshPart {
            name: "box#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: primitive(positions, indices),
        };
        let entry = judge_certificates(
            std::slice::from_ref(&part),
            &BTreeMap::new(),
            CertificateGatePolicy::Refuse,
        );
        assert_eq!(entry.status, "fail", "{}", entry.detail);
        assert!(entry.detail.contains("ABSENT"), "{}", entry.detail);
    }

    #[test]
    fn edit_api_voids_the_certificate_eagerly() {
        let mut mesh = certified_box();
        mesh.edit_positions(|positions| positions[0][0] += 0.25);
        assert!(mesh.certificate().is_none());
        assert_eq!(mesh.state(), CertificateState::Absent);
        let mut mesh = certified_box();
        mesh.edit_indices(|indices| indices.swap(0, 1));
        assert!(mesh.certificate().is_none());
        assert_eq!(mesh.state(), CertificateState::Absent);
    }

    // ---- adversarial ----

    #[test]
    fn raw_position_edit_bypassing_the_api_voids_at_check_time() {
        let mut mesh = certified_box();
        // The core adversarial case: mutate the public fields
        // directly, never touching a voiding path. The carried
        // certificate must NOT validate.
        mesh.data.positions[0][0] += 1.0;
        let state = mesh.state();
        assert!(
            matches!(state, CertificateState::Void { .. }),
            "expected VOID, got {state}"
        );
        let part = MeshPart {
            name: "box#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: mesh.data.clone(),
        };
        let mut certificates = BTreeMap::new();
        certificates.insert(
            "box#0".to_string(),
            mesh.certificate().expect("still carried").clone(),
        );
        let entry = judge_certificates(
            std::slice::from_ref(&part),
            &certificates,
            CertificateGatePolicy::Refuse,
        );
        assert_eq!(entry.status, "fail", "{}", entry.detail);
        assert!(entry.detail.contains("VOID"), "{}", entry.detail);
    }

    #[test]
    fn raw_index_edit_bypassing_the_api_voids_at_check_time() {
        let mut mesh = certified_box();
        mesh.data.indices[0] = 3;
        assert!(matches!(mesh.state(), CertificateState::Void { .. }));
    }

    #[test]
    fn certification_refuses_an_open_nonmanifold_box() {
        let (positions, mut indices) = box_mesh([1.0, 1.0, 1.0]);
        indices.truncate(indices.len() - 3);
        let error =
            certify(&primitive(positions, indices)).expect_err("an open box must not certify");
        match error {
            MeshfitError::CertificationRefused { check, detail } => {
                assert_eq!(check, "manifold");
                assert!(detail.contains("boundary edges"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    fn certification_refuses_a_triple_incident_edge() {
        let (mut positions, mut indices) = box_mesh([1.0, 1.0, 1.0]);
        positions.push([0.5, -1.0, 0.5]);
        indices.extend_from_slice(&[0, 1, 8]);
        let error = certify(&primitive(positions, indices))
            .expect_err("a triple-incident edge must not certify");
        match error {
            MeshfitError::CertificationRefused { check, detail } => {
                assert_eq!(check, "manifold");
                assert!(detail.contains("non-manifold edges"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    fn certification_refuses_a_degenerate_triangle() {
        let (positions, mut indices) = box_mesh([1.0, 1.0, 1.0]);
        indices[0] = indices[1];
        let error = certify(&primitive(positions, indices))
            .expect_err("a degenerate face must not certify");
        match error {
            MeshfitError::CertificationRefused { check, detail } => {
                assert_eq!(check, "manifold");
                assert!(detail.contains("degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    // ---- AP-11 reconciliation controls (stage lane's control
    // set, re-run through the certificate path) ----

    #[test]
    fn clean_grid_at_stage_resolution_reads_zero_degenerate_through_cert() {
        // A 1.2 mm right-triangle grid sheet: the reconciled
        // shape test must read degenerate 0 (the sheet is open,
        // so the manifold proof refuses on boundary edges —
        // the degenerate count in its detail is the read).
        let positions = vec![
            [0.0, 0.0, 0.0],
            [0.0012, 0.0, 0.0],
            [0.0, 0.0012, 0.0],
            [0.0012, 0.0012, 0.0],
        ];
        let data = primitive(positions, vec![0, 1, 2, 1, 3, 2]);
        let error = verify_manifold(&data).expect_err("an open sheet is not a manifold");
        match error {
            MeshfitError::CertificationRefused { detail, .. } => {
                assert!(detail.contains("0 degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    fn tiny_well_shaped_box_certifies_under_the_shape_test() {
        // A 10 µm cube: every face's squared area is far below
        // the retired absolute floor, so the old criterion
        // refused it; the shape test certifies it, because its
        // faces are well-shaped at their own scale.
        let (positions, indices) = box_mesh([1e-5, 1e-5, 1e-5]);
        certify(&primitive(positions, indices))
            .expect("a tiny well-shaped box must certify under the shape test");
    }

    #[test]
    fn planted_needle_reads_exactly_one_degenerate_through_cert() {
        // Metre-scale tetrahedron with one needle face
        // (altitude ratio 1e-4 over its longest edge). The
        // needle's squared area (1e-8) cleared the retired
        // absolute floor, so the old criterion certified this
        // mesh; the shape test refuses it, naming exactly 1.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.5, 0.0001, 0.0],
            [0.5, 0.5, 1.0],
        ];
        let indices = vec![0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];
        let error =
            certify(&primitive(positions, indices)).expect_err("a needle face must not certify");
        match error {
            MeshfitError::CertificationRefused { check, detail } => {
                assert_eq!(check, "manifold");
                assert!(detail.contains("1 degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    fn planted_collapse_reads_exactly_one_degenerate_through_cert() {
        // One face with a coincident vertex (collapse), and one
        // all-coincident face: each reads exactly 1 through the
        // manifold proof's degenerate count.
        let collapsed = primitive(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            vec![0, 1, 2],
        );
        let error = verify_manifold(&collapsed).expect_err("a collapse is not a manifold");
        match error {
            MeshfitError::CertificationRefused { detail, .. } => {
                assert!(detail.contains("1 degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
        let point = primitive(
            vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
            vec![0, 1, 2],
        );
        let error = verify_manifold(&point).expect_err("a point face is not a manifold");
        match error {
            MeshfitError::CertificationRefused { detail, .. } => {
                assert!(detail.contains("1 degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    fn corruption_cube_counts_exactly_six_nonmanifold_through_cert() {
        // The stage lane's planted-corruption cube (a cube with
        // 2 duplicated faces), through the certificate path:
        // each duplicated face makes its 3 edges triple-incident,
        // so the non-manifold count is exactly 6.
        let (positions, mut indices) = box_mesh([1.0, 1.0, 1.0]);
        // Duplicate two faces that share no edge (faces 0 and
        // 3 of the fixture), so the six triple-incident edges
        // are six distinct edges.
        let mut duplicated: Vec<u32> = indices[..3].to_vec();
        duplicated.extend_from_slice(&indices[9..12]);
        indices.extend_from_slice(&duplicated);
        let error = verify_manifold(&primitive(positions, indices))
            .expect_err("a corrupted cube is not a manifold");
        match error {
            MeshfitError::CertificationRefused { detail, .. } => {
                assert!(detail.contains("6 non-manifold edges"), "{detail}");
                assert!(detail.contains("0 degenerate faces"), "{detail}");
            }
            other => panic!("expected manifold refusal, got {other}"),
        }
    }

    #[test]
    #[ignore = "requires AP11_DONOR_GLB pointing at the frozen Kaisa donor"]
    fn donor_sentinel_through_the_cert_predicate() {
        // The donor baseline sentinel under the reconciled
        // criterion, counted through THIS module's predicate:
        // boundary / non-manifold reproduce from the census
        // (the shape test does not touch edge incidence), and
        // the degenerate count is 486 (was 128,908 under the
        // retired absolute criterion).
        let path =
            std::env::var("AP11_DONOR_GLB").expect("AP11_DONOR_GLB must name the frozen donor GLB");
        let bytes = std::fs::read(&path).expect("the frozen donor must be readable");
        let frozen = crate::census::intake(&bytes, "kaisa_orig.glb", "not a generator output")
            .expect("the frozen donor must intake");
        assert_eq!(frozen.record.census.boundary_edges, 51_641);
        assert_eq!(frozen.record.census.nonmanifold_edges, 445_577);
        let mut degenerate_faces = 0usize;
        for part in &frozen.parts {
            for face in part.data.indices.chunks_exact(3) {
                let (a, b, c) = (face[0], face[1], face[2]);
                if a == b || b == c || a == c {
                    degenerate_faces += 1;
                    continue;
                }
                let pa = to_f64(part.data.positions[a as usize]);
                let pb = to_f64(part.data.positions[b as usize]);
                let pc = to_f64(part.data.positions[c as usize]);
                if triangle_is_degenerate(pa, pb, pc) {
                    degenerate_faces += 1;
                }
            }
        }
        assert_eq!(degenerate_faces, 486);
    }

    #[test]
    fn certification_refuses_self_intersecting_tetrahedra() {
        // Two disjoint closed tetrahedra, each manifold on its
        // own, pushed through each other: the manifold proof
        // passes, the self-intersection proof must refuse.
        let (mut positions, mut indices) = tetrahedron([0.0, 0.0, 0.0], 0);
        let (more_positions, more_indices) = tetrahedron([0.25, 0.25, 0.25], 4);
        positions.extend(more_positions);
        indices.extend(more_indices);
        let data = primitive(positions, indices);
        verify_manifold(&data).expect("two closed tetrahedra are manifold");
        let error = certify(&data).expect_err("interpenetration must not certify");
        match error {
            MeshfitError::CertificationRefused { check, detail } => {
                assert_eq!(check, "self-intersection");
                assert!(detail.contains("intersect"), "{detail}");
            }
            other => panic!("expected self-intersection refusal, got {other}"),
        }
    }

    #[test]
    fn tampered_certificate_is_refused_never_repaired() {
        let mesh = certified_box();
        let mut tampered = mesh.certificate().expect("certified").clone();
        tampered.vertex_count += 1;
        let rejoined = CertifiedMesh::with_certificate(mesh.data.clone(), tampered);
        assert!(
            matches!(rejoined.state(), CertificateState::Refused { .. }),
            "got {}",
            rejoined.state()
        );
        let mut wrong_format = mesh.certificate().expect("certified").clone();
        wrong_format.format = "meshfit-cert/99".to_string();
        let rejoined = CertifiedMesh::with_certificate(mesh.data.clone(), wrong_format);
        assert!(matches!(rejoined.state(), CertificateState::Refused { .. }));
    }

    #[test]
    fn gate_recompute_refuses_a_nonmanifold_part() {
        let (positions, mut indices) = box_mesh([1.0, 1.0, 1.0]);
        indices.truncate(indices.len() - 3);
        let part = MeshPart {
            name: "open#0".to_string(),
            mesh_index: 0,
            primitive_index: 0,
            data: primitive(positions, indices),
        };
        let entry = judge_certificates(
            std::slice::from_ref(&part),
            &BTreeMap::new(),
            CertificateGatePolicy::Recompute,
        );
        assert_eq!(entry.status, "fail", "{}", entry.detail);
        assert!(entry.detail.contains("manifold"), "{}", entry.detail);
    }
}
