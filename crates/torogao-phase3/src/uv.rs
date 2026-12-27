//! UV operations (SPEC §6, Step 3): seam marking as
//! document data, deterministic unwrap (two flattening
//! candidates per chart under one stated comparator),
//! deterministic skyline pack, and the bounded UV
//! repair set.
//!
//! Determinism (SPEC §3.3): charts are discovered in
//! ascending face order and processed in that order;
//! the LSCM candidate solves its normal equations by
//! conjugate gradient at a FIXED iteration count
//! recorded in the command (no convergence-threshold
//! or wall-clock termination); the hinge candidate
//! unfolds over a breadth-first dual spanning tree;
//! pack places charts by skyline in chart-index order
//! under one common scale. No hash-map iteration
//! influences any output.

use crate::doc::{MeshDoc, MeshRefusal, edge_faces, is_edge};

/// `mesh.uv.seam_mark` payload: the edges to mark.
/// Each edge is a vertex pair, in either order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SeamMark {
    pub edges: Vec<[u32; 2]>,
}

/// `mesh.uv.seam_clear` payload: the edges to clear,
/// or `all` for the whole seam list.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct SeamClear {
    #[serde(default)]
    pub edges: Vec<[u32; 2]>,
    #[serde(default)]
    pub all: bool,
}

/// `mesh.uv.unwrap` payload: the LSCM candidate's
/// fixed conjugate-gradient iteration count.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Unwrap {
    #[serde(default = "default_unwrap_iterations")]
    pub iterations: u32,
}

fn default_unwrap_iterations() -> u32 {
    // 1,000: the head's pole charts need ~800 CG
    // iterations to converge (measured: 400 leaves
    // hundreds of overlaps, 800 is clean — Step 3
    // account).
    1000
}

impl Default for Unwrap {
    fn default() -> Self {
        Unwrap {
            iterations: default_unwrap_iterations(),
        }
    }
}

/// `mesh.uv.pack` payload: the margin (a fraction of
/// the unit square, inset on every side) and the
/// target atlas resolution the packing is recorded
/// against (density is measured at this resolution by
/// the gate; the packing itself is resolution-free).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pack {
    #[serde(default = "default_pack_margin")]
    pub margin: f32,
    #[serde(default = "default_pack_resolution")]
    pub resolution: u32,
}

fn default_pack_margin() -> f32 {
    0.01
}

/// `mesh.uv.pack_regions` payload (Owner ruling
/// 2026-12-26, gate (c)): the pack settings plus one
/// region id per face. Face count and identity are
/// invariant under seam splits, so the assignment
/// stays valid across a feedback run.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PackRegions {
    #[serde(default = "default_pack_margin")]
    pub margin: f32,
    #[serde(default = "default_pack_resolution")]
    pub resolution: u32,
    pub face_regions: Vec<usize>,
}

fn default_pack_resolution() -> u32 {
    2048
}

/// `mesh.uv.repair` payload: the defect classes to
/// fix, by name (`flipped`, `overlaps`,
/// `out_of_range`), and the named overlap groups —
/// sets of face indices whose mutual overlaps are
/// excused from the census.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct UvRepair {
    #[serde(default)]
    pub fixes: Vec<String>,
    #[serde(default)]
    pub overlap_groups: Vec<Vec<u32>>,
}

/// What `repair` fixed, per class.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RepairReport {
    pub flipped: usize,
    pub overlaps: usize,
    pub out_of_range: usize,
}

// ----------------------------------------------------------------
// Seams.

fn normalise(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

fn check_seam_pair(doc: &MeshDoc, a: u32, b: u32) -> Result<(), MeshRefusal> {
    let n = doc.positions.len() as u32;
    if a == b {
        return Err(MeshRefusal::new(
            "SeamSelfEdge",
            format!("seam edge ({a}, {b}) joins a vertex to itself"),
        ));
    }
    if a >= n || b >= n {
        return Err(MeshRefusal::new(
            "SeamIndexOutOfRange",
            format!("seam edge ({a}, {b}) is outside the vertex count {n}"),
        ));
    }
    Ok(())
}

/// `mesh.uv.seam_mark`: validate the recorded edges
/// (each must be an edge of the mesh, not already
/// marked, not repeated in the payload) and return
/// the new seam list in normal form.
pub fn seam_mark(doc: &MeshDoc, payload: &SeamMark) -> Result<Vec<[u32; 2]>, MeshRefusal> {
    if payload.edges.is_empty() {
        return Err(MeshRefusal::new(
            "EmptySeamList",
            "seam_mark records at least one edge".to_string(),
        ));
    }
    let (_, vertex_faces) = doc.adjacency();
    let mut out: Vec<[u32; 2]> = doc.seams.clone();
    for &[a, b] in &payload.edges {
        check_seam_pair(doc, a, b)?;
        if !is_edge(doc, &vertex_faces, a, b) {
            return Err(MeshRefusal::new(
                "SeamNotAnEdge",
                format!("seam edge ({a}, {b}) is not an edge of the mesh"),
            ));
        }
        let key = normalise(a, b);
        if out.contains(&key) {
            return Err(MeshRefusal::new(
                "SeamDuplicate",
                format!("seam edge ({}, {}) is already marked", key[0], key[1]),
            ));
        }
        out.push(key);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// `mesh.uv.seam_clear`: remove the recorded edges
/// (edges that are not marked are ignored — clearing
/// is idempotent), or every seam when `all` is set.
pub fn seam_clear(doc: &MeshDoc, payload: &SeamClear) -> Result<Vec<[u32; 2]>, MeshRefusal> {
    if payload.all {
        return Ok(Vec::new());
    }
    if payload.edges.is_empty() {
        return Err(MeshRefusal::new(
            "EmptySeamList",
            "seam_clear records at least one edge, or all".to_string(),
        ));
    }
    let mut remove: Vec<[u32; 2]> = Vec::with_capacity(payload.edges.len());
    for &[a, b] in &payload.edges {
        check_seam_pair(doc, a, b)?;
        remove.push(normalise(a, b));
    }
    Ok(doc
        .seams
        .iter()
        .copied()
        .filter(|s| !remove.contains(s))
        .collect())
}

// ----------------------------------------------------------------
// Charts.

/// Face groups connected across NON-seam edges (the
/// unwrap charts): faces are discovered in ascending
/// order, neighbours visited in ascending order, and
/// each chart's faces are returned sorted.
pub fn seam_charts(doc: &MeshDoc) -> Vec<Vec<u32>> {
    let seam_set: std::collections::BTreeSet<(u32, u32)> =
        doc.seams.iter().map(|s| (s[0], s[1])).collect();
    let census = edge_faces(doc);
    let mut dual: Vec<Vec<u32>> = vec![Vec::new(); doc.faces.len()];
    for ((a, b), faces) in &census {
        if seam_set.contains(&(*a, *b)) {
            continue;
        }
        for &f in faces {
            for &g in faces {
                if f != g {
                    dual[f as usize].push(g);
                }
            }
        }
    }
    for list in dual.iter_mut() {
        list.sort_unstable();
        list.dedup();
    }
    let mut seen = vec![false; doc.faces.len()];
    let mut charts: Vec<Vec<u32>> = Vec::new();
    for start in 0..doc.faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut chart = vec![start as u32];
        let mut queue = vec![start as u32];
        while let Some(f) = queue.pop() {
            for &g in &dual[f as usize] {
                if !seen[g as usize] {
                    seen[g as usize] = true;
                    chart.push(g);
                    queue.push(g);
                }
            }
        }
        chart.sort_unstable();
        charts.push(chart);
    }
    charts
}

/// Face groups connected through shared VERTICES (the
/// pack charts): after unwrap these are exactly the
/// unwrap charts, since splitting made them
/// vertex-disjoint.
pub fn vertex_charts(doc: &MeshDoc) -> Vec<Vec<u32>> {
    let (_, vertex_faces) = doc.adjacency();
    let mut dual: Vec<Vec<u32>> = vec![Vec::new(); doc.faces.len()];
    for faces in &vertex_faces {
        for &f in faces {
            for &g in faces {
                if f != g {
                    dual[f as usize].push(g);
                }
            }
        }
    }
    for list in dual.iter_mut() {
        list.sort_unstable();
        list.dedup();
    }
    let mut seen = vec![false; doc.faces.len()];
    let mut charts: Vec<Vec<u32>> = Vec::new();
    for start in 0..doc.faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut chart = vec![start as u32];
        let mut queue = vec![start as u32];
        while let Some(f) = queue.pop() {
            for &g in &dual[f as usize] {
                if !seen[g as usize] {
                    seen[g as usize] = true;
                    chart.push(g);
                    queue.push(g);
                }
            }
        }
        chart.sort_unstable();
        charts.push(chart);
    }
    charts
}

// ----------------------------------------------------------------
// UV geometry: signed areas, distortion, overlaps.

/// A face's signed UV area (fan triangles, recorded
/// order).
pub fn face_uv_signed_area(doc: &MeshDoc, face: &[u32]) -> f32 {
    let p0 = doc.uv[face[0] as usize];
    let mut area = 0.0f32;
    for k in 1..face.len() - 1 {
        let pa = doc.uv[face[k] as usize];
        let pb = doc.uv[face[k + 1] as usize];
        area += 0.5
            * ((pa[0] - p0[0]) * (pb[1] - p0[1]) - (pb[0] - p0[0]) * (pa[1] - p0[1]));
    }
    area
}

fn tri_signed_area(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
}

/// Fan triangles of a face in UV space.
fn uv_tris(doc: &MeshDoc, face: &[u32]) -> Vec<([f32; 2], [f32; 2], [f32; 2])> {
    let p0 = doc.uv[face[0] as usize];
    (1..face.len() - 1)
        .map(|k| {
            (
                p0,
                doc.uv[face[k] as usize],
                doc.uv[face[k + 1] as usize],
            )
        })
        .collect()
}

/// The intersection area of two UV triangles
/// (Sutherland–Hodgman clip of the first against the
/// second's half-planes, then the polygon area).
/// Zero when they merely touch or are disjoint.
pub fn tri_overlap_area(
    a: ([f32; 2], [f32; 2], [f32; 2]),
    b: ([f32; 2], [f32; 2], [f32; 2]),
) -> f32 {
    // Work in f64 for the clip; inputs are f32 UVs.
    let p64 = |p: [f32; 2]| [p[0] as f64, p[1] as f64];
    let subject = [p64(a.0), p64(a.1), p64(a.2)];
    let clip = [p64(b.0), p64(b.1), p64(b.2)];
    // Orient the clip polygon counter-clockwise.
    let signed = (clip[1][0] - clip[0][0]) * (clip[2][1] - clip[0][1])
        - (clip[2][0] - clip[0][0]) * (clip[1][1] - clip[0][1]);
    if signed == 0.0 {
        return 0.0;
    }
    let orient = if signed > 0.0 { 1.0 } else { -1.0 };
    let mut poly: Vec<[f64; 2]> = subject.to_vec();
    for e in 0..3 {
        if poly.is_empty() {
            break;
        }
        let cp0 = clip[e];
        let cp1 = clip[(e + 1) % 3];
        let edge = [cp1[0] - cp0[0], cp1[1] - cp0[1]];
        let inside = |p: [f64; 2]| -> f64 {
            orient * (edge[0] * (p[1] - cp0[1]) - edge[1] * (p[0] - cp0[0]))
        };
        let mut next: Vec<[f64; 2]> = Vec::new();
        for i in 0..poly.len() {
            let cur = poly[i];
            let prev = poly[(i + poly.len() - 1) % poly.len()];
            let (dc, dp) = (inside(cur), inside(prev));
            if dc >= 0.0 {
                if dp < 0.0 {
                    let t = dp / (dp - dc);
                    next.push([
                        prev[0] + (cur[0] - prev[0]) * t,
                        prev[1] + (cur[1] - prev[1]) * t,
                    ]);
                }
                next.push(cur);
            } else if dp >= 0.0 {
                let t = dp / (dp - dc);
                next.push([
                    prev[0] + (cur[0] - prev[0]) * t,
                    prev[1] + (cur[1] - prev[1]) * t,
                ]);
            }
        }
        poly = next;
    }
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area = 0.0f64;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        area += p[0] * q[1] - q[0] * p[1];
    }
    (0.5 * area).abs() as f32
}

/// Two faces' UV overlap area (sum over fan triangle
/// pairs).
pub fn faces_uv_overlap(doc: &MeshDoc, fa: &[u32], fb: &[u32]) -> f32 {
    let mut total = 0.0f32;
    for ta in uv_tris(doc, fa) {
        for tb in uv_tris(doc, fb) {
            total += tri_overlap_area(ta, tb);
        }
    }
    total
}

/// The chart-quality comparator triple of SPEC §6's
/// unwrap, measured over one chart's flattened UVs:
/// (flipped faces, overlapping face pairs, mean
/// density-normalised |log2| area distortion).
/// Compared lexicographically — fewer flips wins,
/// then fewer overlaps, then lower distortion.
pub fn chart_quality(
    doc: &MeshDoc,
    chart_faces: &[u32],
    uv_of: &dyn Fn(u32) -> [f32; 2],
) -> (usize, usize, f32) {
    // A scratch document view over the chart with the
    // candidate UVs, for the shared census functions.
    let mut scratch = doc.clone();
    for (vi, slot) in scratch.uv.iter_mut().enumerate() {
        *slot = uv_of(vi as u32);
    }
    let mut flips = 0usize;
    let mut surf_total = 0.0f32;
    let mut uv_total = 0.0f32;
    let mut per_face: Vec<(f32, f32)> = Vec::with_capacity(chart_faces.len());
    for &fi in chart_faces {
        let face = &doc.faces[fi as usize];
        let surf = crate::doc::face_area(doc, face);
        let signed = face_uv_signed_area(&scratch, face);
        if surf > 0.0 && signed <= 0.0 {
            flips += 1;
        }
        surf_total += surf;
        uv_total += signed.abs();
        per_face.push((surf, signed.abs()));
    }
    let density = if surf_total > 0.0 {
        uv_total / surf_total
    } else {
        0.0
    };
    let mut distortion = 0.0f32;
    let mut counted = 0usize;
    for (surf, uv_area) in &per_face {
        if *surf > 0.0 && density > 0.0 {
            let ratio = (uv_area / surf) / density;
            if ratio > 0.0 {
                distortion += ratio.log2().abs();
                counted += 1;
            }
        }
    }
    let mean_distortion = if counted > 0 {
        distortion / counted as f32
    } else {
        0.0
    };
    let mut overlaps = 0usize;
    for i in 0..chart_faces.len() {
        for j in (i + 1)..chart_faces.len() {
            let fa = &doc.faces[chart_faces[i] as usize];
            let fb = &doc.faces[chart_faces[j] as usize];
            if faces_uv_overlap(&scratch, fa, fb) > 1e-12 {
                overlaps += 1;
            }
        }
    }
    (flips, overlaps, mean_distortion)
}

// ----------------------------------------------------------------
// Flattening candidates.

/// Place one vertex from its distances to two placed
/// anchors: the two circle intersections, choosing
/// the one farther from `avoid` (the already-placed
/// neighbour face's reference point). Degenerate
/// configurations clamp deterministically.
fn place_from_distances(
    a: [f32; 2],
    b: [f32; 2],
    da: f32,
    db: f32,
    avoid: [f32; 2],
) -> [f32; 2] {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let d = (dx * dx + dy * dy).sqrt();
    if d == 0.0 {
        return a;
    }
    let along = (da * da - db * db + d * d) / (2.0 * d);
    let h = (da * da - along * along).max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let base = [a[0] + along * ux, a[1] + along * uy];
    let c1 = [base[0] - h * uy, base[1] + h * ux];
    let c2 = [base[0] + h * uy, base[1] - h * ux];
    let d1 = (c1[0] - avoid[0]).powi(2) + (c1[1] - avoid[1]).powi(2);
    let d2 = (c2[0] - avoid[0]).powi(2) + (c2[1] - avoid[1]).powi(2);
    if d1 >= d2 { c1 } else { c2 }
}

/// Candidate A: hinge unfolding. The chart's faces
/// are laid flat one by one over a breadth-first dual
/// spanning tree: a face's vertices are placed by
/// their 3D distances to the shared edge's endpoints,
/// on the side away from the face we crossed from, so
/// edge lengths are preserved exactly and the only
/// distortion is the tear at non-tree edges (a shared
/// vertex keeps its first placement). The first face
/// is placed with its first edge on the +X axis and
/// its remaining vertices at positive Y.
pub fn hinge_flatten(doc: &MeshDoc, chart: &[u32]) -> Vec<(u32, [f32; 2])> {
    let dist3 = |a: u32, b: u32| crate::doc::dist(doc.positions[a as usize], doc.positions[b as usize]);
    let mut placed: std::collections::HashMap<u32, [f32; 2]> = std::collections::HashMap::new();
    // Dual adjacency within the chart: face -> (other
    // face, shared edge endpoints).
    let in_chart: std::collections::BTreeSet<u32> = chart.iter().copied().collect();
    let mut dual: Vec<Vec<(u32, u32, u32)>> = vec![Vec::new(); doc.faces.len()];
    for ((a, b), faces) in edge_faces(doc) {
        let inside: Vec<u32> = faces
            .iter()
            .copied()
            .filter(|f| in_chart.contains(f))
            .collect();
        for &f in &inside {
            for &g in &inside {
                if f != g {
                    dual[f as usize].push((g, a, b));
                }
            }
        }
    }
    // Place the first face.
    let first = chart[0];
    let face0 = &doc.faces[first as usize];
    let (v0, v1) = (face0[0], face0[1]);
    placed.insert(v0, [0.0, 0.0]);
    placed.insert(v1, [dist3(v0, v1), 0.0]);
    for &w in &face0[2..] {
        // The seed face opens toward +Y by
        // construction: x from the distance pair, y
        // the positive root.
        let d0 = dist3(v0, w);
        let d1 = dist3(v1, w);
        let base = dist3(v0, v1);
        let x = if base > 0.0 {
            (d0 * d0 - d1 * d1 + base * base) / (2.0 * base)
        } else {
            0.0
        };
        let y = (d0 * d0 - x * x).max(0.0).sqrt();
        placed.insert(w, [x, y]);
    }
    // Breadth-first walk over the dual tree (a head
    // index into the queue, so faces are visited in
    // discovery order).
    let mut seen: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    seen.insert(first);
    let mut queue: Vec<u32> = vec![first];
    let mut head = 0usize;
    while head < queue.len() {
        let f = queue[head];
        head += 1;
        // The placed face's centroid: the side new
        // faces must unfold AWAY from.
        let fface = &doc.faces[f as usize];
        let mut centroid = [0.0f32; 2];
        let mut counted = 0usize;
        for &v in fface {
            if let Some(p) = placed.get(&v) {
                centroid[0] += p[0];
                centroid[1] += p[1];
                counted += 1;
            }
        }
        if counted > 0 {
            centroid = [
                centroid[0] / counted as f32,
                centroid[1] / counted as f32,
            ];
        }
        let mut neighbours = dual[f as usize].clone();
        neighbours.sort_unstable();
        neighbours.dedup();
        for (g, a, b) in neighbours {
            if seen.contains(&g) {
                continue;
            }
            seen.insert(g);
            queue.push(g);
            let (Some(&pa), Some(&pb)) = (placed.get(&a), placed.get(&b)) else {
                continue;
            };
            let gface = &doc.faces[g as usize];
            for &w in gface {
                if placed.contains_key(&w) {
                    continue;
                }
                let p = place_from_distances(pa, pb, dist3(a, w), dist3(b, w), centroid);
                placed.insert(w, p);
            }
        }
    }
    let mut out: Vec<(u32, [f32; 2])> = placed.into_iter().collect();
    out.sort_unstable_by_key(|(v, _)| *v);
    out
}

/// Candidate B: LSCM (least-squares conformal) over
/// the chart's fan triangles, in the per-triangle
/// local-frame formulation: minimise the
/// Cauchy–Riemann residuals by conjugate gradient on
/// the normal equations at a FIXED iteration count,
/// in f64, triplets applied in recorded order. Two
/// vertices are pinned — the chart's
/// Euclidean-diameter pair (straight-line 3D
/// distance, ties to the lowest index) — at (0, 0)
/// and (their 3D distance, 0). Returns
/// None when the chart carries a degenerate triangle
/// or the solve goes non-finite; the comparator then
/// judges the hinge candidate alone.
pub fn lscm_flatten(
    doc: &MeshDoc,
    chart: &[u32],
    iterations: u32,
) -> Option<Vec<(u32, [f32; 2])>> {
    // Chart vertices, ascending; local index by
    // binary search (no hash iteration anywhere).
    let mut verts: Vec<u32> = Vec::new();
    for &fi in chart {
        for &v in &doc.faces[fi as usize] {
            verts.push(v);
        }
    }
    verts.sort_unstable();
    verts.dedup();
    let n = verts.len();
    if n < 3 {
        return None;
    }
    let local = |v: u32| verts.binary_search(&v).ok();
    // Fan triangles in local indices.
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for &fi in chart {
        let face = &doc.faces[fi as usize];
        for k in 1..face.len() - 1 {
            tris.push([
                local(face[0])?,
                local(face[k])?,
                local(face[k + 1])?,
            ]);
        }
    }
    // Per-triangle local frames and triplet rows.
    // Unknowns: [u_0..u_{n-1}, v_0..v_{n-1}].
    let mut rows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(tris.len() * 2);
    for tri in &tris {
        let p = [
            doc.positions[verts[tri[0]] as usize],
            doc.positions[verts[tri[1]] as usize],
            doc.positions[verts[tri[2]] as usize],
        ];
        let e1raw = [
            p[1][0] - p[0][0],
            p[1][1] - p[0][1],
            p[1][2] - p[0][2],
        ];
        let len1 = (e1raw[0] * e1raw[0] + e1raw[1] * e1raw[1] + e1raw[2] * e1raw[2]).sqrt();
        if len1 == 0.0 {
            return None;
        }
        let e1 = [e1raw[0] / len1, e1raw[1] / len1, e1raw[2] / len1];
        let cr = crate::doc::cross(e1raw, [
            p[2][0] - p[0][0],
            p[2][1] - p[0][1],
            p[2][2] - p[0][2],
        ]);
        let clen = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
        if clen == 0.0 {
            return None;
        }
        let nrm = [cr[0] / clen, cr[1] / clen, cr[2] / clen];
        let e2 = crate::doc::cross(nrm, e1);
        let d = [
            p[2][0] - p[0][0],
            p[2][1] - p[0][1],
            p[2][2] - p[0][2],
        ];
        // Local 2D coords: v0 = (0,0), v1 = (len1, 0),
        // v2 = (d . e1, d . e2). Double area = len1 *
        // (d . e2) > 0 by construction.
        let xs = [0.0f64, len1 as f64, (d[0] * e1[0] + d[1] * e1[1] + d[2] * e1[2]) as f64];
        let ys = [0.0f64, 0.0f64, (d[0] * e2[0] + d[1] * e2[1] + d[2] * e2[2]) as f64];
        let a2 = xs[1] * ys[2] - xs[2] * ys[1];
        if a2 <= 0.0 {
            return None;
        }
        let s = 1.0 / a2.sqrt();
        // Row a: (du/dx - dv/dy); row b: (du/dy + dv/dx)
        // with the gradient coefficient formulas.
        let mut row_a: Vec<(usize, f64)> = Vec::with_capacity(6);
        let mut row_b: Vec<(usize, f64)> = Vec::with_capacity(6);
        for i in 0..3 {
            let ip = (i + 1) % 3;
            let iq = (i + 2) % 3;
            let cy = (ys[ip] - ys[iq]) * s;
            let cx = (xs[iq] - xs[ip]) * s;
            row_a.push((tri[i], cy));
            row_a.push((n + tri[i], -cx));
            row_b.push((tri[i], cx));
            row_b.push((n + tri[i], cy));
        }
        rows.push(row_a);
        rows.push(row_b);
    }
    // Pin pair: the chart's Euclidean diameter —
    // farthest by straight-line 3D distance from the
    // lowest local vertex, then farthest from that
    // (ties to the lowest index). (The earlier
    // hop-diameter rule converged to a folded
    // solution on the head's middle band: 1,645
    // overlapping pairs, distortion frozen from 400
    // to 2,000 CG iterations — a converged fold,
    // cured by pinning the geometric diameter. The
    // Step 3 account carries the numbers.)
    let farthest_euclid = |from: usize| -> usize {
        let p = doc.positions[verts[from] as usize];
        let mut best = from;
        let mut best_d = -1.0f32;
        for i in 0..n {
            let d = crate::doc::dist(p, doc.positions[verts[i] as usize]);
            if d > best_d {
                best_d = d;
                best = i;
            }
        }
        best
    };
    let end_a = farthest_euclid(0);
    let pin_a = farthest_euclid(end_a);
    let pin_b = farthest_euclid(pin_a);
    if pin_a == pin_b {
        return None;
    }
    let pin_dist = crate::doc::dist(
        doc.positions[verts[pin_a] as usize],
        doc.positions[verts[pin_b] as usize],
    ) as f64;
    // Eliminate the pinned unknowns: pin_a at (0, 0),
    // pin_b at (pin_dist, 0). Free-unknown indexing:
    // all u then all v, skipping pins.
    let free_index = |var: usize| -> Option<usize> {
        let (is_v, idx) = if var < n { (false, var) } else { (true, var - n) };
        if idx == pin_a || idx == pin_b {
            return None;
        }
        let mut rank = idx - usize::from(idx > pin_a) - usize::from(idx > pin_b);
        if is_v {
            rank += n - 2;
        }
        Some(rank)
    };
    let m = 2 * (n - 2);
    let mut triplets: Vec<Vec<(usize, f64)>> = Vec::with_capacity(rows.len());
    let mut rhs = vec![0.0f64; rows.len()];
    for (ri, row) in rows.iter().enumerate() {
        let mut trow: Vec<(usize, f64)> = Vec::new();
        for &(var, coef) in row {
            let (is_v, idx) = if var < n {
                (false, var)
            } else {
                (true, var - n)
            };
            match free_index(var) {
                Some(free) => trow.push((free, coef)),
                None => {
                    let pin_value = if !is_v && idx == pin_b { pin_dist } else { 0.0 };
                    rhs[ri] -= coef * pin_value;
                }
            }
        }
        triplets.push(trow);
    }
    // Normal equations M = A^T A applied implicitly;
    // b = A^T rhs. Conjugate gradient, fixed count.
    let apply_a = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        for row in &triplets {
            let mut acc = 0.0f64;
            for &(c, coef) in row {
                acc += coef * x[c];
            }
            out.push(acc);
        }
    };
    let apply_at = |y: &[f64], out: &mut Vec<f64>| {
        out.clear();
        out.resize(m, 0.0);
        for (ri, row) in triplets.iter().enumerate() {
            for &(c, coef) in row {
                out[c] += coef * y[ri];
            }
        }
    };
    let mut bvec = vec![0.0f64; m];
    apply_at(&rhs, &mut bvec);
    let mut x = vec![0.0f64; m];
    let mut r = bvec.clone();
    let mut p = r.clone();
    let mut rs = r.iter().map(|v| v * v).sum::<f64>();
    let mut ax: Vec<f64> = Vec::new();
    let mut ap: Vec<f64> = Vec::new();
    for _ in 0..iterations {
        if rs == 0.0 {
            break;
        }
        apply_a(&p, &mut ax);
        apply_at(&ax, &mut ap);
        let pap: f64 = p.iter().zip(ap.iter()).map(|(a, b)| a * b).sum();
        if pap <= 0.0 {
            break;
        }
        let alpha = rs / pap;
        for i in 0..m {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let rs_new: f64 = r.iter().map(|v| v * v).sum();
        let beta = rs_new / rs;
        for i in 0..m {
            p[i] = r[i] + beta * p[i];
        }
        rs = rs_new;
    }
    if x.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let mut out: Vec<(u32, [f32; 2])> = Vec::with_capacity(n);
    for (li, &gv) in verts.iter().enumerate() {
        let uv = if li == pin_a {
            [0.0, 0.0]
        } else if li == pin_b {
            [pin_dist as f32, 0.0]
        } else {
            let fu = free_index(li)?;
            let fv = free_index(n + li)?;
            [x[fu] as f32, x[fv] as f32]
        };
        out.push((gv, uv));
    }
    Some(out)
}

// ----------------------------------------------------------------
// Unwrap.

/// `mesh.uv.unwrap` (SPEC §6): cut along the seams
/// and flatten each chart. Per chart, two candidates
/// (hinge unfolding, LSCM) compete under the stated
/// comparator — fewer flipped faces, then fewer
/// intra-chart overlapping pairs, then lower mean
/// density-normalised |log2| distortion. Vertices
/// split at chart boundaries: the first chart to use
/// a vertex keeps the original index space order —
/// concretely, new vertices are appended chart by
/// chart (chart order), each chart's vertices in
/// ascending original order, so a vertex shared by
/// two charts exists once per chart. Faces are
/// emitted grouped by chart in chart order. The seam
/// list is consumed by the cut (the new document's
/// seams are empty).
pub fn unwrap(doc: &MeshDoc, payload: &Unwrap) -> Result<MeshDoc, MeshRefusal> {
    if payload.iterations == 0 || payload.iterations > 100_000 {
        return Err(MeshRefusal::new(
            "InvalidIterations",
            format!(
                "unwrap iterations {} is outside 1..=100000",
                payload.iterations
            ),
        ));
    }
    if doc.seams.is_empty() {
        let has_boundary = edge_faces(doc).values().any(|f| f.len() == 1);
        if !has_boundary {
            return Err(MeshRefusal::new(
                "UnwrapNoSeams",
                "a closed mesh with no seams cannot be cut for unwrapping; mark seams first"
                    .to_string(),
            ));
        }
    }
    let charts = seam_charts(doc);
    let mut out = MeshDoc {
        format: doc.format.clone(),
        name: doc.name.clone(),
        level: doc.level,
        positions: Vec::new(),
        faces: Vec::new(),
        uv: Vec::new(),
        uv_atlas: Vec::new(),
        mask: Vec::new(),
        weights: Vec::new(),
        seams: Vec::new(),
        donors: Vec::new(),
    };
    for chart in &charts {
        let hinge = hinge_flatten(doc, chart);
        let hinge_map: std::collections::HashMap<u32, [f32; 2]> =
            hinge.iter().copied().collect();
        let mut chosen = hinge;
        if let Some(lscm) = lscm_flatten(doc, chart, payload.iterations) {
            let lscm_map: std::collections::HashMap<u32, [f32; 2]> =
                lscm.iter().copied().collect();
            let q_hinge = chart_quality(doc, chart, &|v| {
                hinge_map.get(&v).copied().unwrap_or(doc.uv[v as usize])
            });
            let q_lscm = chart_quality(doc, chart, &|v| {
                lscm_map.get(&v).copied().unwrap_or(doc.uv[v as usize])
            });
            if (q_lscm.0, q_lscm.1, q_lscm.2) < (q_hinge.0, q_hinge.1, q_hinge.2) {
                chosen = lscm;
            }
        }
        let mut chosen_map: std::collections::HashMap<u32, [f32; 2]> =
            chosen.iter().copied().collect();
        // Chart vertices ascending; append in that
        // order.
        let mut chart_verts: Vec<u32> = Vec::new();
        for &fi in chart {
            for &v in &doc.faces[fi as usize] {
                chart_verts.push(v);
            }
        }
        chart_verts.sort_unstable();
        chart_verts.dedup();
        // World-scale restoration (gap item 9
        // follow-on — the collapsed-chart cure, this
        // tree's own form). The comparator above is
        // invariant under a uniform rescale of the
        // chart: flips and overlapping pairs are
        // scale-free and the distortion term is
        // density-normalised. The LSCM candidate's
        // scale, though, is set by its pin pair alone:
        // the Euclidean-diameter pair is intrinsically
        // short on folded and seam-duplicated charts
        // (a cut tube's diameter pair spans the ring,
        // not the circumference), so an LSCM win can
        // leave a chart well off world scale — the
        // planted tube leaves at q = 0.69 beside a
        // grid at q = 1 — and the pack's common scale
        // prices the difference into the density
        // legs. Restore world scale per chart,
        // whatever candidate won: rescale the chosen
        // map about its centroid by sqrt(world / uv)
        // so the chart leaves at q = 1. A winner at
        // zero UV area over real world area falls
        // back to the hinge candidate (rigid,
        // world-scale by construction).
        {
            let map_area = |m: &std::collections::HashMap<u32, [f32; 2]>| -> f32 {
                let mut a = 0.0f32;
                for &fi in chart {
                    let f = &doc.faces[fi as usize];
                    let at = |v: u32| m.get(&v).copied().unwrap_or(doc.uv[v as usize]);
                    for k in 1..f.len() - 1 {
                        a += tri_signed_area(at(f[0]), at(f[k]), at(f[k + 1])).abs();
                    }
                }
                a
            };
            let sw: f32 = chart
                .iter()
                .map(|&fi| crate::doc::face_area(doc, &doc.faces[fi as usize]))
                .sum();
            let mut su = map_area(&chosen_map);
            if sw > 0.0 && su <= 0.0 {
                chosen_map = hinge_map.clone();
                su = map_area(&chosen_map);
            }
            if sw > 0.0 && su > 0.0 {
                let sc = (sw / su).sqrt();
                if (sc - 1.0).abs() > 1e-6 {
                    let mut cen = [0.0f32; 2];
                    for &v in &chart_verts {
                        let p = chosen_map[&v];
                        cen[0] += p[0] / chart_verts.len() as f32;
                        cen[1] += p[1] / chart_verts.len() as f32;
                    }
                    for p in chosen_map.values_mut() {
                        *p = [cen[0] + (p[0] - cen[0]) * sc, cen[1] + (p[1] - cen[1]) * sc];
                    }
                }
            }
        }
        let base = out.positions.len() as u32;
        let mut remap: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        for (k, &v) in chart_verts.iter().enumerate() {
            remap.insert(v, base + k as u32);
            out.positions.push(doc.positions[v as usize]);
            out.uv.push(
                chosen_map
                    .get(&v)
                    .copied()
                    .unwrap_or(doc.uv[v as usize]),
            );
            out.mask.push(doc.mask[v as usize]);
            out.weights.push(doc.weights[v as usize].clone());
            if !doc.donors.is_empty() {
                // The chart vertex IS source vertex v
                // (a split copy carrying v's weights),
                // so it keeps v's donor.
                out.donors.push(doc.donors[v as usize]);
            }
        }
        for &fi in chart {
            let face = &doc.faces[fi as usize];
            out.faces
                .push(face.iter().map(|&v| remap[&v]).collect());
        }
    }
    out.validate()?;
    Ok(out)
}

// ----------------------------------------------------------------
// Pack.

/// Per-chart rotated layouts for the charts in
/// `charts` (face-index lists, in the caller's order).
struct ChartLayout {
    verts: Vec<u32>,
    rotated: Vec<[f64; 2]>,
    min: [f64; 2],
    size: [f64; 2],
    place: [f64; 2],
    swap: bool,
}

fn chart_layouts(doc: &MeshDoc, charts: &[Vec<u32>]) -> Vec<ChartLayout> {
    let mut layouts: Vec<ChartLayout> = Vec::new();
    for chart in charts {
        let mut verts: Vec<u32> = Vec::new();
        for &fi in chart {
            for &v in &doc.faces[fi as usize] {
                verts.push(v);
            }
        }
        verts.sort_unstable();
        verts.dedup();
        let mut centroid = [0.0f64; 2];
        for &v in &verts {
            centroid[0] += doc.uv[v as usize][0] as f64;
            centroid[1] += doc.uv[v as usize][1] as f64;
        }
        centroid = [
            centroid[0] / verts.len() as f64,
            centroid[1] / verts.len() as f64,
        ];
        let (mut cxx, mut cxy, mut cyy) = (0.0f64, 0.0f64, 0.0f64);
        for &v in &verts {
            let dx = doc.uv[v as usize][0] as f64 - centroid[0];
            let dy = doc.uv[v as usize][1] as f64 - centroid[1];
            cxx += dx * dx;
            cxy += dx * dy;
            cyy += dy * dy;
        }
        let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
        let (cos_t, sin_t) = (theta.cos(), theta.sin());
        let mut rotated: Vec<[f64; 2]> = verts
            .iter()
            .map(|&v| {
                let dx = doc.uv[v as usize][0] as f64 - centroid[0];
                let dy = doc.uv[v as usize][1] as f64 - centroid[1];
                [
                    centroid[0] + dx * cos_t + dy * sin_t,
                    centroid[1] - dx * sin_t + dy * cos_t,
                ]
            })
            .collect();
        // Deterministic orientation: the chart's
        // lowest vertex must not sit right of the
        // centroid; if it does, rotate 180 degrees.
        if let Some(first) = rotated.first() {
            if first[0] > centroid[0] {
                for p in rotated.iter_mut() {
                    p[0] = 2.0 * centroid[0] - p[0];
                    p[1] = 2.0 * centroid[1] - p[1];
                }
            }
        }
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in &rotated {
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            max[0] = max[0].max(p[0]);
            max[1] = max[1].max(p[1]);
        }
        layouts.push(ChartLayout {
            size: [max[0] - min[0], max[1] - min[1]],
            min,
            rotated,
            verts,
            place: [0.0, 0.0],
            swap: false,
        });
    }
    layouts
}

/// Maximal-rectangles placement in a strip of the
/// given width at scale 1: charts in
/// descending-area order (chart index breaks
/// ties), each at the best-area-fit free rectangle
/// (the smallest free rectangle that fits; ties to
/// the earliest free rectangle; the plain
/// orientation is tried before the 90-degree
/// swap), free rectangles split right/top and
/// pruned when contained. Returns each chart's
/// placement and swap flag in chart order, and the
/// strip's total height. A chart that fits no free
/// rectangle stacks above the current height (the
/// strip is taller than any real layout by
/// construction, so this is a guard, not a path).
fn maxrects_place(
    sizes: &[[f64; 2]],
    strip: f64,
) -> (Vec<([f64; 2], bool)>, f64) {
    let height_bound: f64 = sizes.iter().map(|s| s[1]).sum::<f64>() + strip;
    let mut free: Vec<[f64; 4]> = vec![[0.0, 0.0, strip, height_bound]];
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| {
        (sizes[b][0] * sizes[b][1])
            .partial_cmp(&(sizes[a][0] * sizes[a][1]))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    let mut placed: Vec<([f64; 2], bool)> =
        vec![([0.0, 0.0], false); sizes.len()];
    let mut total_height = 0.0f64;
    for &ci in &order {
        let (w, h) = (sizes[ci][0], sizes[ci][1]);
        // (free area, free index, swap)
        let mut best: Option<(f64, usize, bool)> = None;
        for (fi, f) in free.iter().enumerate() {
            let area = f[2] * f[3];
            if w <= f[2] && h <= f[3] {
                let cand = (area, fi, false);
                if best.map(|b| cand < b).unwrap_or(true) {
                    best = Some(cand);
                }
            }
            if h <= f[2] && w <= f[3] {
                let cand = (area, fi, true);
                if best.map(|b| cand < b).unwrap_or(true) {
                    best = Some(cand);
                }
            }
        }
        let (px, py, swap) = match best {
            Some((_, fi, swap)) => {
                let f = free.remove(fi);
                let (pw, ph) = if swap { (h, w) } else { (w, h) };
                let right = [f[0] + pw, f[1], f[2] - pw, ph];
                let top = [f[0], f[1] + ph, f[2], f[3] - ph];
                for r in [right, top] {
                    if r[2] > 0.0 && r[3] > 0.0 {
                        free.push(r);
                    }
                }
                // Prune free rectangles contained
                // in another (identical rectangles
                // keep the earliest).
                let mut keep: Vec<[f64; 4]> = Vec::with_capacity(free.len());
                for (i, a) in free.iter().enumerate() {
                    let contained = free.iter().enumerate().any(|(j, b)| {
                        i != j
                            && a[0] >= b[0]
                            && a[1] >= b[1]
                            && a[0] + a[2] <= b[0] + b[2]
                            && a[1] + a[3] <= b[1] + b[3]
                            && (a != b || j < i)
                    });
                    if !contained {
                        keep.push(*a);
                    }
                }
                free = keep;
                (f[0], f[1], swap)
            }
            None => (0.0, total_height, false),
        };
        let ph = if swap { w } else { h };
        total_height = total_height.max(py + ph);
        placed[ci] = ([px, py], swap);
    }
    (placed, total_height)
}

/// Place one atlas's layouts: candidate strip widths
/// (multiples of the widest chart, fixed list); the
/// winner maximises the common scale — equivalently,
/// minimises max(strip width, total height). Ties
/// keep the earliest candidate. (The earlier skyline
/// packer tiled the head's 48 charts at 0.68
/// efficiency; maximal-rectangles with the swap
/// option is the stronger deterministic packer.
/// Step 3 account.) Sets each layout's place/swap
/// and returns the common scale (capped at 1).
fn place_layouts(layouts: &mut [ChartLayout], width: f64) -> f64 {
    let sizes: Vec<[f64; 2]> = layouts.iter().map(|l| l.size).collect();
    let max_chart_width = sizes.iter().map(|s| s[0]).fold(0.0f64, f64::max);
    let mut best: Option<(f64, Vec<([f64; 2], bool)>)> = None; // (scale, placements)
    if max_chart_width > 0.0 {
        for mult in [1.0f64, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0] {
            let strip = max_chart_width * mult;
            let (placed, total_height) = maxrects_place(&sizes, strip);
            let scale = width / strip.max(total_height);
            if best.as_ref().map(|(s, _)| scale > *s).unwrap_or(true) {
                best = Some((scale, placed));
            }
        }
    }
    let (scale, placed) = match best {
        Some((s, p)) => (s.min(1.0), p),
        None => (
            1.0,
            sizes.iter().map(|_| ([0.0, 0.0], false)).collect(),
        ),
    };
    for (layout, (place, swap)) in layouts.iter_mut().zip(placed.iter()) {
        layout.place = *place;
        layout.swap = *swap;
    }
    scale
}

/// Write one atlas's layouts into `out` at the
/// common scale; when `stamp` is given, every placed
/// vertex also takes that atlas index (out.uv_atlas
/// must already be sized by the caller).
fn write_layouts(out: &mut MeshDoc, layouts: &[ChartLayout], margin: f64, scale: f64, stamp: Option<u32>) {
    for layout in layouts {
        // A swapped chart is written through a true
        // 90-degree rotation, (x, y) -> (-y, x) — a
        // coordinate EXCHANGE would be a reflection
        // and would flip every face in the chart (the
        // first swap implementation did exactly that:
        // 80 flipped faces on the head gate, cured
        // here. Step 3 account.)
        let eff_min = if layout.swap {
            [-(layout.min[1] + layout.size[1]), layout.min[0]]
        } else {
            layout.min
        };
        for (k, &v) in layout.verts.iter().enumerate() {
            let r = layout.rotated[k];
            let eff = if layout.swap { [-r[1], r[0]] } else { r };
            out.uv[v as usize] = [
                (margin + scale * (layout.place[0] + (eff[0] - eff_min[0]))) as f32,
                (margin + scale * (layout.place[1] + (eff[1] - eff_min[1]))) as f32,
            ];
            if let Some(a) = stamp {
                if (v as usize) < out.uv_atlas.len() {
                    out.uv_atlas[v as usize] = a;
                }
            }
        }
    }
}

fn validate_pack(margin: f32, resolution: u32) -> Result<(), MeshRefusal> {
    if !margin.is_finite() || !(0.0..0.5).contains(&margin) {
        return Err(MeshRefusal::new(
            "InvalidMargin",
            format!("pack margin {} is outside [0, 0.5)", margin),
        ));
    }
    if !(128..=16384).contains(&resolution) {
        return Err(MeshRefusal::new(
            "InvalidResolution",
            format!(
                "pack resolution {} is outside 128..=16384",
                resolution
            ),
        ));
    }
    Ok(())
}

/// `mesh.uv.pack`: charts share ONE common scale (so
/// relative texel density is preserved by
/// construction), and charts are placed by maximal
/// rectangles (descending area, best-area fit,
/// optional 90-degree swap) inside the margin-inset
/// square. The strip width is chosen from a fixed
/// candidate list (multiples of the widest chart) by
/// best fill — the candidate whose layout gives the
/// largest common scale wins, ties to the earliest
/// candidate. (A single strip at the inset width
/// column-stacks every chart wider than the strip and
/// wastes the atlas: measured occupancy 0.284 on the
/// head gate before the candidate search, Step 3
/// account.) The output carries no atlas assignment:
/// every chart lives in the one atlas.
pub fn pack(doc: &MeshDoc, payload: &Pack) -> Result<MeshDoc, MeshRefusal> {
    validate_pack(payload.margin, payload.resolution)?;
    let margin = payload.margin as f64;
    let width = 1.0 - 2.0 * margin;
    let charts = vertex_charts(doc);
    let mut layouts = chart_layouts(doc, &charts);
    let scale = place_layouts(&mut layouts, width);
    let mut out = doc.clone();
    out.uv_atlas.clear();
    write_layouts(&mut out, &layouts, margin, scale, None);
    Ok(out)
}

/// A chart's region under per-region packing: the
/// majority face region among its faces, ties to the
/// lowest region id — total and deterministic.
pub fn chart_region_of(chart: &[u32], face_regions: &[usize]) -> usize {
    let mut counts: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for &fi in chart {
        if let Some(&r) = face_regions.get(fi as usize) {
            *counts.entry(r).or_default() += 1;
        }
    }
    counts
        .iter()
        .max_by_key(|&(_, &n)| n)
        .map(|(&r, _)| r)
        .unwrap_or(0)
}

/// `mesh.uv.pack_regions` (Owner ruling 2026-12-26,
/// gate (c)): home each region's charts to that
/// region's own square atlas — the form the SPEC
/// SS8(c) budgets were derived from (one 2048^2
/// atlas per region). Charts are grouped by majority
/// face region (region ids ascending take atlas
/// indices 0, 1, 2, ...); each group is placed with
/// its own common scale into its own margin-inset
/// square, and every placed vertex is stamped with
/// its atlas in `uv_atlas`. With a single region
/// present this is exactly `pack` (same layouts, same
/// placement, no atlas key written).
pub fn pack_regions(doc: &MeshDoc, payload: &PackRegions) -> Result<MeshDoc, MeshRefusal> {
    validate_pack(payload.margin, payload.resolution)?;
    if payload.face_regions.len() != doc.faces.len() {
        return Err(MeshRefusal::new(
            "InvalidFaceRegions",
            format!(
                "pack_regions handed {} region ids for {} faces",
                payload.face_regions.len(),
                doc.faces.len()
            ),
        ));
    }
    let charts = vertex_charts(doc);
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (ci, ch) in charts.iter().enumerate() {
        groups
            .entry(chart_region_of(ch, &payload.face_regions))
            .or_default()
            .push(ci);
    }
    if groups.len() <= 1 {
        return pack(doc, &Pack { margin: payload.margin, resolution: payload.resolution });
    }
    let margin = payload.margin as f64;
    let width = 1.0 - 2.0 * margin;
    let mut out = doc.clone();
    out.uv_atlas = vec![0; doc.positions.len()];
    for (atlas, cis) in groups.values().enumerate() {
        let sub: Vec<Vec<u32>> = cis.iter().map(|&ci| charts[ci].clone()).collect();
        let mut layouts = chart_layouts(doc, &sub);
        let scale = place_layouts(&mut layouts, width);
        write_layouts(&mut out, &layouts, margin, scale, Some(atlas as u32));
    }
    Ok(out)
}

/// `mesh.uv.pack_regions` with a multi-atlas
/// allocation (Owner ruling 2026-12-27, gate (c)):
/// a region handed more than one atlas in
/// `atlas_counts` has its charts packed across that
/// many square atlases. Layouts are dealt to atlases
/// deterministically (descending layout area, each
/// to the atlas carrying the least layout area so
/// far, ties to the lowest atlas); each atlas is
/// placed by place_layouts, and the whole region is
/// written at ONE common scale — the minimum of its
/// atlases' placement scales (placements and swaps
/// are scale-free in this tree, so the common scale
/// is exact). A region handed one atlas (or no
/// count) takes exactly the pack_regions path, and
/// when every present region does, the output is
/// pack_regions' output byte-for-byte.
pub fn pack_regions_multi(
    doc: &MeshDoc,
    payload: &PackRegions,
    atlas_counts: &std::collections::BTreeMap<usize, u32>,
) -> Result<MeshDoc, MeshRefusal> {
    validate_pack(payload.margin, payload.resolution)?;
    if payload.face_regions.len() != doc.faces.len() {
        return Err(MeshRefusal::new(
            "InvalidFaceRegions",
            format!(
                "pack_regions_multi handed {} region ids for {} faces",
                payload.face_regions.len(),
                doc.faces.len()
            ),
        ));
    }
    let charts = vertex_charts(doc);
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (ci, ch) in charts.iter().enumerate() {
        groups
            .entry(chart_region_of(ch, &payload.face_regions))
            .or_default()
            .push(ci);
    }
    if groups
        .keys()
        .all(|r| atlas_counts.get(r).copied().unwrap_or(1) <= 1)
    {
        return pack_regions(doc, payload);
    }
    let margin = payload.margin as f64;
    let width = 1.0 - 2.0 * margin;
    let mut out = doc.clone();
    out.uv_atlas = vec![0; doc.positions.len()];
    let mut base = 0u32;
    for (region, cis) in &groups {
        let sub: Vec<Vec<u32>> = cis.iter().map(|&ci| charts[ci].clone()).collect();
        let mut layouts = chart_layouts(doc, &sub);
        let want = atlas_counts.get(region).copied().unwrap_or(1).max(1);
        if want <= 1 {
            let scale = place_layouts(&mut layouts, width);
            write_layouts(&mut out, &layouts, margin, scale, Some(base));
            base += 1;
            continue;
        }
        // Deal the layouts to atlases: descending
        // layout area, each to the least-loaded atlas.
        let mut order: Vec<usize> = (0..layouts.len()).collect();
        order.sort_by(|&a, &b| {
            let (la, lb) = (&layouts[a], &layouts[b]);
            (lb.size[0] * lb.size[1])
                .partial_cmp(&(la.size[0] * la.size[1]))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        let mut bins: Vec<Vec<usize>> = vec![Vec::new(); want as usize];
        let mut loads = vec![0.0f64; want as usize];
        for li in order {
            let area = layouts[li].size[0] * layouts[li].size[1];
            let mut target = 0usize;
            for k in 1..loads.len() {
                if loads[k] < loads[target] {
                    target = k;
                }
            }
            bins[target].push(li);
            loads[target] += area;
        }
        // Place each non-empty atlas; the region is
        // written at the minimum of their scales.
        let mut slots: Vec<Option<ChartLayout>> =
            layouts.into_iter().map(Some).collect();
        let mut placed_bins: Vec<Vec<ChartLayout>> = Vec::new();
        let mut region_scale = f64::INFINITY;
        for bin in &bins {
            if bin.is_empty() {
                continue;
            }
            let mut bin_layouts: Vec<ChartLayout> = bin
                .iter()
                .map(|&li| slots[li].take().expect("layout dealt once"))
                .collect();
            let scale = place_layouts(&mut bin_layouts, width);
            region_scale = region_scale.min(scale);
            placed_bins.push(bin_layouts);
        }
        for bin_layouts in &placed_bins {
            write_layouts(&mut out, bin_layouts, margin, region_scale, Some(base));
            base += 1;
        }
    }
    Ok(out)
}
// ----------------------------------------------------------------
// Repair.

/// The UV defect census (SPEC §6): flipped faces,
/// overlapping pairs outside the named groups, and
/// out-of-range vertices.
pub fn defect_census(
    doc: &MeshDoc,
    overlap_groups: &[Vec<u32>],
) -> (Vec<u32>, Vec<(u32, u32)>, Vec<u32>) {
    let flipped: Vec<u32> = doc
        .faces
        .iter()
        .enumerate()
        .filter(|(_, f)| face_uv_signed_area(doc, f) < 0.0)
        .map(|(i, _)| i as u32)
        .collect();
    let excused = |a: u32, b: u32| {
        overlap_groups
            .iter()
            .any(|g| g.contains(&a) && g.contains(&b))
    };
    // Face UV bounding boxes for the pair pre-check.
    let bboxes: Vec<([f32; 2], [f32; 2])> = doc
        .faces
        .iter()
        .map(|f| {
            let mut min = [f32::INFINITY; 2];
            let mut max = [f32::NEG_INFINITY; 2];
            for &v in f {
                let p = doc.uv[v as usize];
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            (min, max)
        })
        .collect();
    // Face atlases (per-region packing): faces in
    // different atlases share the unit square
    // legitimately and are never an overlap pair.
    let face_atlas: Vec<u32> = doc
        .faces
        .iter()
        .map(|f| {
            f.first()
                .map(|&v| doc.uv_atlas.get(v as usize).copied().unwrap_or(0))
                .unwrap_or(0)
        })
        .collect();
    let mut overlaps: Vec<(u32, u32)> = Vec::new();
    for i in 0..doc.faces.len() {
        for j in (i + 1)..doc.faces.len() {
            if excused(i as u32, j as u32) {
                continue;
            }
            if face_atlas[i] != face_atlas[j] {
                continue;
            }
            let (amin, amax) = bboxes[i];
            let (bmin, bmax) = bboxes[j];
            if amax[0] <= bmin[0] || bmax[0] <= amin[0] || amax[1] <= bmin[1]
                || bmax[1] <= amin[1]
            {
                continue;
            }
            if faces_uv_overlap(doc, &doc.faces[i], &doc.faces[j]) > 1e-12 {
                overlaps.push((i as u32, j as u32));
            }
        }
    }
    let out_of_range: Vec<u32> = doc
        .uv
        .iter()
        .enumerate()
        .filter(|(_, p)| !(0.0..=1.0).contains(&p[0]) || !(0.0..=1.0).contains(&p[1]))
        .map(|(i, _)| i as u32)
        .collect();
    (flipped, overlaps, out_of_range)
}

/// `mesh.uv.repair` (SPEC §6): fix exactly the defect
/// classes named in the command. A defect class that
/// is present in the census but not handed refuses
/// the command; an unknown fix name refuses it too.
/// The cures, stated:
/// - flipped: the face's vertices are duplicated
///   (appended in corner order) and the copies carry
///   the face's UVs in reversed corner order, which
///   mirrors the UV polygon and flips its signed area
///   back to positive; the face's 3D winding is
///   untouched.
/// - overlaps: the later face of each pair is split
///   onto duplicated vertices and translated by the
///   first clearing shift from a fixed candidate list
///   (directions +X, +Y, −X, −Y at 0.5×, 1×, 2×, 4×
///   the face's UV bbox diagonal); if no candidate
///   clears it, the command refuses by name.
/// - out_of_range: each chart is translated rigidly
///   into the unit square when it fits; vertices of a
///   chart too large to fit are clamped per vertex.
pub fn repair(doc: &MeshDoc, payload: &UvRepair) -> Result<(MeshDoc, RepairReport), MeshRefusal> {
    const KNOWN: [&str; 3] = ["flipped", "overlaps", "out_of_range"];
    for fix in &payload.fixes {
        if !KNOWN.contains(&fix.as_str()) {
            return Err(MeshRefusal::new(
                "UnknownRepairFix",
                format!("repair fix {fix:?} is not one of {KNOWN:?}"),
            ));
        }
    }
    let handed = |name: &str| payload.fixes.iter().any(|f| f == name);
    let (flipped, overlaps, out_of_range) = defect_census(doc, &payload.overlap_groups);
    for (class, count) in [
        ("flipped", flipped.len()),
        ("overlaps", overlaps.len()),
        ("out_of_range", out_of_range.len()),
    ] {
        if count > 0 && !handed(class) {
            return Err(MeshRefusal::new(
                "UnlistedDefectClass",
                format!(
                    "the UV census finds {count} {class} defects, but the command does not hand the {class} fix"
                ),
            ));
        }
    }
    let mut out = doc.clone();
    let mut report = RepairReport::default();
    if handed("flipped") {
        for &fi in &flipped {
            let face = out.faces[fi as usize].clone();
            let len = face.len();
            let mut new_face: Vec<u32> = Vec::with_capacity(len);
            for (k, &v) in face.iter().enumerate() {
                let src_uv = out.uv[face[len - 1 - k] as usize];
                let dup = out.positions.len() as u32;
                if out.uv_atlas.len() == out.positions.len() {
                    let a = out.uv_atlas[v as usize];
                    out.uv_atlas.push(a);
                }
                out.positions.push(out.positions[v as usize]);
                out.uv.push(src_uv);
                out.mask.push(out.mask[v as usize]);
                out.weights.push(out.weights[v as usize].clone());
                new_face.push(dup);
            }
            out.faces[fi as usize] = new_face;
            report.flipped += 1;
        }
    }
    if handed("overlaps") {
        // Re-census after the flipped cure.
        let (_, pairs, _) = defect_census(&out, &payload.overlap_groups);
        for &(f, g) in &pairs {
            // Recheck: an earlier cure in this loop
            // may already have cleared the pair.
            let fa = out.faces[f as usize].clone();
            let fb = out.faces[g as usize].clone();
            if faces_uv_overlap(&out, &fa, &fb) <= 1e-12 {
                continue;
            }
            let gface = out.faces[g as usize].clone();
            // Split g onto duplicated vertices.
            let mut dup_face: Vec<u32> = Vec::with_capacity(gface.len());
            for &v in &gface {
                let dup = out.positions.len() as u32;
                if out.uv_atlas.len() == out.positions.len() {
                    let a = out.uv_atlas[v as usize];
                    out.uv_atlas.push(a);
                }
                out.positions.push(out.positions[v as usize]);
                out.uv.push(out.uv[v as usize]);
                out.mask.push(out.mask[v as usize]);
                out.weights.push(out.weights[v as usize].clone());
                dup_face.push(dup);
            }
            let mut min = [f32::INFINITY; 2];
            let mut max = [f32::NEG_INFINITY; 2];
            for &v in &dup_face {
                let p = out.uv[v as usize];
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            }
            let diag = ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2))
                .sqrt()
                .max(1e-6);
            let saved: Vec<[f32; 2]> = dup_face.iter().map(|&v| out.uv[v as usize]).collect();
            let mut placed = false;
            'search: for mag in [0.5f32, 1.0, 2.0, 4.0] {
                for dir in [[1.0f32, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
                    for (k, &v) in dup_face.iter().enumerate() {
                        out.uv[v as usize] = [
                            saved[k][0] + dir[0] * mag * diag,
                            saved[k][1] + dir[1] * mag * diag,
                        ];
                    }
                    out.faces[g as usize] = dup_face.clone();
                    let (_, now, _) = defect_census(&out, &payload.overlap_groups);
                    let clear = now.iter().all(|&(a, b)| a != g && b != g);
                    if clear {
                        placed = true;
                        break 'search;
                    }
                }
            }
            if !placed {
                // Restore g's original vertices/UVs
                // before refusing (the refusal leaves
                // the stack untouched regardless — the
                // core discards this document).
                for (k, &v) in dup_face.iter().enumerate() {
                    out.uv[v as usize] = saved[k];
                }
                return Err(MeshRefusal::new(
                    "RepairCannotFix",
                    format!(
                        "no candidate shift clears face {g}'s overlaps (first against face {f})"
                    ),
                ));
            }
            report.overlaps += 1;
        }
    }
    if handed("out_of_range") {
        let (_, _, oor) = defect_census(&out, &payload.overlap_groups);
        if !oor.is_empty() {
            report.out_of_range = oor.len();
            let charts = vertex_charts(&out);
            for chart in &charts {
                let mut verts: Vec<u32> = Vec::new();
                for &fi in chart {
                    for &v in &out.faces[fi as usize] {
                        verts.push(v);
                    }
                }
                verts.sort_unstable();
                verts.dedup();
                let mut min = [f32::INFINITY; 2];
                let mut max = [f32::NEG_INFINITY; 2];
                for &v in &verts {
                    let p = out.uv[v as usize];
                    min[0] = min[0].min(p[0]);
                    min[1] = min[1].min(p[1]);
                    max[0] = max[0].max(p[0]);
                    max[1] = max[1].max(p[1]);
                }
                let mut shift = [0.0f32; 2];
                for axis in 0..2 {
                    if min[axis] < 0.0 {
                        shift[axis] = -min[axis];
                    } else if max[axis] > 1.0 {
                        shift[axis] = 1.0 - max[axis];
                    }
                }
                for &v in &verts {
                    let p = &mut out.uv[v as usize];
                    p[0] = (p[0] + shift[0]).clamp(0.0, 1.0);
                    p[1] = (p[1] + shift[1]).clamp(0.0, 1.0);
                }
            }
        }
    }
    // Final census: a handed class must be clean; a
    // class a fix created is a cannot-fix refusal.
    let (f2, o2, r2) = defect_census(&out, &payload.overlap_groups);
    for (class, count) in [
        ("flipped", f2.len()),
        ("overlaps", o2.len()),
        ("out_of_range", r2.len()),
    ] {
        if count > 0 {
            return Err(MeshRefusal::new(
                "RepairCannotFix",
                format!("{count} {class} defects remain after the handed fixes"),
            ));
        }
    }
    out.validate()?;
    Ok((out, report))
}




// ----------------------------------------------------------------
// Seam feedback (gap item 9 follow-on, the Owner-ruled
// cure of 2026-12-26; this tree's own implementation of
// the unwrap -> seam feedback mechanism).

/// Gate (c) distortion bars (SPEC §8(c)), applied per
/// chart by the feedback census: a chart whose chosen
/// embedding breaks a bar is defective even when nothing
/// in it folds.
pub const CHART_DISTORTION_MEAN_BAR: f32 = 0.25;
pub const CHART_DISTORTION_P95_BAR: f32 = 1.0;

/// Default bound on split rounds.
pub const SEAM_FEEDBACK_MAX_ROUNDS: usize = 8;
/// Guard: charts split per round, worst first — a round
/// of splits re-prices the whole pack, so the loop takes
/// the worst offenders in bounded batches and re-reads
/// the census between batches.
pub const SEAM_FEEDBACK_MAX_SPLITS_PER_ROUND: usize = 24;

/// One chart's defect census under the document's own
/// UVs: (flipped faces, overlapping pairs, mean
/// distortion) from chart_quality, the p95 of the
/// chart's density-normalised |log2| area ratios, and
/// the set of faces touched by any defect (flipped,
/// overlapped, or beyond the p95 bar). Zero-area UV
/// faces with positive world area count as flipped
/// (chart_quality's own rule: signed <= 0).
fn chart_defect_detail(
    doc: &MeshDoc,
    chart_faces: &[u32],
) -> (usize, usize, f32, f32, Vec<u32>) {
    let (flips, overlaps, mean) = chart_quality(doc, chart_faces, &|v| doc.uv[v as usize]);
    // Density-normalised ratios for the p95 + the
    // distorted face set (chart_quality's construction).
    let mut surf_total = 0.0f32;
    let mut uv_total = 0.0f32;
    let mut per_face: Vec<(u32, f32, f32)> = Vec::with_capacity(chart_faces.len());
    for &fi in chart_faces {
        let face = &doc.faces[fi as usize];
        let surf = crate::doc::face_area(doc, face);
        let signed = face_uv_signed_area(doc, face);
        surf_total += surf;
        uv_total += signed.abs();
        per_face.push((fi, surf, signed.abs()));
    }
    let density = if surf_total > 0.0 { uv_total / surf_total } else { 0.0 };
    let mut ratios: Vec<f32> = Vec::new();
    let mut bad: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    for &(fi, surf, uv_area) in &per_face {
        if surf > 0.0 && density > 0.0 {
            let ratio = (uv_area / surf) / density;
            if ratio > 0.0 {
                let r = ratio.log2().abs();
                ratios.push(r);
                if r > CHART_DISTORTION_P95_BAR {
                    bad.insert(fi);
                }
            }
        }
        if surf > 0.0 && face_uv_signed_area(doc, &doc.faces[fi as usize]) <= 0.0 {
            bad.insert(fi);
        }
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = if ratios.is_empty() {
        0.0
    } else {
        ratios[((ratios.len() as f32 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(ratios.len() - 1)]
    };
    if bad.is_empty() && mean > CHART_DISTORTION_MEAN_BAR {
        // Defective by the mean alone: place the split
        // on the chart's single worst face.
        let mut worst: Option<(u32, f32)> = None;
        for &(fi, surf, uv_area) in &per_face {
            if surf > 0.0 && density > 0.0 {
                let ratio = (uv_area / surf) / density;
                if ratio > 0.0 {
                    let r = ratio.log2().abs();
                    if worst.map(|(_, w)| r > w).unwrap_or(true) {
                        worst = Some((fi, r));
                    }
                }
            }
        }
        if let Some((fi, _)) = worst {
            bad.insert(fi);
        }
    }
    if flips > 0 || overlaps > 0 {
        for i in 0..chart_faces.len() {
            for j in (i + 1)..chart_faces.len() {
                let fa = &doc.faces[chart_faces[i] as usize];
                let fb = &doc.faces[chart_faces[j] as usize];
                if faces_uv_overlap(doc, fa, fb) > 1e-12 {
                    bad.insert(chart_faces[i]);
                    bad.insert(chart_faces[j]);
                }
            }
        }
    }
    (flips, overlaps, mean, p95, bad.into_iter().collect())
}

/// The seam edges that split one defective chart at its
/// defect. The chart's BFS diameter endpoints A..B give
/// a layering (distance from A). The defective faces
/// span layers [lmin, lmax]; the cut is the pair of
/// layer frontiers bracketing that span, so the defect
/// band is cut out as its own chart and the rest of the
/// chart keeps its extent (a whole-chart bisection
/// re-prices the pack by more per cured leg: every
/// split grows the charts' total bounding-box area,
/// and two half-charts' boxes outgrow the parent's by
/// more than a band's does). When the span covers the
/// whole layering, the cut falls back to the single
/// frontier at the span's median layer; when no
/// frontier separates faces, to the diameter path
/// itself. Deterministic: BFS in sorted-adjacency
/// order, ties by lowest vertex index.
fn chart_split_seams(doc: &MeshDoc, chart_faces: &[u32], bad_faces: &[u32]) -> Vec<[u32; 2]> {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};
    let mut adj: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &fi in chart_faces {
        let f = &doc.faces[fi as usize];
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
        }
    }
    for ns in adj.values_mut() {
        ns.sort_unstable();
        ns.dedup();
    }
    if adj.len() < 2 {
        return Vec::new();
    }
    let bfs = |src: u32| -> (BTreeMap<u32, u32>, BTreeMap<u32, u32>) {
        let mut dist: BTreeMap<u32, u32> = BTreeMap::from([(src, 0)]);
        let mut par: BTreeMap<u32, u32> = BTreeMap::new();
        let mut q = VecDeque::from([src]);
        while let Some(v) = q.pop_front() {
            for &u in &adj[&v] {
                if dist.contains_key(&u) {
                    continue;
                }
                dist.insert(u, dist[&v] + 1);
                par.insert(u, v);
                q.push_back(u);
            }
        }
        (dist, par)
    };
    let start = *adj.keys().next().unwrap();
    let (d0, _) = bfs(start);
    let far = |d: &BTreeMap<u32, u32>| -> u32 {
        let mut best = start;
        let mut bd = 0u32;
        for (&v, &dv) in d {
            if dv > bd {
                bd = dv;
                best = v;
            }
        }
        best
    };
    let a = far(&d0);
    let (da, par) = bfs(a);
    let b = far(&da);
    if a == b {
        return Vec::new();
    }
    let dmax = da[&b];
    // Layer span of the defective faces' verts.
    let badset: BTreeSet<u32> = bad_faces.iter().copied().collect();
    let (mut lmin, mut lmax) = (u32::MAX, 0u32);
    for &fi in chart_faces {
        if !badset.contains(&fi) {
            continue;
        }
        for &v in &doc.faces[fi as usize] {
            if let Some(&dv) = da.get(&v) {
                lmin = lmin.min(dv);
                lmax = lmax.max(dv);
            }
        }
    }
    if lmin == u32::MAX {
        return Vec::new();
    }
    // Frontier at level t: chart edges whose endpoints
    // straddle t (one side <= t, the other > t).
    let frontier = |t: u32| -> Vec<[u32; 2]> {
        let mut out: Vec<[u32; 2]> = Vec::new();
        for &fi in chart_faces {
            let f = &doc.faces[fi as usize];
            for k in 0..f.len() {
                let (x, y) = (f[k], f[(k + 1) % f.len()]);
                if (da[&x] <= t) != (da[&y] <= t) {
                    out.push(normalise(x, y));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    };
    // Faces on each side of a level (by first vert).
    let side_faces = |t: u32| -> (usize, usize) {
        let (mut lo, mut hi) = (0usize, 0usize);
        for &fi in chart_faces {
            if da[&doc.faces[fi as usize][0]] <= t {
                lo += 1;
            } else {
                hi += 1;
            }
        }
        (lo, hi)
    };
    let mut cut: Vec<[u32; 2]> = Vec::new();
    if lmin > 0 {
        let (lo, hi) = side_faces(lmin - 1);
        if lo > 0 && hi > 0 {
            cut.extend(frontier(lmin - 1));
        }
    }
    if lmax < dmax {
        let (lo, hi) = side_faces(lmax);
        if lo > 0 && hi > 0 {
            cut.extend(frontier(lmax));
        }
    }
    if cut.is_empty() {
        // The defect spans the whole layering (or the
        // band frontiers separate nothing): one frontier
        // at the span's median layer.
        let m = (lmin + lmax) / 2;
        if m < dmax {
            let (lo, hi) = side_faces(m);
            if lo > 0 && hi > 0 {
                cut = frontier(m);
            }
        }
    }
    if cut.is_empty() {
        // Diameter path fallback.
        let mut path = vec![b];
        let mut cur = b;
        while cur != a {
            match par.get(&cur) {
                Some(&p) => {
                    path.push(p);
                    cur = p;
                }
                None => return Vec::new(),
            }
        }
        let mut edges: Vec<[u32; 2]> =
            path.windows(2).map(|w| normalise(w[0], w[1])).collect();
        edges.sort_unstable();
        edges.dedup();
        return edges;
    }
    cut.sort_unstable();
    cut.dedup();
    cut
}

/// The packed gate legs of an unwrapped document, read
/// the bench's own way (uv_measure's construction):
/// pack at the travelling task's settings, repair the
/// classes the post-pack census finds (the travelling
/// task's own shape), census the repaired document for
/// flipped / overlapping faces, and pool the per-chart
/// density-normalised |log2| area ratios over the
/// vertex charts. Returns (all four defect legs inside
/// their bars, occupancy, flipped faces, overlapping
/// pairs) — the bench's reading convention, used as
/// the loop's stopping signal.
/// packed_gate_legs in the per-region form: pack
/// per region, repair and census the same way, and
/// restate occupancy per region atlas (the returned
/// occupancy is the per-region mean — the loop's
/// ranking figure in this form).
fn packed_gate_legs_regions(
    doc: &MeshDoc,
    face_regions: &[usize],
) -> (bool, f32, usize, usize, Vec<(usize, f32)>) {
    let packed = match pack_regions(
        doc,
        &PackRegions { margin: 0.01, resolution: 2048, face_regions: face_regions.to_vec() },
    ) {
        Ok(p) => p,
        Err(_) => return (false, 0.0, usize::MAX, usize::MAX, Vec::new()),
    };
    let (fl0, ov0, oor0) = defect_census(&packed, &[]);
    let mut fixes: Vec<String> = Vec::new();
    if !fl0.is_empty() {
        fixes.push("flipped".to_string());
    }
    if !ov0.is_empty() {
        fixes.push("overlaps".to_string());
    }
    if !oor0.is_empty() {
        fixes.push("out_of_range".to_string());
    }
    let packed = if fixes.is_empty() {
        packed
    } else {
        match repair(&packed, &UvRepair { fixes, overlap_groups: Vec::new() }) {
            Ok((d, _)) => d,
            Err(_) => return (false, 0.0, usize::MAX, usize::MAX, Vec::new()),
        }
    };
    let (flipped, overlaps, _oor) = defect_census(&packed, &[]);
    let mut distortions: Vec<f32> = Vec::new();
    let mut region_uv: std::collections::BTreeMap<usize, f32> =
        std::collections::BTreeMap::new();
    // Region ids in atlas order (atlas = rank of the
    // region id among the chart-majority regions).
    let charts0 = vertex_charts(doc);
    let mut region_ids: Vec<usize> = charts0
        .iter()
        .map(|ch| chart_region_of(ch, face_regions))
        .collect();
    region_ids.sort_unstable();
    region_ids.dedup();
    for chart in &vertex_charts(&packed) {
        let (mut surf, mut uv_area) = (0.0f32, 0.0f32);
        let mut per_face: Vec<(f32, f32)> = Vec::with_capacity(chart.len());
        for &fi in chart {
            let face = &packed.faces[fi as usize];
            let fs = crate::doc::face_area(&packed, face);
            let fu = face_uv_signed_area(&packed, face).abs();
            surf += fs;
            uv_area += fu;
            per_face.push((fs, fu));
        }
        let atlas = chart
            .first()
            .and_then(|&fi| packed.faces[fi as usize].first())
            .map(|&v| packed.uv_atlas.get(v as usize).copied().unwrap_or(0))
            .unwrap_or(0);
        let region = region_ids.get(atlas as usize).copied().unwrap_or(atlas as usize);
        *region_uv.entry(region).or_default() += uv_area;
        let chart_ratio = if surf > 0.0 { uv_area / surf } else { 0.0 };
        if chart_ratio > 0.0 {
            for (fs, fu) in &per_face {
                if *fs > 0.0 {
                    let ratio = (fu / fs) / chart_ratio;
                    if ratio > 0.0 {
                        distortions.push(ratio.log2().abs());
                    }
                }
            }
        }
    }
    distortions.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mean = if distortions.is_empty() {
        0.0
    } else {
        distortions.iter().sum::<f32>() / distortions.len() as f32
    };
    let p95 = if distortions.is_empty() {
        0.0
    } else {
        let idx = ((0.95 * distortions.len() as f32).ceil() as usize)
            .saturating_sub(1)
            .min(distortions.len() - 1);
        distortions[idx]
    };
    let pass = flipped.is_empty() && overlaps.is_empty()
        && mean <= CHART_DISTORTION_MEAN_BAR && p95 <= CHART_DISTORTION_P95_BAR;
    let occupancy_by_region: Vec<(usize, f32)> =
        region_uv.iter().map(|(&r, &a)| (r, a)).collect();
    let occupancy = if occupancy_by_region.is_empty() {
        0.0
    } else {
        occupancy_by_region.iter().map(|&(_, a)| a).sum::<f32>()
            / occupancy_by_region.len() as f32
    };
    (pass, occupancy, flipped.len(), overlaps.len(), occupancy_by_region)
}

fn packed_gate_legs(doc: &MeshDoc) -> (bool, f32, usize, usize) {
    let packed = match pack(doc, &Pack { margin: 0.01, resolution: 2048 }) {
        Ok(p) => p,
        Err(_) => return (false, 0.0, usize::MAX, usize::MAX),
    };
    // Read the legs the way the travelling task reads
    // them: the post-pack census hands repair exactly
    // the defect classes it finds, and the legs are
    // read after repair. A repair refusal reads as
    // legs failing.
    let (fl0, ov0, oor0) = defect_census(&packed, &[]);
    let mut fixes: Vec<String> = Vec::new();
    if !fl0.is_empty() {
        fixes.push("flipped".to_string());
    }
    if !ov0.is_empty() {
        fixes.push("overlaps".to_string());
    }
    if !oor0.is_empty() {
        fixes.push("out_of_range".to_string());
    }
    let packed = if fixes.is_empty() {
        packed
    } else {
        match repair(&packed, &UvRepair { fixes, overlap_groups: Vec::new() }) {
            Ok((d, _)) => d,
            Err(_) => return (false, 0.0, usize::MAX, usize::MAX),
        }
    };
    let (flipped, overlaps, _oor) = defect_census(&packed, &[]);
    let mut distortions: Vec<f32> = Vec::new();
    let mut uv_total = 0.0f32;
    for chart in &vertex_charts(&packed) {
        let (mut surf, mut uv_area) = (0.0f32, 0.0f32);
        let mut per_face: Vec<(f32, f32)> = Vec::with_capacity(chart.len());
        for &fi in chart {
            let face = &packed.faces[fi as usize];
            let fs = crate::doc::face_area(&packed, face);
            let fu = face_uv_signed_area(&packed, face).abs();
            surf += fs;
            uv_area += fu;
            per_face.push((fs, fu));
        }
        uv_total += uv_area;
        let chart_ratio = if surf > 0.0 { uv_area / surf } else { 0.0 };
        if chart_ratio > 0.0 {
            for (fs, fu) in &per_face {
                if *fs > 0.0 {
                    let ratio = (fu / fs) / chart_ratio;
                    if ratio > 0.0 {
                        distortions.push(ratio.log2().abs());
                    }
                }
            }
        }
    }
    distortions.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mean = if distortions.is_empty() {
        0.0
    } else {
        distortions.iter().sum::<f32>() / distortions.len() as f32
    };
    let p95 = if distortions.is_empty() {
        0.0
    } else {
        distortions[((0.95 * distortions.len() as f32).ceil() as usize)
            .saturating_sub(1)
            .min(distortions.len() - 1)]
    };
    let pass = flipped.is_empty() && overlaps.is_empty()
        && mean <= CHART_DISTORTION_MEAN_BAR && p95 <= CHART_DISTORTION_P95_BAR;
    (pass, uv_total, flipped.len(), overlaps.len())
}

/// Outcome of a seam-feedback unwrap run.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeamFeedbackReport {
    /// Unwrap passes run (split rounds + 1).
    pub rounds: usize,
    /// Charts split over the whole run.
    pub splits: usize,
    pub charts_before: usize,
    pub charts_after: usize,
    /// Charts still defective after the final unwrap
    /// (split triggers only: folds, overlaps, distortion
    /// bars).
    pub defective_charts: usize,
    /// Charts breaking a distortion bar after the final
    /// unwrap (a subset of defective_charts).
    pub distorted_charts: usize,
    pub flipped: usize,
    pub overlaps: usize,
    /// The final round's packed gate legs (packed_gate_legs):
    /// all four defect legs inside their bars.
    pub legs_pass: bool,
    /// The final round's packed occupancy (post-pack,
    /// pre-repair reading). In the per-region form
    /// (unwrap_seam_feedback_regions) this is the mean
    /// of `occupancy_by_region`; in the single-atlas
    /// form the plain packed sum.
    pub occupancy: f32,
    /// Per-region packed occupancy of the final round
    /// (region id, occupied fraction of that region's
    /// own atlas), region-id order. A single region-0
    /// entry in the single-atlas form.
    pub occupancy_by_region: Vec<(usize, f32)>,
    /// The round whose document the loop returned
    /// (1-based unwrap count). Equals rounds unless the
    /// bound ran out with the legs still failing, in
    /// which case the loop returns its best measured
    /// state instead (see unwrap_seam_feedback).
    pub returned_round: usize,
    /// Per-round census after each unwrap.
    pub rounds_detail: Vec<SeamFeedbackRound>,
}

/// One round of the feedback loop, as measured after
/// that round's unwrap: the chart census of the
/// unwrapped document, and the packed occupancy
/// (post-repair reading, the travelling task's
/// convention).
#[derive(Debug, Clone, PartialEq)]
pub struct SeamFeedbackRound {
    pub charts: usize,
    pub flipped: usize,
    pub overlaps: usize,
    pub distorted_charts: usize,
    pub occupancy: f32,
}

/// Unwrap with seam feedback: unwrap; census each chart
/// for flipped / overlapping faces and for gate-bar
/// distortion; read the packed gate legs; while any
/// defect leg fails and the round bound allows, split
/// the worst defective charts along new seams bracketing
/// their defects (chart_split_seams) and re-unwrap. The
/// loop stops at the first round whose packed legs all
/// pass — the gate's legs are global, and curing every
/// chart past the point where they pass keeps costing
/// pack occupancy for no leg. The input document's seams
/// seed the first unwrap as usual; feedback seams are
/// marked on the unwrapped document between rounds (its
/// seam list is empty by construction). Deterministic:
/// fixed round bound, index-order censuses, worst-first
/// batch order with index ties, no convergence tests.
/// Charts of one face cannot be split, and a chart whose
/// split yields no seam stays defective — both are
/// reported in the returned census, never silently
/// dropped. If the bound runs out with the legs still
/// failing, the loop returns the best state it measured
/// rather than the last one: among rounds whose packed
/// census was fold-free (no flipped faces, no overlaps),
/// the highest-occupancy round's document, with
/// returned_round naming it; if no round was fold-free,
/// the final round. The ranking is stated here and is
/// part of the mechanism, not a per-fixture choice.
pub fn unwrap_seam_feedback(
    doc: &MeshDoc,
    payload: &Unwrap,
    max_rounds: usize,
) -> Result<(MeshDoc, SeamFeedbackReport), MeshRefusal> {
    unwrap_seam_feedback_impl(doc, payload, max_rounds, None)
}

/// unwrap_seam_feedback with per-region packing
/// (Owner ruling 2026-12-26): when `face_regions` is
/// given (one region id per face — face count and
/// identity are invariant under seam splits, so the
/// assignment stays valid across rounds), each
/// round's packed legs are read on a per-region pack
/// (charts homed to their majority region's own
/// atlas, splits re-pack per region) and the
/// occupancy the loop ranks fold-free rounds by is
/// the mean of the per-region occupancies, stated on
/// the report beside the per-region figures. Without
/// it, the loop is exactly the single-atlas form.
pub fn unwrap_seam_feedback_regions(
    doc: &MeshDoc,
    payload: &Unwrap,
    max_rounds: usize,
    face_regions: &[usize],
) -> Result<(MeshDoc, SeamFeedbackReport), MeshRefusal> {
    unwrap_seam_feedback_impl(doc, payload, max_rounds, Some(face_regions))
}

fn unwrap_seam_feedback_impl(
    doc: &MeshDoc,
    payload: &Unwrap,
    max_rounds: usize,
    face_regions: Option<&[usize]>,
) -> Result<(MeshDoc, SeamFeedbackReport), MeshRefusal> {
    let mut cur = doc.clone();
    let mut splits = 0usize;
    let mut charts_before = 0usize;
    let mut split_rounds = 0usize;
    let mut rounds_detail: Vec<SeamFeedbackRound> = Vec::new();
    let mut best_fold_free: Option<(f32, MeshDoc, SeamFeedbackReport)> = None;
    loop {
        let out = unwrap(&cur, payload)?;
        let charts = seam_charts(&out);
        if split_rounds == 0 {
            charts_before = charts.len();
        }
        let mut report = SeamFeedbackReport {
            rounds: split_rounds + 1,
            splits,
            charts_before,
            charts_after: charts.len(),
            returned_round: split_rounds + 1,
            ..Default::default()
        };
        let mut defective: Vec<(&Vec<u32>, Vec<u32>, f32)> = Vec::new();
        for ch in &charts {
            let (fl, ov, mean, p95, bad) = chart_defect_detail(&out, ch);
            let distorted = mean > CHART_DISTORTION_MEAN_BAR || p95 > CHART_DISTORTION_P95_BAR;
            if fl > 0 || ov > 0 || distorted {
                report.defective_charts += 1;
                if distorted {
                    report.distorted_charts += 1;
                }
                report.flipped += fl;
                report.overlaps += ov;
                defective.push((ch, bad, p95));
            }
        }
        let (legs_pass, occupancy, p_flips, p_overlaps, occupancy_by_region) =
            match face_regions {
                Some(fr) => packed_gate_legs_regions(&out, fr),
                None => {
                    let (a, b, c, d) = packed_gate_legs(&out);
                    (a, b, c, d, vec![(0, b)])
                }
            };
        report.legs_pass = legs_pass;
        report.occupancy = occupancy;
        report.occupancy_by_region = occupancy_by_region;
        rounds_detail.push(SeamFeedbackRound {
            charts: report.charts_after,
            flipped: report.flipped,
            overlaps: report.overlaps,
            distorted_charts: report.distorted_charts,
            occupancy,
        });
        report.rounds_detail = rounds_detail.clone();
        if p_flips == 0 && p_overlaps == 0 {
            let better = match &best_fold_free {
                None => true,
                Some((occ, _, _)) => occupancy > *occ,
            };
            if better {
                best_fold_free = Some((occupancy, out.clone(), report.clone()));
            }
        }
        if legs_pass || defective.is_empty() {
            return Ok((out, report));
        }
        if split_rounds >= max_rounds {
            // Bound out with the legs still failing:
            // return the best fold-free state measured,
            // if one exists.
            if let Some((_, best_doc, mut best_report)) = best_fold_free
                && best_report.returned_round != report.rounds {
                    best_report.rounds = report.rounds;
                    best_report.rounds_detail = rounds_detail.clone();
                    return Ok((best_doc, best_report));
                }
            return Ok((out, report));
        }
        // Worst first: fold/overlap faces touched, then
        // p95 distortion, then chart index.
        let mut order: Vec<usize> = (0..defective.len()).collect();
        order.sort_by(|&x, &y| {
            defective[y]
                .1
                .len()
                .cmp(&defective[x].1.len())
                .then(
                    defective[y]
                        .2
                        .partial_cmp(&defective[x].2)
                        .unwrap(),
                )
                .then(defective[x].0[0].cmp(&defective[y].0[0]))
        });
        let mut seams: Vec<[u32; 2]> = Vec::new();
        let mut split_now = 0usize;
        for &di in order.iter().take(SEAM_FEEDBACK_MAX_SPLITS_PER_ROUND) {
            let (ch, bad, _) = &defective[di];
            if ch.len() < 2 {
                continue;
            }
            let edges = chart_split_seams(&out, ch, bad);
            if !edges.is_empty() {
                seams.extend(edges);
                split_now += 1;
            }
        }
        if split_now == 0 {
            return Ok((out, report));
        }
        let mut next = out.clone();
        next.seams = seam_mark(&out, &SeamMark { edges: seams })?;
        splits += split_now;
        split_rounds += 1;
        cur = next;
    }
}
