//! The SDF-class segmentation algorithm.
//!
//! 1. Face adjacency from shared edges.
//! 2. Per-face Shape Diameter Function: a deterministic cone of rays
//!    cast inward from the face centroid; the SDF is the median hit
//!    distance (Shapira et al. use a weighted cone median; the class
//!    is what matters here, not their exact weights).
//! 3. Two smoothing passes of log-SDF over the adjacency graph.
//! 4. Agglomerative merging of adjacent regions, cheapest first,
//!    until the target part count: cost = sdf_weight * |Δ mean
//!    log-SDF| + concavity_weight * mean boundary concavity term
//!    (concave creases and sharp dihedrals resist merging, so cuts
//!    land on creases and thickness jumps).
//! 5. Absorption of parts smaller than `min_part_faces`.
//! 6. Canonical renumbering (partmap/1 §3): by smallest face index.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

use crate::segmentation::mesh::{Mesh, cross, dot, len, norm, sub};

#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub target_parts: usize,
    pub sdf_weight: f64,
    pub concavity_weight: f64,
    pub min_part_faces: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            target_parts: 6,
            sdf_weight: 1.0,
            concavity_weight: 1.0,
            min_part_faces: 8,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Segmentation {
    /// Part id per face, canonical numbering (partmap/1 §3).
    pub face_parts: Vec<u32>,
    pub part_count: usize,
    /// Mean raw SDF per part (canonical id order).
    pub mean_sdf: Vec<f64>,
    /// Per-face smoothed SDF (diagnostics / S1 thickness evidence).
    pub face_sdf: Vec<f64>,
    pub warnings: Vec<String>,
}

// ---------------- ray casting over a uniform grid ----------------

struct Grid<'a> {
    mesh: &'a Mesh,
    origin: [f64; 3],
    cell: f64,
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
    diag: f64,
}

impl<'a> Grid<'a> {
    fn new(mesh: &'a Mesh) -> Grid<'a> {
        let (lo, _) = mesh.bbox();
        let diag = mesh.diag().max(1e-12);
        let cell = diag / 48.0;
        let mut cells: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
        for (fi, f) in mesh.faces.iter().enumerate() {
            let mut mn = [i32::MAX; 3];
            let mut mx = [i32::MIN; 3];
            for &vi in f {
                let p = mesh.vertex(vi);
                for k in 0..3 {
                    let c = ((p[k] - lo[k]) / cell).floor() as i32;
                    mn[k] = mn[k].min(c);
                    mx[k] = mx[k].max(c);
                }
            }
            for x in mn[0]..=mx[0] {
                for y in mn[1]..=mx[1] {
                    for z in mn[2]..=mx[2] {
                        cells.entry((x, y, z)).or_default().push(fi as u32);
                    }
                }
            }
        }
        Grid {
            mesh,
            origin: lo,
            cell,
            cells,
            diag,
        }
    }

    fn cell_of(&self, p: [f64; 3]) -> (i32, i32, i32) {
        (
            ((p[0] - self.origin[0]) / self.cell).floor() as i32,
            ((p[1] - self.origin[1]) / self.cell).floor() as i32,
            ((p[2] - self.origin[2]) / self.cell).floor() as i32,
        )
    }

    /// Nearest hit distance along the ray, or None. Steps cell by
    /// cell; candidate faces deduplicated with a stamp array.
    fn ray_hit(&self, o: [f64; 3], d: [f64; 3], stamp: &mut [u32], mark: u32) -> Option<f64> {
        let mut best: Option<f64> = None;
        let steps = 64;
        let step_len = self.diag / steps as f64;
        let mut prev_cell: Option<(i32, i32, i32)> = None;
        for s in 0..=steps {
            let t = s as f64 * step_len;
            if let Some(b) = best {
                if t - step_len > b {
                    break;
                }
            }
            let p = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
            let cell = self.cell_of(p);
            if Some(cell) == prev_cell {
                continue;
            }
            prev_cell = Some(cell);
            // visit this cell and its 26 neighbours once per query is
            // too costly; the face AABBs span cells, so the home cell
            // suffices because triangles are registered in every
            // cell their AABB touches and the ray steps are <= cell.
            if let Some(faces) = self.cells.get(&cell) {
                for &fi in faces {
                    if stamp[fi as usize] == mark {
                        continue;
                    }
                    stamp[fi as usize] = mark;
                    if let Some(hit) = ray_tri(self.mesh, fi as usize, o, d) {
                        if hit > 1e-9 && best.is_none_or(|b| hit < b) {
                            best = Some(hit);
                        }
                    }
                }
            }
        }
        best
    }
}

/// Möller–Trumbore, double-sided.
fn ray_tri(mesh: &Mesh, f: usize, o: [f64; 3], d: [f64; 3]) -> Option<f64> {
    let t = mesh.faces[f];
    let (a, b, c) = (mesh.vertex(t[0]), mesh.vertex(t[1]), mesh.vertex(t[2]));
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t_hit = dot(e2, q) * inv;
    if t_hit > 0.0 { Some(t_hit) } else { None }
}

// ---------------- SDF ----------------

/// Deterministic cone of inward ray directions around `-n`:
/// the axis plus two rings of 6 at 20° and 40°.
fn cone_dirs(n: [f64; 3]) -> Vec<[f64; 3]> {
    let axis = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let t1 = norm(cross(n, axis));
    let t2 = cross(n, t1);
    let inward = [-n[0], -n[1], -n[2]];
    let mut dirs = vec![inward];
    for &(ang, phase) in &[(20.0f64, 0.0f64), (40.0, std::f64::consts::PI / 6.0)] {
        let a = ang.to_radians();
        for k in 0..6 {
            let th = phase + k as f64 * std::f64::consts::PI / 3.0;
            let d = [
                inward[0] * a.cos() + (t1[0] * th.cos() + t2[0] * th.sin()) * a.sin(),
                inward[1] * a.cos() + (t1[1] * th.cos() + t2[1] * th.sin()) * a.sin(),
                inward[2] * a.cos() + (t1[2] * th.cos() + t2[2] * th.sin()) * a.sin(),
            ];
            dirs.push(norm(d));
        }
    }
    dirs
}

fn compute_sdf(mesh: &Mesh, adj: &[Vec<(usize, EdgeInfo)>]) -> Vec<f64> {
    let grid = Grid::new(mesh);
    let nf = mesh.face_count();
    let mut stamp = vec![0u32; nf];
    let mut mark = 0u32;
    let diag = mesh.diag();
    let mut sdf = vec![diag; nf];
    for (f, sdf_f) in sdf.iter_mut().enumerate() {
        let n = mesh.face_normal(f);
        if len(n) == 0.0 {
            continue; // degenerate face: keep fallback, smoothing spreads neighbours in
        }
        let c = mesh.face_centroid(f);
        // start slightly inside the surface to avoid self-hit at t=0
        let o = [
            c[0] - n[0] * diag * 1e-6,
            c[1] - n[1] * diag * 1e-6,
            c[2] - n[2] * diag * 1e-6,
        ];
        let mut hits: Vec<f64> = Vec::new();
        for d in cone_dirs(n) {
            mark += 1;
            if let Some(h) = grid.ray_hit(o, d, &mut stamp, mark) {
                hits.push(h);
            }
        }
        if !hits.is_empty() {
            hits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
            *sdf_f = hits[hits.len() / 2]; // median
        }
    }
    // two smoothing passes over log-SDF (Shapira et al. smooth the
    // SDF before clustering; log domain keeps thin parts distinct)
    let mut cur: Vec<f64> = sdf.iter().map(|v| v.max(1e-9).ln()).collect();
    for _ in 0..2 {
        let mut next = cur.clone();
        for f in 0..nf {
            if !adj[f].is_empty() {
                let mean: f64 =
                    adj[f].iter().map(|&(g, _)| cur[g]).sum::<f64>() / adj[f].len() as f64;
                next[f] = 0.5 * cur[f] + 0.5 * mean;
            }
        }
        cur = next;
    }
    cur.iter().map(|v| v.exp()).collect()
}

// ---------------- adjacency ----------------

#[derive(Debug, Clone, Copy)]
pub struct EdgeInfo {
    /// 1 - cos(dihedral angle between the two face normals), 0..2.
    pub bend: f64,
    /// True when the shared edge is a concave valley (from outside).
    pub concave: bool,
}

fn build_adjacency(mesh: &Mesh, warnings: &mut Vec<String>) -> Vec<Vec<(usize, EdgeInfo)>> {
    let nf = mesh.face_count();
    // Adjacency is built on vertex *positions* (exact f32 bit
    // patterns), not vertex indices: estate donors include triangle
    // soup (refrig-rest.glb: 600 faces, 1800 vertices, zero shared
    // indices, positions exactly coincident) which is one connected
    // surface geometrically and must segment as one. Mesh identity
    // and face order are untouched — only adjacency sees positions.
    type PKey = (u32, u32, u32);
    let pkey = |mesh: &Mesh, vi: u32| -> PKey {
        let p = mesh.positions[vi as usize];
        (p[0].to_bits(), p[1].to_bits(), p[2].to_bits())
    };
    let mut edge_faces: BTreeMap<(PKey, PKey), Vec<usize>> = BTreeMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        for e in 0..3 {
            let (a, b) = (pkey(mesh, f[e]), pkey(mesh, f[(e + 1) % 3]));
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let normals: Vec<[f64; 3]> = (0..nf).map(|f| mesh.face_normal(f)).collect();
    let centroids: Vec<[f64; 3]> = (0..nf).map(|f| mesh.face_centroid(f)).collect();
    let mut adj: Vec<Vec<(usize, EdgeInfo)>> = vec![Vec::new(); nf];
    let mut nonmanifold = 0usize;
    let mut boundary = 0usize;
    for faces in edge_faces.values() {
        if faces.len() == 1 {
            boundary += 1;
            continue;
        }
        if faces.len() > 2 {
            nonmanifold += faces.len() - 2;
        }
        // link all pairs (for manifold edges this is exactly one pair)
        for i in 0..faces.len() {
            for j in (i + 1)..faces.len() {
                let (f, g) = (faces[i], faces[j]);
                let bend = 1.0 - dot(normals[f], normals[g]).clamp(-1.0, 1.0);
                // concave valley: the other centroid sits in front of
                // this face's plane (dot > 0) on both sides.
                let concave = dot(sub(centroids[g], centroids[f]), normals[f]) > 0.0
                    && dot(sub(centroids[f], centroids[g]), normals[g]) > 0.0;
                let info = EdgeInfo { bend, concave };
                adj[f].push((g, info));
                adj[g].push((f, info));
            }
        }
    }
    for a in adj.iter_mut() {
        a.sort_by_key(|&(g, _)| g);
    }
    if boundary > 0 {
        warnings.push(format!("{boundary} boundary edges (open mesh)"));
    }
    if nonmanifold > 0 {
        warnings.push(format!("{nonmanifold} non-manifold edge incidences"));
    }
    adj
}

// ---------------- agglomerative merging ----------------

#[derive(PartialEq)]
struct HeapEntry {
    cost: f64,
    a: usize,
    b: usize,
    ver_a: u64,
    ver_b: u64,
}
impl Eq for HeapEntry {}
impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // min-heap by (cost, a, b) via reversed ordering
        other
            .cost
            .partial_cmp(&self.cost)
            .unwrap_or(Ordering::Equal)
            .then(other.a.cmp(&self.a))
            .then(other.b.cmp(&self.b))
    }
}

pub fn segment(mesh: &Mesh, params: &Params) -> Result<Segmentation, String> {
    let nf = mesh.face_count();
    if nf == 0 {
        return Err("mesh has no faces".into());
    }
    if params.target_parts == 0 {
        return Err("target_parts must be >= 1".into());
    }
    let mut warnings = Vec::new();
    let adj = build_adjacency(mesh, &mut warnings);
    let sdf = compute_sdf(mesh, &adj);
    let log_sdf: Vec<f64> = sdf.iter().map(|v| v.max(1e-12).ln()).collect();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in &log_sdf {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    let log_range = (hi - lo).max(1e-9);

    // region state
    let mut region_of: Vec<usize> = (0..nf).collect();
    let mut alive: Vec<bool> = vec![true; nf];
    let mut version: Vec<u64> = vec![0; nf];
    let mut size: Vec<usize> = vec![1; nf];
    let mut sum_log: Vec<f64> = log_sdf.clone();
    // boundary edges between regions: (ra, rb) -> Vec<(bend, concave)>
    let mut boundary: BTreeMap<(usize, usize), Vec<(f64, bool)>> = BTreeMap::new();
    for (f, adj_f) in adj.iter().enumerate() {
        for &(g, info) in adj_f {
            if f < g {
                boundary
                    .entry((f, g))
                    .or_default()
                    .push((info.bend, info.concave));
            }
        }
    }
    let pair_cost = |boundary: &BTreeMap<(usize, usize), Vec<(f64, bool)>>,
                     sum_log: &[f64],
                     size: &[usize],
                     a: usize,
                     b: usize|
     -> Option<f64> {
        let edges = boundary.get(&(a.min(b), a.max(b)))?;
        let mean_bend: f64 = edges
            .iter()
            .map(|&(bend, concave)| bend * if concave { 1.0 } else { 0.3 })
            .sum::<f64>()
            / edges.len() as f64;
        let dlog =
            ((sum_log[a] / size[a] as f64) - (sum_log[b] / size[b] as f64)).abs() / log_range;
        Some(params.sdf_weight * dlog + params.concavity_weight * mean_bend)
    };

    let mut heap = BinaryHeap::new();
    for &(a, b) in boundary.keys() {
        if let Some(c) = pair_cost(&boundary, &sum_log, &size, a, b) {
            heap.push(HeapEntry {
                cost: c,
                a,
                b,
                ver_a: version[a],
                ver_b: version[b],
            });
        }
    }
    let mut count = nf;
    while count > params.target_parts {
        let Some(entry) = heap.pop() else { break };
        let (a, b) = (entry.a, entry.b);
        if !alive[a] || !alive[b] || version[a] != entry.ver_a || version[b] != entry.ver_b {
            continue;
        }
        if !boundary.contains_key(&(a.min(b), a.max(b))) {
            continue;
        }
        // merge b into a
        boundary.remove(&(a.min(b), a.max(b)));
        alive[b] = false;
        version[a] += 1;
        size[a] += size[b];
        sum_log[a] += sum_log[b];
        count -= 1;
        for region in region_of.iter_mut() {
            if *region == b {
                *region = a;
            }
        }
        // rewire b's boundary edges onto a
        let keys: Vec<(usize, usize)> = boundary
            .keys()
            .filter(|&&(x, y)| x == b || y == b)
            .cloned()
            .collect();
        let mut neighbours: BTreeSet<usize> = BTreeSet::new();
        for key in keys {
            let edges = boundary.remove(&key).unwrap();
            let other = if key.0 == b { key.1 } else { key.0 };
            if other == a {
                continue; // now internal
            }
            let nk = (a.min(other), a.max(other));
            boundary.entry(nk).or_default().extend(edges);
            neighbours.insert(other);
        }
        neighbours.insert(a);
        // push fresh costs for a against all its neighbours
        let keys: Vec<(usize, usize)> = boundary
            .keys()
            .filter(|&&(x, y)| x == a || y == a)
            .cloned()
            .collect();
        for (x, y) in keys {
            if let Some(c) = pair_cost(&boundary, &sum_log, &size, x, y) {
                heap.push(HeapEntry {
                    cost: c,
                    a: x,
                    b: y,
                    ver_a: version[x],
                    ver_b: version[y],
                });
            }
        }
    }

    // Component fallback: if edge-adjacency merging stalled above
    // the target (disjoint shells — the fused-AI-mesh case, where
    // parts interpenetrate without sharing edges), merge whole
    // remaining regions by nearest centroid, costed by distance
    // plus the same log-SDF term. Deterministic: pairs are scanned
    // in region-id order and the strict minimum wins.
    if count > params.target_parts {
        warnings.push(format!(
            "edge-adjacency stalled at {count} regions; component fallback engaged"
        ));
        let centroids: Vec<[f64; 3]> = (0..nf).map(|f| mesh.face_centroid(f)).collect();
        while count > params.target_parts {
            // region centroids (mean of face centroids)
            let mut csum: HashMap<usize, ([f64; 3], usize)> = HashMap::new();
            for (f, &r) in region_of.iter().enumerate() {
                let e = csum.entry(r).or_insert(([0.0; 3], 0));
                e.0[0] += centroids[f][0];
                e.0[1] += centroids[f][1];
                e.0[2] += centroids[f][2];
                e.1 += 1;
            }
            let mut regions: Vec<usize> = csum.keys().cloned().collect();
            regions.sort();
            let diag = mesh.diag().max(1e-12);
            let mut best: Option<(f64, usize, usize)> = None;
            for i in 0..regions.len() {
                for j in (i + 1)..regions.len() {
                    let (a, b) = (regions[i], regions[j]);
                    let (ca, na) = &csum[&a];
                    let (cb, nb) = &csum[&b];
                    let pa = [ca[0] / *na as f64, ca[1] / *na as f64, ca[2] / *na as f64];
                    let pb = [cb[0] / *nb as f64, cb[1] / *nb as f64, cb[2] / *nb as f64];
                    let d = len(sub(pa, pb)) / diag;
                    let dlog = ((sum_log[a] / size[a] as f64) - (sum_log[b] / size[b] as f64))
                        .abs()
                        / log_range;
                    let cost = d + params.sdf_weight * dlog;
                    if best.is_none_or(|(bc, _, _)| cost < bc) {
                        best = Some((cost, a, b));
                    }
                }
            }
            let Some((_, a, b)) = best else { break };
            alive[b] = false;
            version[a] += 1;
            size[a] += size[b];
            sum_log[a] += sum_log[b];
            count -= 1;
            for region in region_of.iter_mut() {
                if *region == b {
                    *region = a;
                }
            }
            // drop boundary rows touching b (a and b were not
            // edge-adjacent by construction of this phase; rows to
            // third regions are stale but harmless: pair_cost is
            // only consulted for alive regions in absorption, which
            // re-derives neighbours from this map — so rewire them)
            let keys: Vec<(usize, usize)> = boundary
                .keys()
                .filter(|&&(x, y)| x == b || y == b)
                .cloned()
                .collect();
            for key in keys {
                let edges = boundary.remove(&key).unwrap();
                let other = if key.0 == b { key.1 } else { key.0 };
                if other == a {
                    continue;
                }
                boundary
                    .entry((a.min(other), a.max(other)))
                    .or_default()
                    .extend(edges);
            }
        }
    }

    // absorb undersized parts into their cheapest neighbour
    loop {
        if count <= 1 {
            break;
        }
        // smallest alive region below the floor, lowest id first
        let mut cand: Option<usize> = None;
        for r in 0..nf {
            if alive[r] && size[r] < params.min_part_faces
                && cand.is_none_or(|c| size[r] < size[c]) {
                    cand = Some(r);
                }
        }
        let Some(r) = cand else { break };
        // cheapest neighbour
        let mut best: Option<(f64, usize)> = None;
        for &(x, y) in boundary.keys() {
            let other = if x == r {
                Some(y)
            } else if y == r {
                Some(x)
            } else {
                None
            };
            if let Some(o) = other {
                if let Some(c) = pair_cost(&boundary, &sum_log, &size, r, o) {
                    if best.is_none_or(|(bc, _)| c < bc) {
                        best = Some((c, o));
                    }
                }
            }
        }
        let Some((_, o)) = best else { break };
        // merge r into o (reuse boundary rewiring by hand)
        boundary.remove(&(r.min(o), r.max(o)));
        alive[r] = false;
        version[o] += 1;
        size[o] += size[r];
        sum_log[o] += sum_log[r];
        count -= 1;
        for region in region_of.iter_mut() {
            if *region == r {
                *region = o;
            }
        }
        let keys: Vec<(usize, usize)> = boundary
            .keys()
            .filter(|&&(x, y)| x == r || y == r)
            .cloned()
            .collect();
        for key in keys {
            let edges = boundary.remove(&key).unwrap();
            let other = if key.0 == r { key.1 } else { key.0 };
            if other == o {
                continue;
            }
            boundary
                .entry((o.min(other), o.max(other)))
                .or_default()
                .extend(edges);
        }
    }

    // canonical renumbering: by smallest face index in each part
    let mut first_face: BTreeMap<usize, usize> = BTreeMap::new();
    for (f, &r) in region_of.iter().enumerate() {
        first_face.entry(r).or_insert(f);
    }
    let mut order: Vec<usize> = first_face.keys().cloned().collect();
    order.sort_by_key(|&r| first_face[&r]);
    let mut remap: HashMap<usize, u32> = HashMap::new();
    for (i, r) in order.iter().enumerate() {
        remap.insert(*r, i as u32);
    }
    let face_parts: Vec<u32> = region_of.iter().map(|r| remap[r]).collect();
    let part_count = order.len();
    let mut mean_sdf = vec![0.0f64; part_count];
    let mut counts = vec![0usize; part_count];
    for (f, &p) in face_parts.iter().enumerate() {
        mean_sdf[p as usize] += sdf[f];
        counts[p as usize] += 1;
    }
    for p in 0..part_count {
        if counts[p] > 0 {
            mean_sdf[p] /= counts[p] as f64;
        }
    }
    Ok(Segmentation {
        face_parts,
        part_count,
        mean_sdf,
        face_sdf: sdf,
        warnings,
    })
}
