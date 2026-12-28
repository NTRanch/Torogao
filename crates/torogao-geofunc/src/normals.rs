//! Corner (loop) normals with Blender's evaluated-mesh semantics, as
//! exercised by the S1 corpus (GN evaluation programme, stage S1; the
//! general corner-normal kernel is stage S4 — this module implements
//! the cases S1's primitives produce and measures the rest at the gate).
//!
//! Measured behaviour (Blender 5.0.1 probes, seat
//! `gn-eval-s1-20261228/probe1.json` / `probe2.json`):
//!   * a flat face's loops all carry the face normal: the float32
//!     Newell normal of the ring in loop order;
//!   * a smooth face's loop at a vertex carries the angle-weighted sum
//!     of the face normals of the smooth fan around that vertex — the
//!     faces reachable from this face through edges incident to the
//!     vertex whose two faces are both smooth. Flat faces are never in
//!     a smooth fan, so a smooth region bordered by flat faces (Curve
//!     to Mesh sides against their caps) splits exactly at the border.
//!
//! Face normals are recomputed from the evaluated geometry. GN
//! Transform carries stored normals through the inverse-transpose of
//! its matrix, which for a planar face is the same direction as the
//! transformed face's geometric normal, so recomputation agrees with
//! Blender's carried normals up to float rounding (the gate measures
//! it per example; the export gather additionally rounds normals to 4
//! decimal digits before dedup).

use crate::mesh::Mesh;
use std::collections::HashMap;

/// float32 Newell normal of one ring (not normalised).
fn newell(verts: &[[f32; 3]], ring: &[u32]) -> [f32; 3] {
    let mut n = [0.0f32; 3];
    let m = ring.len();
    for i in 0..m {
        let a = verts[ring[i] as usize];
        let b = verts[ring[(i + 1) % m] as usize];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// The corner angle of `poly` at vertex `v`: the angle between the two
/// edges of the ring meeting at `v` (float32, as Blender weights fans).
fn corner_angle(verts: &[[f32; 3]], ring: &[u32], v: u32) -> f32 {
    let m = ring.len();
    let i = ring.iter().position(|&x| x == v).expect("vertex in ring");
    let c = verts[v as usize];
    let pa = verts[ring[(i + m - 1) % m] as usize];
    let pb = verts[ring[(i + 1) % m] as usize];
    let a = [pa[0] - c[0], pa[1] - c[1], pa[2] - c[2]];
    let b = [pb[0] - c[0], pb[1] - c[1], pb[2] - c[2]];
    let la = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let lb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    if la == 0.0 || lb == 0.0 {
        return 0.0;
    }
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb);
    d.clamp(-1.0, 1.0).acos()
}

/// Corner normals for every loop of `mesh`, in loop order.
pub fn corner_normals(mesh: &Mesh) -> Vec<[f32; 3]> {
    let face_n: Vec<[f32; 3]> = mesh
        .polys
        .iter()
        .map(|_| [0.0; 3])
        .enumerate()
        .map(|(i, _)| normalize(newell(&mesh.verts, mesh.ring(i))))
        .collect();
    // edge (unordered vertex pair) -> faces on it, for fan walking.
    let mut edge_faces: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (fi, p) in mesh.polys.iter().enumerate() {
        let ring = mesh.ring(fi);
        let m = ring.len();
        for i in 0..m {
            let (a, b) = (ring[i], ring[(i + 1) % m]);
            edge_faces
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_default()
                .push(fi);
        }
        let _ = p;
    }
    let mut out = vec![[0.0f32; 3]; mesh.loops.len()];
    for (fi, p) in mesh.polys.iter().enumerate() {
        let ring = mesh.ring(fi).to_vec();
        for (j, &v) in ring.iter().enumerate() {
            let loop_idx = (p.loop_start as usize) + j;
            if !p.smooth {
                out[loop_idx] = face_n[fi];
                continue;
            }
            // The smooth fan of (fi, v): faces containing v, connected
            // to fi through edges at v whose other face is also smooth.
            let mut fan = vec![fi];
            let mut stack = vec![fi];
            while let Some(f) = stack.pop() {
                let fring = mesh.ring(f);
                let m = fring.len();
                let i = fring.iter().position(|&x| x == v).expect("fan face has v");
                for nb in [fring[(i + m - 1) % m], fring[(i + 1) % m]] {
                    let key = if v < nb { (v, nb) } else { (nb, v) };
                    if let Some(fs) = edge_faces.get(&key) {
                        for &g in fs {
                            if g != f && mesh.polys[g].smooth && !fan.contains(&g) {
                                fan.push(g);
                                stack.push(g);
                            }
                        }
                    }
                }
            }
            let mut acc = [0.0f32; 3];
            for &g in &fan {
                let w = corner_angle(&mesh.verts, mesh.ring(g), v);
                acc[0] += face_n[g][0] * w;
                acc[1] += face_n[g][1] * w;
                acc[2] += face_n[g][2] * w;
            }
            out[loop_idx] = normalize(acc);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gnir;

    #[test]
    fn cube_normals_are_face_normals() {
        let m = gnir::mesh_cube([2.0, 3.0, 4.0]);
        let cn = corner_normals(&m);
        // first poly is the -Z face
        assert_eq!(cn[0], [0.0, 0.0, -1.0]);
        assert_eq!(cn[4], [0.0, -1.0, 0.0]);
    }
}
