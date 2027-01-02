//! Exact-interpolating Loop subdivision for the 19-point sway surface mesh.
//!
//! Precomputes fixed linear evaluation matrices mapping the 19 FEM readout points to smooth
//! subdivided surfaces at levels `0..=3` (26, 104, 416, or 1,664 triangles per side) while
//! interpolating all 19 FEM keypoints with sub-nanometre precision.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// Number of FEM control points (`T1..B3`).
pub const CONTROL_POINTS: usize = 19;
/// Maximum supported interpolating Loop subdivision level (`3` = 1,664 triangles per side).
pub const MAX_SUBDIVISION: u32 = 3;

/// 26 outward-oriented 2-manifold triangles covering all 19 surface points
/// (`T1..T2`, `U1..U5`, `M1..M5`, `N1..N5`, `B2..B3`).
pub const BASE_TRIANGLES: [[usize; 3]; 26] = [
    // Top row (T1=0, T2=1) -> Upper row (U1=2..U5=6)
    [0, 2, 3],
    [0, 3, 1],
    [1, 3, 4],
    [1, 4, 5],
    [1, 5, 6],
    // Upper row -> Mid row (M1=7..M5=11)
    [2, 7, 8],
    [2, 8, 3],
    [3, 8, 9],
    [3, 9, 4],
    [4, 9, 10],
    [4, 10, 5],
    [5, 10, 11],
    [5, 11, 6],
    // Mid row -> Nipple row (N1=12..N5=16)
    [7, 12, 13],
    [7, 13, 8],
    [8, 13, 14],
    [8, 14, 9],
    [9, 14, 15],
    [9, 15, 10],
    [10, 15, 16],
    [10, 16, 11],
    // Nipple row -> Bottom row (B2=17, B3=18)
    [12, 17, 13],
    [13, 17, 18],
    [13, 18, 14],
    [14, 18, 15],
    [15, 18, 16],
];

/// Precomputed linear subdivision stencil for one refinement level.
pub struct SubdividedMesh {
    /// Interpolating Loop weights (`verts × 19`) whose surface passes through all 19 FEM points.
    pub pos_weights: Vec<[f64; CONTROL_POINTS]>,
    /// Nonnegative convex Loop weights (`verts × 19`) for monotone scalar displacement interpolation.
    pub disp_weights: Vec<[f64; CONTROL_POINTS]>,
    /// Outward-oriented triangle vertex indices.
    pub triangles: Vec<[usize; 3]>,
    /// Deduplicated undirected edges for fast wireframe rendering.
    pub unique_edges: Vec<(usize, usize)>,
    /// Original 44 base-mesh edges tracked through subdivision for smooth contour ribs.
    pub iso_polylines: Vec<Vec<usize>>,
}

impl SubdividedMesh {
    /// Evaluates smooth 3D positions and scalar displacements (mm) into caller-owned buffers.
    pub fn evaluate_into(
        &self,
        control_pos: &[[f64; 3]; CONTROL_POINTS],
        control_disp_mm: &[f64; CONTROL_POINTS],
        positions: &mut Vec<[f64; 3]>,
        displacements: &mut Vec<f64>,
    ) {
        positions.clear();
        displacements.clear();
        positions.reserve(self.pos_weights.len());
        displacements.reserve(self.pos_weights.len());
        for (pw, dw) in self.pos_weights.iter().zip(&self.disp_weights) {
            let mut p = [0.0; 3];
            let mut d = 0.0;
            for k in 0..CONTROL_POINTS {
                let w = pw[k];
                p[0] += w * control_pos[k][0];
                p[1] += w * control_pos[k][1];
                p[2] += w * control_pos[k][2];
                d += dw[k] * control_disp_mm[k];
            }
            positions.push(p);
            displacements.push(d);
        }
    }
}

/// Returns the cached precomputed [`SubdividedMesh`] for `level` (clamped to `0..=MAX_SUBDIVISION`).
pub fn mesh_for_level(level: u32) -> &'static SubdividedMesh {
    static CACHE: OnceLock<[SubdividedMesh; 4]> = OnceLock::new();
    let table = CACHE.get_or_init(build_all_levels);
    &table[(level.min(MAX_SUBDIVISION)) as usize]
}

fn edge_key(u: usize, v: usize) -> (usize, usize) {
    if u < v { (u, v) } else { (v, u) }
}

fn collect_unique_edges(triangles: &[[usize; 3]]) -> Vec<(usize, usize)> {
    let mut set = BTreeSet::new();
    for &[a, b, c] in triangles {
        set.insert(edge_key(a, b));
        set.insert(edge_key(b, c));
        set.insert(edge_key(c, a));
    }
    set.into_iter().collect()
}

fn collect_base_edges() -> Vec<Vec<usize>> {
    collect_unique_edges(&BASE_TRIANGLES)
        .into_iter()
        .map(|(u, v)| vec![u, v])
        .collect()
}

fn build_all_levels() -> [SubdividedMesh; 4] {
    let mut w_acc = vec![[0.0; CONTROL_POINTS]; CONTROL_POINTS];
    for (i, row) in w_acc.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    let mut triangles = BASE_TRIANGLES.to_vec();
    let mut iso_polylines = collect_base_edges();

    let level0 = SubdividedMesh {
        pos_weights: w_acc.clone(),
        disp_weights: w_acc.clone(),
        unique_edges: collect_unique_edges(&triangles),
        triangles: triangles.clone(),
        iso_polylines: iso_polylines.clone(),
    };

    let mut built = Vec::with_capacity(4);
    built.push(level0);

    for _ in 1..=MAX_SUBDIVISION {
        let (next_w, next_tris, next_iso) = loop_subdivide_step(&w_acc, &triangles, &iso_polylines);
        w_acc = next_w;
        triangles = next_tris;
        iso_polylines = next_iso;

        let pos_weights = build_interpolating_weights(&w_acc);
        built.push(SubdividedMesh {
            pos_weights,
            disp_weights: w_acc.clone(),
            unique_edges: collect_unique_edges(&triangles),
            triangles: triangles.clone(),
            iso_polylines: iso_polylines.clone(),
        });
    }

    let mut iter = built.into_iter();
    std::array::from_fn(|_| {
        iter.next()
            .expect("SubdividedMesh table always has exactly 4 levels")
    })
}

/// One refinement step's output: (weights, triangles, iso polylines).
type SubdivStep = (Vec<[f64; CONTROL_POINTS]>, Vec<[usize; 3]>, Vec<Vec<usize>>);

fn loop_subdivide_step(
    prev_weights: &[[f64; CONTROL_POINTS]],
    triangles: &[[usize; 3]],
    iso_polylines: &[Vec<usize>],
) -> SubdivStep {
    let n_verts = prev_weights.len();
    let mut edge_opposites: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &[a, b, c] in triangles {
        for (u, v, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
            edge_opposites.entry(edge_key(u, v)).or_default().push(opp);
        }
    }

    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_verts];
    let mut boundary_adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_verts];
    for (&(u, v), opps) in &edge_opposites {
        adj[u].insert(v);
        adj[v].insert(u);
        if opps.len() == 1 {
            boundary_adj[u].insert(v);
            boundary_adj[v].insert(u);
        }
    }

    let mut next_weights = Vec::with_capacity(n_verts + edge_opposites.len());
    // Even (updated original) vertices.
    for i in 0..n_verts {
        let mut row = [0.0; CONTROL_POINTS];
        if boundary_adj[i].len() == 2 {
            add_scaled_row(&mut row, &prev_weights[i], 0.75);
            for &nb in &boundary_adj[i] {
                add_scaled_row(&mut row, &prev_weights[nb], 0.125);
            }
        } else if !boundary_adj[i].is_empty() {
            row = prev_weights[i];
        } else {
            let k = adj[i].len();
            let beta = if k == 3 {
                3.0 / 16.0
            } else {
                3.0 / (8.0 * (k as f64))
            };
            add_scaled_row(&mut row, &prev_weights[i], 1.0 - (k as f64) * beta);
            for &nb in &adj[i] {
                add_scaled_row(&mut row, &prev_weights[nb], beta);
            }
        }
        next_weights.push(row);
    }

    // Odd (edge midpoint) vertices.
    let mut edge_vert: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (&(u, v), opps) in &edge_opposites {
        let idx = next_weights.len();
        edge_vert.insert((u, v), idx);
        let mut row = [0.0; CONTROL_POINTS];
        if opps.len() == 2 {
            add_scaled_row(&mut row, &prev_weights[u], 0.375);
            add_scaled_row(&mut row, &prev_weights[v], 0.375);
            add_scaled_row(&mut row, &prev_weights[opps[0]], 0.125);
            add_scaled_row(&mut row, &prev_weights[opps[1]], 0.125);
        } else {
            add_scaled_row(&mut row, &prev_weights[u], 0.5);
            add_scaled_row(&mut row, &prev_weights[v], 0.5);
        }
        next_weights.push(row);
    }

    let mut next_tris = Vec::with_capacity(triangles.len() * 4);
    for &[a, b, c] in triangles {
        let ab = edge_vert[&edge_key(a, b)];
        let bc = edge_vert[&edge_key(b, c)];
        let ca = edge_vert[&edge_key(c, a)];
        next_tris.push([a, ab, ca]);
        next_tris.push([b, bc, ab]);
        next_tris.push([c, ca, bc]);
        next_tris.push([ab, bc, ca]);
    }

    let mut next_iso = Vec::with_capacity(iso_polylines.len());
    for poly in iso_polylines {
        let mut refined = Vec::with_capacity(poly.len() * 2 - 1);
        for seg in poly.windows(2) {
            let u = seg[0];
            let v = seg[1];
            refined.push(u);
            if let Some(&mid) = edge_vert.get(&edge_key(u, v)) {
                refined.push(mid);
            }
        }
        if let Some(&last) = poly.last() {
            refined.push(last);
        }
        next_iso.push(refined);
    }

    (next_weights, next_tris, next_iso)
}

#[inline]
fn add_scaled_row(dst: &mut [f64; CONTROL_POINTS], src: &[f64; CONTROL_POINTS], scale: f64) {
    for (d, &s) in dst.iter_mut().zip(src) {
        *d += scale * s;
    }
}

/// Computes `W_acc * (W_acc[0..19])^{-1}` so the subdivided Loop surface interpolates the
/// 19 original FEM control vertices without shrinkage.
fn build_interpolating_weights(w_acc: &[[f64; CONTROL_POINTS]]) -> Vec<[f64; CONTROL_POINTS]> {
    let mut aug = [[0.0; CONTROL_POINTS * 2]; CONTROL_POINTS];
    for r in 0..CONTROL_POINTS {
        for c in 0..CONTROL_POINTS {
            aug[r][c] = w_acc[r][c];
        }
        aug[r][CONTROL_POINTS + r] = 1.0;
    }

    for col in 0..CONTROL_POINTS {
        let mut pivot = col;
        let mut best = aug[col][col].abs();
        for (r, row) in aug.iter().enumerate().skip(col + 1) {
            let cand = row[col].abs();
            if cand > best {
                best = cand;
                pivot = r;
            }
        }
        if best < 1e-12 {
            return w_acc.to_vec();
        }
        if pivot != col {
            aug.swap(col, pivot);
        }
        let diag = aug[col][col];
        for cell in &mut aug[col] {
            *cell /= diag;
        }
        let pivot_row = aug[col];
        for (r, row) in aug.iter_mut().enumerate() {
            if r == col {
                continue;
            }
            let factor = row[col];
            if factor.abs() < 1e-15 {
                continue;
            }
            for c in 0..(CONTROL_POINTS * 2) {
                row[c] -= factor * pivot_row[c];
            }
        }
    }

    let mut inv = [[0.0; CONTROL_POINTS]; CONTROL_POINTS];
    for r in 0..CONTROL_POINTS {
        for c in 0..CONTROL_POINTS {
            inv[r][c] = aug[r][CONTROL_POINTS + c];
        }
    }

    w_acc
        .iter()
        .map(|row| {
            let mut out = [0.0; CONTROL_POINTS];
            for (k, &w) in row.iter().enumerate() {
                if w == 0.0 {
                    continue;
                }
                for c in 0..CONTROL_POINTS {
                    out[c] += w * inv[k][c];
                }
            }
            out
        })
        .collect()
}
