//! Static mesh audit — the two Gate A1 checks the Phase 3
//! mesh core did not carry: coplanar-surface (Z-fighting)
//! detection and floating-island detection.
//!
//! Clean-room: the checks are written from the technique
//! description alone (coplanar surfaces flicker because
//! the depth buffer cannot separate them; a disconnected
//! component that touches nothing and rests on nothing is
//! an unsupported island). No third-party code was read.
//!
//! Both checks are pure functions of the document's
//! positions and faces, deterministic (all iteration is
//! in index order or over sorted keys; hash maps are used
//! for candidate lookup only and never influence order),
//! and bounded: the document bound (`MAX_VERTICES`) caps
//! the input, candidate generation is bucketed by plane
//! signature so the pairwise work stays near-linear in
//! practice, and every reported list is sorted.

use std::collections::HashMap;

use crate::doc::{MeshDoc, MeshRefusal};

/// Tunables for the audit. Distances are in the mesh's
/// own units; `Default` is the gate's standing setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditConfig {
    /// Two surfaces count as coplanar when every vertex
    /// of each lies within this distance of the other's
    /// plane.
    pub plane_eps: f32,
    /// Normals count as aligned (parallel or opposed)
    /// when the absolute dot product reaches this value.
    pub normal_cos: f32,
    /// A coplanar pair is reported only when the
    /// projected overlap area exceeds this floor (shared
    /// edges and points do not count).
    pub min_overlap_area: f32,
    /// A component counts as resting on the ground plane
    /// (`up == 0`) when its lowest vertex is within this
    /// distance of it.
    pub ground_eps: f32,
    /// The up axis: 0 = X, 1 = Y, 2 = Z. This estate's
    /// convention is Y-up.
    pub up_axis: usize,
}

impl Default for AuditConfig {
    fn default() -> Self {
        AuditConfig {
            plane_eps: 1.0e-4,
            normal_cos: 0.999,
            min_overlap_area: 1.0e-8,
            ground_eps: 1.0e-4,
            up_axis: 1,
        }
    }
}

/// One reported coplanar pair, by face index.
#[derive(Debug, Clone, PartialEq)]
pub struct CoplanarPair {
    pub face_a: usize,
    pub face_b: usize,
    /// Largest plane separation measured between the
    /// pair's triangles (never above `plane_eps`).
    pub separation: f32,
    /// Largest projected overlap area between the pair's
    /// triangles (always above `min_overlap_area`).
    pub overlap_area: f32,
}

/// One reported floating island: a connected component
/// that is not the principal component and does not
/// rest on the ground plane.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatingIsland {
    /// Lowest face index in the component.
    pub first_face: usize,
    pub face_count: usize,
    pub vertex_count: usize,
    /// The component's lowest vertex along the up axis.
    pub min_up: f32,
}

/// The audit report. Both lists are sorted and complete
/// for the given config: an empty report is a measured
/// zero, meaningful only alongside the planted-defect
/// gate tests that prove the checks fire.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshAudit {
    pub coplanar_pairs: Vec<CoplanarPair>,
    pub floating_islands: Vec<FloatingIsland>,
}

impl MeshAudit {
    pub fn is_clean(&self) -> bool {
        self.coplanar_pairs.is_empty() && self.floating_islands.is_empty()
    }
}

/// One triangulated face fragment with its plane.
struct Tri {
    face: usize,
    pts: [[f32; 3]; 3],
    normal: [f32; 3],
    offset: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Fan-triangulate the document's faces. Degenerate
/// triangles (zero area) are skipped: they are the
/// degenerate-face check's business, and a zero-area
/// triangle has no plane worth comparing.
fn triangulate(doc: &MeshDoc) -> Result<Vec<Tri>, MeshRefusal> {
    let n = doc.positions.len();
    let mut tris = Vec::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        for &idx in face {
            if (idx as usize) >= n {
                return Err(MeshRefusal::new(
                    "AuditIndexOutOfRange",
                    format!("face {fi} references vertex {idx} of {n}"),
                ));
            }
        }
        if face.len() < 3 {
            continue;
        }
        let p0 = doc.positions[face[0] as usize];
        for k in 1..face.len() - 1 {
            let p1 = doc.positions[face[k] as usize];
            let p2 = doc.positions[face[k + 1] as usize];
            let c = cross(sub(p1, p0), sub(p2, p0));
            let len = dot(c, c).sqrt();
            if len == 0.0 {
                continue;
            }
            let normal = [c[0] / len, c[1] / len, c[2] / len];
            let offset = dot(normal, p0);
            tris.push(Tri {
                face: fi,
                pts: [p0, p1, p2],
                normal,
                offset,
            });
        }
    }
    Ok(tris)
}

/// Project a 3D point onto the plane's dominant 2D axes
/// (the axis of the normal's largest component is
/// dropped, so the projection never collapses a
/// non-degenerate triangle on that plane).
fn project(p: [f32; 3], drop: usize) -> [f32; 2] {
    match drop {
        0 => [p[1], p[2]],
        1 => [p[0], p[2]],
        _ => [p[0], p[1]],
    }
}

fn signed_area_2d(t: &[[f32; 2]; 3]) -> f32 {
    let (a, b, c) = (t[0], t[1], t[2]);
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
}

/// Positive-area overlap of two triangles already known
/// to lie (nearly) on one plane: clip the second against
/// the first's half-planes in the first's winding and
/// measure the surviving polygon. Returns 0.0 when the
/// interiors do not overlap (shared edges/points give a
/// zero-area polygon and so do not count).
fn overlap_area(a: &Tri, b: &Tri) -> f32 {
    let drop = {
        let n = a.normal;
        if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
            0
        } else if n[1].abs() >= n[2].abs() {
            1
        } else {
            2
        }
    };
    let ta: [[f32; 2]; 3] = [
        project(a.pts[0], drop),
        project(a.pts[1], drop),
        project(a.pts[2], drop),
    ];
    let tb: [[f32; 2]; 3] = [
        project(b.pts[0], drop),
        project(b.pts[1], drop),
        project(b.pts[2], drop),
    ];
    let orient = signed_area_2d(&ta).signum();
    if orient == 0.0 {
        return 0.0;
    }
    // Sutherland–Hodgman against each edge of `ta`.
    let mut poly: Vec<[f32; 2]> = tb.to_vec();
    for e in 0..3 {
        if poly.is_empty() {
            break;
        }
        let p = ta[e];
        let q = ta[(e + 1) % 3];
        let edge = [q[0] - p[0], q[1] - p[1]];
        let side = |pt: [f32; 2]| -> f32 {
            orient * (edge[0] * (pt[1] - p[1]) - edge[1] * (pt[0] - p[0]))
        };
        let mut next: Vec<[f32; 2]> = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let cur = poly[i];
            let prev = poly[(i + poly.len() - 1) % poly.len()];
            let (sc, sp) = (side(cur), side(prev));
            if sc >= 0.0 {
                if sp < 0.0 {
                    let t = sp / (sp - sc);
                    next.push([
                        prev[0] + t * (cur[0] - prev[0]),
                        prev[1] + t * (cur[1] - prev[1]),
                    ]);
                }
                next.push(cur);
            } else if sp >= 0.0 {
                let t = sp / (sp - sc);
                next.push([
                    prev[0] + t * (cur[0] - prev[0]),
                    prev[1] + t * (cur[1] - prev[1]),
                ]);
            }
        }
        poly = next;
    }
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0f32;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        area += p[0] * q[1] - q[0] * p[1];
    }
    0.5 * area.abs()
}

/// The normal-bucket scale for candidate generation.
/// A cell is 1/16 of a unit normal — wider than the
/// largest per-component difference (about 0.045) two
/// unit normals can have while still passing
/// `normal_cos = 0.999` — so any pair that can pass the
/// alignment test sits in the same or an adjacent cell,
/// and the ±1 neighbour search misses none of them.
/// Pairwise work is bounded by the per-cell density,
/// not the mesh size squared.
const NORMAL_CELLS: f32 = 16.0;

fn bucket_key(t: &Tri) -> (i32, i32, i32) {
    // Fold the normal onto a canonical hemisphere by
    // its dominant component's sign, so a back-to-back
    // pair (opposed windings on one plane) buckets
    // together: the alignment test uses the absolute
    // dot product, and the bucket must agree with it.
    let n = t.normal;
    let dominant = if n[0].abs() >= n[1].abs() && n[0].abs() >= n[2].abs() {
        n[0]
    } else if n[1].abs() >= n[2].abs() {
        n[1]
    } else {
        n[2]
    };
    let s = if dominant < 0.0 { -1.0 } else { 1.0 };
    (
        (s * n[0] * NORMAL_CELLS).round() as i32,
        (s * n[1] * NORMAL_CELLS).round() as i32,
        (s * n[2] * NORMAL_CELLS).round() as i32,
    )
}

fn find_coplanar(tris: &[Tri], cfg: &AuditConfig) -> Vec<CoplanarPair> {
    let mut buckets: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        buckets.entry(bucket_key(t)).or_default().push(i);
    }
    // Best (largest overlap, then smallest separation)
    // measurement per face pair.
    let mut best: HashMap<(usize, usize), (f32, f32)> = HashMap::new();
    for (i, a) in tris.iter().enumerate() {
        let key = bucket_key(a);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    {
                        let probe = (key.0 + dx, key.1 + dy, key.2 + dz);
                        let Some(cell) = buckets.get(&probe) else {
                            continue;
                        };
                        for &j in cell {
                            if j <= i {
                                continue;
                            }
                            let b = &tris[j];
                            if a.face == b.face {
                                continue;
                            }
                            if dot(a.normal, b.normal).abs() < cfg.normal_cos {
                                continue;
                            }
                            // Mutual plane separation: every
                            // vertex of each triangle within
                            // eps of the other's plane.
                            let mut sep = 0.0f32;
                            for p in &b.pts {
                                sep = sep.max((dot(a.normal, *p) - a.offset).abs());
                            }
                            for p in &a.pts {
                                sep = sep.max((dot(b.normal, *p) - b.offset).abs());
                            }
                            if sep > cfg.plane_eps {
                                continue;
                            }
                            let area = overlap_area(a, b);
                            if area <= cfg.min_overlap_area {
                                continue;
                            }
                            let pair = if a.face < b.face {
                                (a.face, b.face)
                            } else {
                                (b.face, a.face)
                            };
                            let entry = best.entry(pair).or_insert((0.0, f32::MAX));
                            if area > entry.0 || (area == entry.0 && sep < entry.1) {
                                *entry = (area, sep);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut pairs: Vec<CoplanarPair> = best
        .into_iter()
        .map(
            |((face_a, face_b), (overlap_area, separation))| CoplanarPair {
                face_a,
                face_b,
                separation,
                overlap_area,
            },
        )
        .collect();
    pairs.sort_by_key(|p| (p.face_a, p.face_b));
    pairs
}

fn find_islands(doc: &MeshDoc, cfg: &AuditConfig) -> Vec<FloatingIsland> {
    let face_count = doc.faces.len();
    if face_count == 0 {
        return Vec::new();
    }
    // Union–find over faces sharing at least one vertex.
    let mut parent: Vec<usize> = (0..face_count).collect();
    fn root(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut by_vertex: HashMap<u32, usize> = HashMap::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        for &v in face {
            match by_vertex.get(&v) {
                Some(&other) => {
                    let (ra, rb) = (root(&mut parent, fi), root(&mut parent, other));
                    if ra != rb {
                        parent[rb] = ra;
                    }
                }
                None => {
                    by_vertex.insert(v, fi);
                }
            }
        }
    }
    // Component census in face order (deterministic).
    struct Comp {
        first_face: usize,
        faces: usize,
        vertices: Vec<u32>,
        min_up: f32,
    }
    let mut comps: Vec<Comp> = Vec::new();
    let mut comp_of_root: HashMap<usize, usize> = HashMap::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        let r = root(&mut parent, fi);
        let ci = *comp_of_root.entry(r).or_insert_with(|| {
            comps.push(Comp {
                first_face: fi,
                faces: 0,
                vertices: Vec::new(),
                min_up: f32::MAX,
            });
            comps.len() - 1
        });
        let comp = &mut comps[ci];
        comp.faces += 1;
        for &v in face {
            comp.vertices.push(v);
        }
    }
    for comp in comps.iter_mut() {
        comp.vertices.sort_unstable();
        comp.vertices.dedup();
        for &v in &comp.vertices {
            let up = doc.positions[v as usize][cfg.up_axis];
            if up < comp.min_up {
                comp.min_up = up;
            }
        }
    }
    if comps.len() <= 1 {
        return Vec::new();
    }
    // The principal component: most faces, lowest first
    // face on a tie. It is the body everything else is
    // judged against and is never itself an island.
    let mut principal = 0usize;
    for (i, comp) in comps.iter().enumerate() {
        if comp.faces > comps[principal].faces
            || (comp.faces == comps[principal].faces
                && comp.first_face < comps[principal].first_face)
        {
            principal = i;
        }
    }
    let mut islands: Vec<FloatingIsland> = comps
        .iter()
        .enumerate()
        .filter(|(i, comp)| *i != principal && comp.min_up > cfg.ground_eps)
        .map(|(_, comp)| FloatingIsland {
            first_face: comp.first_face,
            face_count: comp.faces,
            vertex_count: comp.vertices.len(),
            min_up: comp.min_up,
        })
        .collect();
    islands.sort_by_key(|i| i.first_face);
    islands
}

/// Run both audit checks over the document's active
/// positions/faces.
pub fn audit_mesh(doc: &MeshDoc, cfg: &AuditConfig) -> Result<MeshAudit, MeshRefusal> {
    if cfg.up_axis > 2 {
        return Err(MeshRefusal::new(
            "AuditBadUpAxis",
            format!("up_axis {} is not 0, 1 or 2", cfg.up_axis),
        ));
    }
    if !(cfg.plane_eps > 0.0) || !(cfg.ground_eps >= 0.0) {
        return Err(MeshRefusal::new(
            "AuditBadEpsilon",
            "plane_eps must be positive and ground_eps non-negative".to_string(),
        ));
    }
    let tris = triangulate(doc)?;
    Ok(MeshAudit {
        coplanar_pairs: find_coplanar(&tris, cfg),
        floating_islands: find_islands(doc, cfg),
    })
}
