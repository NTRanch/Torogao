//! The seven brushes (SPEC §3.4–§3.10) as pure
//! functions of (mesh state, stroke data) under the
//! determinism rules of §3.3: vertices are visited in
//! index order, samples in recorded order, all
//! arithmetic is f32 in the stated order, every brush
//! reads only the PRE-stroke state (a brush never reads
//! a neighbour's new value within the same stroke), and
//! every deformation displacement is multiplied by
//! `(1 - mask[v])`.
//!
//! The caller supplies the touched-set candidates: the
//! sorted (index-order) union of vertices within some
//! sample's radius, located through the stack's spatial
//! grid. This function re-checks exact per-sample
//! membership by distance, so the grid can only ever
//! over-include, never change a result.

use crate::doc::{MeshDoc, dist};
use crate::stroke::{Stroke, Symmetry, Tool, falloff};

/// The effect of one stroke: the touched set's new
/// positions (geometry brushes) or new mask values
/// (the Mask brush), each in index order. Untouched
/// vertices are absent — this is exactly the delta
/// record's content (SPEC §2.2.1).
pub struct StrokeEffect {
    pub positions: Vec<(u32, [f32; 3])>,
    pub mask: Vec<(u32, f32)>,
}

/// One sample with its curve-evaluated radius/strength.
struct EffSample {
    pos: [f32; 3],
    radius: f32,
    strength: f32,
}

fn effective_samples(stroke: &Stroke, mirror: bool) -> Vec<EffSample> {
    (0..stroke.samples.len())
        .map(|i| {
            let (radius, strength) = stroke.effective(i);
            let mut pos = stroke.samples[i].pos;
            if mirror {
                pos[0] = -pos[0];
            }
            EffSample {
                pos,
                radius,
                strength,
            }
        })
        .collect()
}

fn closest_point_on_path(p: [f32; 3], path: &[[f32; 3]]) -> [f32; 3] {
    if path.len() == 1 {
        return path[0];
    }
    let mut best = path[0];
    let mut best_d2 = f32::INFINITY;
    for seg in path.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
        let denom = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        let t = if denom > 0.0 {
            ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
        let d = dist(p, q);
        let d2 = d * d;
        if d2 < best_d2 {
            best_d2 = d2;
            best = q;
        }
    }
    best
}

/// Apply one stroke to the document's pre-stroke state.
/// `candidates` is the sorted union of possibly-touched
/// vertices; the returned effect names the exact
/// touched set. `normals` and `neighbours` are the
/// stack's cached pre-stroke derived state (topology
/// is fixed, and normals are refreshed incrementally
/// for exactly the vertices a stroke's geometry change
/// can affect — the values are the cold computations,
/// byte for byte).
pub fn apply_stroke(
    doc: &MeshDoc,
    stroke: &Stroke,
    candidates: &[u32],
    normals: &[[f32; 3]],
    neighbours: &[Vec<u32>],
) -> StrokeEffect {
    let pre = &doc.positions;
    let mask_pre = &doc.mask;
    let n = pre.len();
    let mut disp = vec![[0.0f32; 3]; n];
    let mut mask_delta = vec![0.0f32; n];
    let mut touched = vec![false; n];

    let sets: Vec<Vec<EffSample>> = match stroke.symmetry {
        Symmetry::None => vec![effective_samples(stroke, false)],
        Symmetry::MirrorX => vec![
            effective_samples(stroke, false),
            effective_samples(stroke, true),
        ],
    };

    for set in &sets {
        match stroke.tool {
            Tool::Draw | Tool::Inflate => {
                let sign = stroke.direction as f32;
                for &vi in candidates {
                    let v = vi as usize;
                    let keep = 1.0 - mask_pre[v];
                    if keep == 0.0 {
                        continue;
                    }
                    for s in set {
                        let d = dist(pre[v], s.pos);
                        if d < s.radius {
                            touched[v] = true;
                            let w = falloff(stroke.falloff, d, s.radius);
                            let a = sign * s.strength * w * s.radius * 0.25 * keep;
                            let nrm = normals[v];
                            disp[v][0] += nrm[0] * a;
                            disp[v][1] += nrm[1] * a;
                            disp[v][2] += nrm[2] * a;
                        }
                    }
                }
            }
            Tool::Smooth => {
                for &vi in candidates {
                    let v = vi as usize;
                    let keep = 1.0 - mask_pre[v];
                    if keep == 0.0 || neighbours[v].is_empty() {
                        continue;
                    }
                    let mut centroid = [0.0f32; 3];
                    for &nb in &neighbours[v] {
                        let p = pre[nb as usize];
                        centroid[0] += p[0];
                        centroid[1] += p[1];
                        centroid[2] += p[2];
                    }
                    let inv = 1.0 / neighbours[v].len() as f32;
                    centroid = [centroid[0] * inv, centroid[1] * inv, centroid[2] * inv];
                    let to = [
                        centroid[0] - pre[v][0],
                        centroid[1] - pre[v][1],
                        centroid[2] - pre[v][2],
                    ];
                    for s in set {
                        let d = dist(pre[v], s.pos);
                        if d < s.radius {
                            touched[v] = true;
                            let w = falloff(stroke.falloff, d, s.radius);
                            let a = s.strength * w * 0.5 * keep;
                            disp[v][0] += to[0] * a;
                            disp[v][1] += to[1] * a;
                            disp[v][2] += to[2] * a;
                        }
                    }
                }
            }
            Tool::Grab => {
                // The anchor is the first sample; the
                // touched set is bound to it for the
                // whole stroke (SPEC §3.6).
                let anchor = &set[0];
                let last = &set[set.len() - 1];
                let delta = [
                    last.pos[0] - anchor.pos[0],
                    last.pos[1] - anchor.pos[1],
                    last.pos[2] - anchor.pos[2],
                ];
                for &vi in candidates {
                    let v = vi as usize;
                    let keep = 1.0 - mask_pre[v];
                    if keep == 0.0 {
                        continue;
                    }
                    let d = dist(pre[v], anchor.pos);
                    if d < anchor.radius {
                        touched[v] = true;
                        let w = falloff(stroke.falloff, d, anchor.radius);
                        disp[v][0] += delta[0] * w * keep;
                        disp[v][1] += delta[1] * w * keep;
                        disp[v][2] += delta[2] * w * keep;
                    }
                }
            }
            Tool::Pinch => {
                let path: Vec<[f32; 3]> = set.iter().map(|s| s.pos).collect();
                for &vi in candidates {
                    let v = vi as usize;
                    let keep = 1.0 - mask_pre[v];
                    if keep == 0.0 {
                        continue;
                    }
                    let closest = closest_point_on_path(pre[v], &path);
                    let to = [
                        closest[0] - pre[v][0],
                        closest[1] - pre[v][1],
                        closest[2] - pre[v][2],
                    ];
                    for s in set {
                        let d = dist(pre[v], s.pos);
                        if d < s.radius {
                            touched[v] = true;
                            let w = falloff(stroke.falloff, d, s.radius);
                            let a = s.strength * w * 0.5 * keep;
                            disp[v][0] += to[0] * a;
                            disp[v][1] += to[1] * a;
                            disp[v][2] += to[2] * a;
                        }
                    }
                }
            }
            Tool::Scrape => {
                for s in set {
                    // The plane is computed once per
                    // sample from pre-stroke state: its
                    // normal is the average vertex normal
                    // of the sample's touched set.
                    let mut avg = [0.0f32; 3];
                    let mut count = 0usize;
                    for &vi in candidates {
                        let v = vi as usize;
                        if dist(pre[v], s.pos) < s.radius {
                            avg[0] += normals[v][0];
                            avg[1] += normals[v][1];
                            avg[2] += normals[v][2];
                            count += 1;
                        }
                    }
                    if count == 0 {
                        continue;
                    }
                    let len = (avg[0] * avg[0] + avg[1] * avg[1] + avg[2] * avg[2]).sqrt();
                    if len == 0.0 {
                        continue;
                    }
                    let nrm = [avg[0] / len, avg[1] / len, avg[2] / len];
                    for &vi in candidates {
                        let v = vi as usize;
                        let keep = 1.0 - mask_pre[v];
                        if keep == 0.0 {
                            continue;
                        }
                        let d = dist(pre[v], s.pos);
                        if d < s.radius {
                            touched[v] = true;
                            let rel = [
                                pre[v][0] - s.pos[0],
                                pre[v][1] - s.pos[1],
                                pre[v][2] - s.pos[2],
                            ];
                            let along = rel[0] * nrm[0] + rel[1] * nrm[1] + rel[2] * nrm[2];
                            let to = [
                                -nrm[0] * along,
                                -nrm[1] * along,
                                -nrm[2] * along,
                            ];
                            let w = falloff(stroke.falloff, d, s.radius);
                            let a = s.strength * w * keep;
                            disp[v][0] += to[0] * a;
                            disp[v][1] += to[1] * a;
                            disp[v][2] += to[2] * a;
                        }
                    }
                }
            }
            Tool::Mask => {
                for &vi in candidates {
                    let v = vi as usize;
                    for s in set {
                        let d = dist(pre[v], s.pos);
                        if d < s.radius {
                            touched[v] = true;
                            let w = falloff(stroke.falloff, d, s.radius);
                            mask_delta[v] +=
                                (stroke.mask_target - mask_pre[v]) * s.strength * w;
                        }
                    }
                }
            }
        }
    }

    let mut effect = StrokeEffect {
        positions: Vec::new(),
        mask: Vec::new(),
    };
    for &vi in candidates {
        let v = vi as usize;
        if !touched[v] {
            continue;
        }
        if stroke.tool == Tool::Mask {
            let new_mask = (mask_pre[v] + mask_delta[v]).clamp(0.0, 1.0);
            effect.mask.push((vi, new_mask));
        } else {
            effect.positions.push((
                vi,
                [
                    pre[v][0] + disp[v][0],
                    pre[v][1] + disp[v][1],
                    pre[v][2] + disp[v][2],
                ],
            ));
        }
    }
    effect
}
