//! Blender-style smooth normals.
//!
//! Blender computes a mesh's normals from its polygon (Newell)
//! normals weighted by the corner angle at each vertex
//! (`WeightMode::Angle`) — fitted against the Blender 5.3.0
//! oracle GLBs: the angle mode reproduces the oracle normals to
//! float precision on every part of both template builds, where
//! the area and angle*area weightings visibly diverge (worst
//! min-|cos| 0.28 on the leg lofts). The other modes stay for
//! the record of the fit.
//!
//! The exporter emits LOOP normals, which split by vertex FAN:
//! at a vertex whose incident faces form several groups joined
//! only across non-manifold edges (an edge with other than two
//! incident faces — the foundry welds put three faces on the
//! ring edges), each group carries its own angle-weighted
//! normal and the vertex is exported once per group. Fitted on
//! the prima body: vertex 0 (torso/head/bridge weld) exports as
//! four copies with exactly the four fan normals this module
//! computes (torso fan, two single head faces, bridge fan).

use crate::geom::V3;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightMode {
    Angle,
    Area,
    AngleArea,
    Unit,
}

fn newell(verts: &[V3], face: &[u32]) -> V3 {
    let mut n = V3::zero();
    for i in 0..face.len() {
        let a = verts[face[i] as usize];
        let b = verts[face[(i + 1) % face.len()] as usize];
        n.0[0] += (a.y() - b.y()) * (a.z() + b.z());
        n.0[1] += (a.z() - b.z()) * (a.x() + b.x());
        n.0[2] += (a.x() - b.x()) * (a.y() + b.y());
    }
    n
}

fn corner_angle(verts: &[V3], face: &[u32], k: usize) -> f64 {
    let n = face.len();
    let v = verts[face[k] as usize];
    let prev = verts[face[(k + n - 1) % n] as usize];
    let next = verts[face[(k + 1) % n] as usize];
    let e1 = (prev - v).normalized();
    let e2 = (next - v).normalized();
    e1.dot(&e2).clamp(-1.0, 1.0).acos()
}

/// Smooth vertex normals for a polygon soup (all faces shaded
/// smooth, as both builders set every polygon smooth).
pub fn vertex_normals(verts: &[V3], faces: &[Vec<u32>], mode: WeightMode) -> Vec<V3> {
    let mut acc = vec![V3::zero(); verts.len()];
    for face in faces {
        if face.len() < 3 {
            continue;
        }
        let nraw = newell(verts, face);
        let area2 = nraw.length(); // |Newell| = 2 * area
        // Blender's face-normal fallback: a zero-area face gets
        // (0, 0, 1) (face_normal_calc / normal_calc_ngon). The
        // foundry relies on it: the pupil-heart disc is authored
        // collapsed to a point in the basis and only opens in
        // its morph target.
        let n = if area2 == 0.0 {
            V3::new(0.0, 0.0, 1.0)
        } else {
            nraw * (1.0 / area2)
        };
        for (k, &vi) in face.iter().enumerate() {
            let ang = corner_angle(verts, face, k);
            let w = match mode {
                WeightMode::Angle => ang,
                WeightMode::Area => area2 / 2.0,
                WeightMode::AngleArea => ang * area2 / 2.0,
                WeightMode::Unit => 1.0,
            };
            acc[vi as usize] = acc[vi as usize] + n * w;
        }
    }
    acc.iter()
        .map(|v| {
            let l = v.length();
            if l == 0.0 { *v } else { *v * (1.0 / l) }
        })
        .collect()
}

/// The fan partition of a polygon soup, modelling the split
/// normals the glTF exporter reads from shape keys
/// (`KeyBlock.normals_split_get`) when morph targets are
/// exported. Returns the fan count per vertex and
/// `corner_fan[f][k]`, the fan id of face f's corner k (fan ids
/// are per-vertex, in first-seen order of the incident-corner
/// list). The pairing rule is Blender's (mesh_normals.cc,
/// `add_corner_to_edge` / fan traversal): two corners at a
/// vertex join across their shared edge only when exactly two
/// corners touch that edge at the vertex and they wind through
/// it in OPPOSITE directions (one face enters the vertex along
/// the edge, the other leaves along it). A third corner, a
/// boundary edge, or a same-direction pairing breaks the fan.
/// (No angle term: the shape-key split normals this models are
/// computed with the angle split disabled, as the fitted
/// prima evidence shows — every split in the oracle is
/// explained by the corner-count and winding rules alone.)
pub fn fan_partition(faces: &[Vec<u32>], nverts: usize) -> (Vec<usize>, Vec<Vec<u32>>) {
    // incident corners per vertex: (face, corner)
    let mut incident: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nverts];
    for (fi, f) in faces.iter().enumerate() {
        for (k, &v) in f.iter().enumerate() {
            incident[v as usize].push((fi as u32, k as u32));
        }
    }
    let mut corner_fan: Vec<Vec<u32>> = faces.iter().map(|f| vec![0; f.len()]).collect();
    let mut fan_count: Vec<usize> = vec![0; nverts];
    for v in 0..nverts {
        let inc = &incident[v];
        if inc.is_empty() {
            continue;
        }
        let mut parent: Vec<usize> = (0..inc.len()).collect();
        fn find(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        // edge (other vertex) -> corners touching it at v, with
        // direction: true = the edge winds TOWARDS v (it is the
        // corner's previous edge), false = AWAY (next edge).
        let mut by_edge: HashMap<u32, Vec<(usize, bool)>> = HashMap::new();
        for (si, &(fi, k)) in inc.iter().enumerate() {
            let f = &faces[fi as usize];
            let n = f.len();
            let prev_v = f[(k as usize + n - 1) % n];
            let next_v = f[(k as usize + 1) % n];
            by_edge.entry(prev_v).or_default().push((si, true));
            by_edge.entry(next_v).or_default().push((si, false));
        }
        for corners in by_edge.values() {
            if corners.len() == 2 && corners[0].1 != corners[1].1 {
                let (ra, rb) = (
                    find(&mut parent, corners[0].0),
                    find(&mut parent, corners[1].0),
                );
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }
        // assign fan ids in first-seen order of the incident list
        let mut root_id: HashMap<usize, u32> = HashMap::new();
        let mut next_id = 0u32;
        for (si, &(fi, k)) in inc.iter().enumerate() {
            let r = find(&mut parent, si);
            let id = *root_id.entry(r).or_insert_with(|| {
                let id = next_id;
                next_id += 1;
                id
            });
            corner_fan[fi as usize][k as usize] = id;
        }
        fan_count[v] = next_id as usize;
    }
    (fan_count, corner_fan)
}

/// Angle-weighted normals per (vertex, fan): `out[v][fan]`.
/// The partition comes from `fan_partition` on the same faces;
/// positions may be displaced (morph evaluation) — the fan
/// structure is topological and does not change.
pub fn fan_normals(
    verts: &[V3],
    faces: &[Vec<u32>],
    corner_fan: &[Vec<u32>],
    fan_counts: &[usize],
) -> Vec<Vec<V3>> {
    let mut acc: Vec<Vec<V3>> = fan_counts.iter().map(|&n| vec![V3::zero(); n]).collect();
    for (fi, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            continue;
        }
        let nraw = newell(verts, face);
        let l = nraw.length();
        // zero-area faces take Blender's (0, 0, 1) fallback
        let n = if l == 0.0 {
            V3::new(0.0, 0.0, 1.0)
        } else {
            nraw * (1.0 / l)
        };
        for (k, &vi) in face.iter().enumerate() {
            let ang = corner_angle(verts, face, k);
            let fan = corner_fan[fi][k] as usize;
            acc[vi as usize][fan] = acc[vi as usize][fan] + n * ang;
        }
    }
    for v in acc.iter_mut() {
        for n in v.iter_mut() {
            let l = n.length();
            if l > 0.0 {
                *n = *n * (1.0 / l);
            }
        }
    }
    acc
}
