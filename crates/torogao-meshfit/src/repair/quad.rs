//! Boundary quad propagation: `simple_quad_fill` and
//! `repair_notches` (the original's "OpenQuad" machinery).
//!
//! Propagation grows one quad from a seed boundary edge: candidate
//! growth edges at the seed's two anchor vertices are scored by
//! angle regularity, length match, and alignment with the seed
//! face's normal; the winning growth edge's far vertex either
//! merges with an existing corner vertex (found by cone search)
//! or spawns a new vertex at the parallelogram point. The created
//! face is oriented against the seed's reference face, and the
//! next seed is the boundary edge opposite or adjacent to the
//! growth, as in the original.
//!
//! Selection is modelled as an explicit edge-id set (the
//! original's edge selection flags). Faces are never deleted by
//! these operators, so face ids are stable across a propagation.

use super::fill::directions_collinear;
use super::{
    PolyMesh, RepairError, Topology, angle_between, corner_angle, edge_key, newell_normal, vec_add,
    vec_cross, vec_dot, vec_len, vec_scale, vec_sub,
};
use std::collections::HashSet;
use std::f64::consts::PI;

/// `simple_quad_fill` repeat bounds (the operator's property
/// range).
pub const REPEAT_MIN: u32 = 1;
/// See [`REPEAT_MIN`].
pub const REPEAT_MAX: u32 = 128;
/// `repair_notches` pass-cap bounds (the operator's property
/// range).
pub const MAX_PASSES_MIN: u32 = 1;
/// See [`MAX_PASSES_MIN`].
pub const MAX_PASSES_MAX: u32 = 1024;
/// `repair_notches` default pass cap (the operator's default).
pub const MAX_PASSES_DEFAULT: u32 = 64;

/// Default growth flat limit, degrees (the operator's default):
/// a growth edge may deviate from the seed edge's line by at most
/// this much at the shared anchor.
pub const FLAT_LIMIT_DEG_DEFAULT: f64 = 45.0;

/// Corner/alignment candidate search cone, degrees.
const CONE_DEG: f64 = 25.0;
/// Reflex margin in the same-face growth rule, degrees: a
/// non-convex in-face corner grows only when its angle is below
/// `180° - 5°`.
const REFLEX_MARGIN_DEG: f64 = 5.0;
/// Scoring weights (the original's regularity score).
const SCORE_LENGTH_WEIGHT: f64 = 0.5;
/// See [`SCORE_LENGTH_WEIGHT`].
const SCORE_NORMAL_WEIGHT: f64 = 0.75;
/// Corner-candidate distance tiebreak weight.
const CORNER_DISTANCE_WEIGHT: f64 = 0.1;

/// Quad-propagation report.
#[derive(Debug, Clone, PartialEq)]
pub struct QuadReport {
    /// Faces created, in creation order (face ids).
    pub created_faces: Vec<u32>,
}

/// Grow quads from the selected boundary edges, up to `repeat`
/// propagations, stopping at the first propagation that creates
/// nothing. Each propagation re-seeds from the previous quad's
/// next boundary edge, as in the original.
///
/// `selected_edges` are undirected endpoint pairs. The default
/// growth flat limit (45°) applies.
pub fn simple_quad_fill(
    mesh: &mut PolyMesh,
    selected_edges: &[(u32, u32)],
    repeat: u32,
) -> Result<QuadReport, RepairError> {
    if !(REPEAT_MIN..=REPEAT_MAX).contains(&repeat) {
        return Err(RepairError::RepeatOutOfRange { repeat });
    }
    let mut selection = resolve_selection(mesh, selected_edges)?;
    let mut created: Vec<u32> = Vec::new();
    for _ in 0..repeat {
        match propagate(mesh, &mut selection, FLAT_LIMIT_DEG_DEFAULT) {
            Some(face) => created.push(face),
            None => break,
        }
    }
    Ok(QuadReport {
        created_faces: created,
    })
}

/// Repair notches: repeatedly propagate over the boundary loops
/// touching the selection (or all boundary loops when nothing is
/// selected) until a full pass creates nothing, capped at
/// `max_passes` passes. Newly created faces' non-manifold edges
/// join the target set as the passes proceed.
///
/// Note: the original operator carries a `tol_factor` property
/// that its implementation never reads; it is omitted here rather
/// than ported as dead surface.
pub fn repair_notches(
    mesh: &mut PolyMesh,
    selected_edges: &[(u32, u32)],
    max_passes: u32,
) -> Result<QuadReport, RepairError> {
    if !(MAX_PASSES_MIN..=MAX_PASSES_MAX).contains(&max_passes) {
        return Err(RepairError::MaxPassesOutOfRange { max_passes });
    }
    let selection = resolve_selection(mesh, selected_edges)?;
    // Target loops: loops containing a selected edge, else all.
    let loops = super::boundary_loops(mesh);
    let mut target: HashSet<u32> = HashSet::new();
    if selection.is_empty() {
        for lp in &loops {
            target.extend(lp.edges.iter().copied());
        }
    } else {
        for lp in &loops {
            if lp.edges.iter().any(|e| selection.contains(e)) {
                target.extend(lp.edges.iter().copied());
            }
        }
    }
    let mut created: Vec<u32> = Vec::new();
    for _pass in 0..max_passes {
        // This pass's seeds: the *current* boundary edges that
        // belong to the target set, in edge index order.
        let topo = Topology::build(mesh);
        let seeds: Vec<u32> = (0..mesh.edge_count() as u32)
            .filter(|&e| topo.face_use(e) != 2 && target.contains(&e))
            .collect();
        let mut pass_created = false;
        for seed in seeds {
            let mut sel: HashSet<u32> = HashSet::from([seed]);
            if let Some(face) = propagate(mesh, &mut sel, FLAT_LIMIT_DEG_DEFAULT) {
                pass_created = true;
                created.push(face);
                // The created face's non-manifold edges join the
                // target set.
                let topo2 = Topology::build(mesh);
                let face_verts = mesh.faces()[face as usize].clone();
                let n = face_verts.len();
                for i in 0..n {
                    if let Some(e) = mesh.edge_between(face_verts[i], face_verts[(i + 1) % n]) {
                        if topo2.face_use(e) != 2 {
                            target.insert(e);
                        }
                    }
                }
            }
        }
        if !pass_created {
            break;
        }
    }
    Ok(QuadReport {
        created_faces: created,
    })
}

/// Resolve caller-given endpoint pairs to edge ids.
fn resolve_selection(
    mesh: &PolyMesh,
    selected_edges: &[(u32, u32)],
) -> Result<HashSet<u32>, RepairError> {
    let mut set: HashSet<u32> = HashSet::new();
    for &(a, b) in selected_edges {
        match mesh.edge_between(a, b) {
            Some(e) => {
                set.insert(e);
            }
            None => return Err(RepairError::UnknownEdge { a, b }),
        }
    }
    Ok(set)
}

/// One propagation. Mirrors the original step for step; see the
/// module docs. On success the selection is advanced to the next
/// seed (or emptied); on failure the selection reflects the
/// original's flag mutations up to the failure point.
fn propagate(
    mesh: &mut PolyMesh,
    selection: &mut HashSet<u32>,
    flat_limit_deg: f64,
) -> Option<u32> {
    let topo = Topology::build(mesh);
    // Selected edges with at most one face use, ascending.
    let mut selected: Vec<u32> = (0..mesh.edge_count() as u32)
        .filter(|&e| selection.contains(&e) && topo.face_use(e) <= 1)
        .collect();
    if selected.len() == 2 {
        // Keep the shorter of the two when they share a vertex;
        // otherwise the propagation has no seed. Only the two
        // edges' selection flags change.
        let [a1, b1] = mesh.edge_ends(selected[0]);
        let [a2, b2] = mesh.edge_ends(selected[1]);
        let shared = a1 == a2 || a1 == b2 || b1 == a2 || b1 == b2;
        selection.remove(&selected[0]);
        selection.remove(&selected[1]);
        if !shared {
            return None;
        }
        let l0 = edge_length(mesh, selected[0]);
        let l1 = edge_length(mesh, selected[1]);
        let keep = if l0 <= l1 { selected[0] } else { selected[1] };
        selection.insert(keep);
        selected = vec![keep];
    }
    if selected.len() != 1 {
        return None;
    }
    let seed = selected[0];
    selection.remove(&seed);
    let [va, vb] = mesh.edge_ends(seed);
    // The reference face is the seed's single adjacent face; a
    // wire-edge seed (no faces) propagates without one.
    let reference_face = topo.edge_faces(seed).first().copied();
    let growth = evaluate_growth_edges(mesh, &topo, seed, va, vb, reference_face, flat_limit_deg)?;
    let (anchor, via) = growth_anchor_via(mesh, growth, va, vb);
    let source = if anchor == va { vb } else { va };

    // A zero expected-corner direction ends the propagation
    // before any candidate search.
    let dir = vec_add(
        vec_sub(
            mesh.positions()[source as usize],
            mesh.positions()[anchor as usize],
        ),
        vec_sub(
            mesh.positions()[via as usize],
            mesh.positions()[anchor as usize],
        ),
    );
    if vec_len(dir) == 0.0 {
        return None;
    }

    // Corner search.
    let corner = find_corner_candidate(mesh, &topo, source, anchor, via)
        .or_else(|| find_alignment_candidate(mesh, &topo, source, anchor, via));
    let (corner_vert, merged) = match corner {
        Some(v) => (v, true),
        None => {
            let pa = mesh.positions()[anchor as usize];
            let ps = mesh.positions()[source as usize];
            let pv = mesh.positions()[via as usize];
            let pos = vec_add(pa, vec_add(vec_sub(ps, pa), vec_sub(pv, pa)));
            (mesh.add_vertex(pos), false)
        }
    };

    // Geometry order: corner, source, anchor, via — deduplicated,
    // order preserved.
    let mut geom: Vec<u32> = Vec::with_capacity(4);
    for v in [corner_vert, source, anchor, via] {
        if !geom.contains(&v) {
            geom.push(v);
        }
    }
    if geom.len() < 4 {
        return None;
    }
    let face = contextual_create(mesh, &geom)?;
    // Orient against the reference face, when there is one.
    if let Some(reference) = reference_face {
        let ref_normal = face_normal(mesh, reference);
        let new_normal = newell_normal(mesh.positions(), &mesh.faces()[face as usize].clone());
        if vec_dot(new_normal, ref_normal) < 0.0 {
            mesh.flip_face(face);
        }
    }
    // Next seed.
    let topo2 = Topology::build(mesh);
    let next = if merged {
        next_boundary_edge(&topo2, corner_vert, &[seed, growth])
    } else {
        opposite_quad_edge(mesh, face, seed)
    };
    if let Some(next_edge) = next {
        selection.clear();
        selection.insert(next_edge);
    }
    Some(face)
}

/// For a growth edge, the anchor (the seed endpoint it hangs off)
/// and the via (its other endpoint). The growth edge is incident
/// to exactly one of the seed's endpoints by construction.
fn growth_anchor_via(mesh: &PolyMesh, growth: u32, va: u32, vb: u32) -> (u32, u32) {
    let [g0, g1] = mesh.edge_ends(growth);
    if g0 == va || g1 == va {
        let via = if g0 == va { g1 } else { g0 };
        (va, via)
    } else {
        let via = if g0 == vb { g1 } else { g0 };
        (vb, via)
    }
}

fn edge_length(mesh: &PolyMesh, edge: u32) -> f64 {
    let [a, b] = mesh.edge_ends(edge);
    vec_len(vec_sub(
        mesh.positions()[b as usize],
        mesh.positions()[a as usize],
    ))
}

/// The reference face's normalized Newell normal (zero vector for
/// a degenerate face).
fn face_normal(mesh: &PolyMesh, face_id: u32) -> [f64; 3] {
    let face = mesh.faces()[face_id as usize].clone();
    let n = newell_normal(mesh.positions(), &face);
    let len = vec_len(n);
    if len == 0.0 {
        [0.0, 0.0, 0.0]
    } else {
        vec_scale(n, 1.0 / len)
    }
}

/// Score the growth candidates at both anchors and return the
/// winning edge (stable: earliest collected wins ties). Mirrors
/// the original's `evaluate_growth_edges`.
fn evaluate_growth_edges(
    mesh: &PolyMesh,
    topo: &Topology,
    seed: u32,
    va: u32,
    vb: u32,
    reference_face: Option<u32>,
    flat_limit_deg: f64,
) -> Option<u32> {
    let positions = mesh.positions();
    let seed_len = edge_length(mesh, seed);
    let ref_normal = reference_face.map(|f| face_normal(mesh, f));
    let mut candidates: Vec<(f64, u32)> = Vec::new();
    for anchor in [va, vb] {
        let other = if anchor == va { vb } else { va };
        for &cand in topo.vert_edges(anchor) {
            if cand == seed || topo.face_use(cand) != 1 {
                continue;
            }
            if !is_growth_edge(
                mesh,
                topo,
                cand,
                anchor,
                other,
                reference_face,
                flat_limit_deg,
            ) {
                continue;
            }
            let [c0, c1] = mesh.edge_ends(cand);
            let far = if c0 == anchor { c1 } else { c0 };
            // Angle at the anchor between the growth edge and the
            // seed edge (toward the seed's other endpoint). A
            // zero-length direction scores a flat 1.0 angle term,
            // as in the original's exception path.
            let angle_score = match angle_between(
                vec_sub(positions[far as usize], positions[anchor as usize]),
                vec_sub(positions[other as usize], positions[anchor as usize]),
            ) {
                Some(a) => a / PI,
                None => 1.0,
            };
            let len_diff = (edge_length(mesh, cand) - seed_len).abs() / seed_len.max(1e-6);
            let dir = vec_sub(positions[far as usize], positions[anchor as usize]);
            let dir_len = vec_len(dir);
            let normal_score = match ref_normal {
                None => 0.0,
                Some(ref n) => {
                    if dir_len == 0.0 {
                        0.0
                    } else {
                        vec_dot(vec_scale(dir, 1.0 / dir_len), *n).abs()
                    }
                }
            };
            let score =
                angle_score + SCORE_LENGTH_WEIGHT * len_diff + SCORE_NORMAL_WEIGHT * normal_score;
            candidates.push((score, cand));
        }
    }
    // Stable ascending sort: collection order breaks ties.
    candidates.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    candidates.first().map(|&(_, e)| e)
}

/// Whether `edge` may grow a quad at `anchor`, per the original's
/// `is_growth_edge`: a same-face edge grows only through a
/// non-convex corner whose angle is below `180° - 5°`; any other
/// edge grows when the angle it makes with the seed edge at the
/// anchor stays within `180° - flat_limit`.
fn is_growth_edge(
    mesh: &PolyMesh,
    topo: &Topology,
    edge: u32,
    anchor: u32,
    other_anchor: u32,
    reference_face: Option<u32>,
    flat_limit_deg: f64,
) -> bool {
    let positions = mesh.positions();
    let [e0, e1] = mesh.edge_ends(edge);
    let far = if e0 == anchor { e1 } else { e0 };
    let in_reference = match reference_face {
        Some(reference) => topo.edge_faces(edge).contains(&reference),
        None => false,
    };
    if in_reference {
        let reference = reference_face.expect("checked above");
        // Find this edge's loop in the reference face. The loop's
        // corner vertex is the edge's first vertex in the face's
        // winding: the loop arrives there from the previous face
        // vertex and leaves along this edge.
        let face = &mesh.faces()[reference as usize];
        let n = face.len();
        let mut found: Option<usize> = None;
        for i in 0..n {
            if edge_key(face[i], face[(i + 1) % n]) == edge_key(e0, e1) {
                found = Some(i);
                break;
            }
        }
        let i = match found {
            Some(i) => i,
            None => return false,
        };
        let prev = face[(i + n - 1) % n];
        let lv0 = face[i];
        let lv1 = face[(i + 1) % n];
        // Convexity at lv0: the loop turns the same way as the
        // face's overall winding (Newell sign test, mirroring
        // BM_loop_is_convex on the positions).
        let convex = loop_is_convex(mesh, reference, prev, lv0, lv1);
        if !convex {
            let angle = corner_angle(
                positions[prev as usize],
                positions[lv0 as usize],
                positions[lv1 as usize],
            );
            return angle < (180.0 - REFLEX_MARGIN_DEG).to_radians();
        }
        return false;
    }
    let angle = match angle_between(
        vec_sub(positions[far as usize], positions[anchor as usize]),
        vec_sub(positions[other_anchor as usize], positions[anchor as usize]),
    ) {
        Some(a) => a,
        None => return false,
    };
    angle <= (180.0 - flat_limit_deg).to_radians()
}

/// Convexity of the loop corner at `v1` in face `face_id`, where
/// the loop arrives from `v0` and leaves toward `v2`: the corner
/// is convex when its turn agrees with the face normal (the
/// collinear case counts as convex, mirroring
/// `is_flt_ge(..., 0.0)` on the signed sine).
fn loop_is_convex(mesh: &PolyMesh, face_id: u32, v0: u32, v1: u32, v2: u32) -> bool {
    let positions = mesh.positions();
    let face = mesh.faces()[face_id as usize].clone();
    let normal = newell_normal(positions, &face);
    let l = vec_cross(
        vec_sub(positions[v1 as usize], positions[v0 as usize]),
        vec_sub(positions[v2 as usize], positions[v1 as usize]),
    );
    vec_dot(l, normal) >= 0.0 || directions_collinear(l, normal)
}

/// Cone search for an existing corner vertex: among the via
/// vertex's 1-face edges, the candidate whose direction from the
/// anchor best matches the expected corner direction.
fn find_corner_candidate(
    mesh: &PolyMesh,
    topo: &Topology,
    source: u32,
    anchor: u32,
    via: u32,
) -> Option<u32> {
    let positions = mesh.positions();
    let dir = vec_add(
        vec_sub(positions[source as usize], positions[anchor as usize]),
        vec_sub(positions[via as usize], positions[anchor as usize]),
    );
    if vec_len(dir) == 0.0 {
        return None;
    }
    let dir = vec_scale(dir, 1.0 / vec_len(dir));
    let cone = CONE_DEG.to_radians();
    let mut best: Option<(f64, u32)> = None;
    for &e in topo.vert_edges(via) {
        if topo.face_use(e) != 1 {
            continue;
        }
        let [a, b] = mesh.edge_ends(e);
        let w = if a == via { b } else { a };
        if w == anchor || w == source {
            continue;
        }
        let to_w = vec_sub(positions[w as usize], positions[anchor as usize]);
        let angle = match angle_between(to_w, dir) {
            Some(a) => a,
            None => continue,
        };
        if angle > cone {
            continue;
        }
        let score = angle + CORNER_DISTANCE_WEIGHT * vec_len(to_w);
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, w));
        }
    }
    best.map(|(_, w)| w)
}

/// Alignment search: like the corner search, but over the source
/// vertex's 1-face edges (skipping only the anchor).
fn find_alignment_candidate(
    mesh: &PolyMesh,
    topo: &Topology,
    source: u32,
    anchor: u32,
    via: u32,
) -> Option<u32> {
    let positions = mesh.positions();
    let dir = vec_add(
        vec_sub(positions[source as usize], positions[anchor as usize]),
        vec_sub(positions[via as usize], positions[anchor as usize]),
    );
    if vec_len(dir) == 0.0 {
        return None;
    }
    let dir = vec_scale(dir, 1.0 / vec_len(dir));
    let cone = CONE_DEG.to_radians();
    let mut best: Option<(f64, u32)> = None;
    for &e in topo.vert_edges(source) {
        if topo.face_use(e) != 1 {
            continue;
        }
        let [a, b] = mesh.edge_ends(e);
        let w = if a == source { b } else { a };
        if w == anchor {
            continue;
        }
        let to_w = vec_sub(positions[w as usize], positions[anchor as usize]);
        let angle = match angle_between(to_w, dir) {
            Some(a) => a,
            None => continue,
        };
        if angle > cone {
            continue;
        }
        let score = angle + CORNER_DISTANCE_WEIGHT * vec_len(to_w);
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, w));
        }
    }
    best.map(|(_, w)| w)
}

/// Create a face over `geom` unless a face with the same vertex
/// set already exists, in which case that face is returned
/// (bmesh `contextual_create` existence behaviour).
///
/// The created face's winding is contextual, as in the
/// original: the first cycle edge that already exists with an
/// incident face fixes the winding — the new face must traverse
/// that edge opposite to the existing face's traversal, so the
/// cycle is reversed when the given order traverses it the same
/// way. With no constrained edge, the given order stands.
fn contextual_create(mesh: &mut PolyMesh, geom: &[u32]) -> Option<u32> {
    let mut want: Vec<u32> = geom.to_vec();
    want.sort_unstable();
    for (id, face) in mesh.faces().iter().enumerate() {
        if face.len() == want.len() {
            let mut have = face.clone();
            have.sort_unstable();
            if have == want {
                return Some(id as u32);
            }
        }
    }
    let topo = Topology::build(mesh);
    let mut verts: Vec<u32> = geom.to_vec();
    let n = verts.len();
    'orient: for i in 0..n {
        let (x, y) = (verts[i], verts[(i + 1) % n]);
        if let Some(e) = mesh.edge_between(x, y) {
            let faces = topo.edge_faces(e);
            if faces.is_empty() {
                continue;
            }
            let f = &mesh.faces()[faces[0] as usize];
            let m = f.len();
            for j in 0..m {
                if f[j] == x && f[(j + 1) % m] == y {
                    // The existing face traverses the edge the
                    // same way: reverse the cycle.
                    verts.reverse();
                    break 'orient;
                }
                if f[j] == y && f[(j + 1) % m] == x {
                    // Already opposite: the order stands.
                    break 'orient;
                }
            }
        }
    }
    Some(mesh.add_face(verts))
}

/// The first 1-face edge at `vertex` not in `exclude` (link
/// order), if any.
fn next_boundary_edge(topo: &Topology, vertex: u32, exclude: &[u32]) -> Option<u32> {
    topo.vert_edges(vertex)
        .iter()
        .copied()
        .find(|&e| topo.face_use(e) == 1 && !exclude.contains(&e))
}

/// The edge of quad `face_id` opposite `seed`: the face's only
/// edge sharing no vertex with the seed.
fn opposite_quad_edge(mesh: &PolyMesh, face_id: u32, seed: u32) -> Option<u32> {
    let [sa, sb] = mesh.edge_ends(seed);
    let face = mesh.faces()[face_id as usize].clone();
    let n = face.len();
    for i in 0..n {
        let (a, b) = (face[i], face[(i + 1) % n]);
        if a != sa && a != sb && b != sa && b != sb {
            return mesh.edge_between(a, b);
        }
    }
    None
}
