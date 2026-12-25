//! Spec-level IK solvers (DESIGN §6 Phase 1): two-bone
//! analytic IK and chain IK as constraints the blending
//! compiler solves, not per-clip authoring. Both are
//! pure functions of their constraint; the chain solver
//! runs a FIXED iteration count (no data-dependent
//! stop), so a solve is bit-reproducible.

use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n > 0.0 {
        scale(a, 1.0 / n)
    } else {
        [0.0, 0.0, 0.0]
    }
}

pub fn dist(a: V3, b: V3) -> f64 {
    norm(sub(a, b))
}

/// Two-bone constraint: a root, a target, two segment
/// lengths, and a pole point naming the bend plane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneConstraint {
    pub root: V3,
    pub target: V3,
    pub len_a: f64,
    pub len_b: f64,
    pub pole: V3,
}

/// The solved joint positions. `residual` is the honest
/// end-to-target distance: zero (to float precision)
/// when the target is reachable, the shortfall when it
/// is not — named, never hidden.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneSolution {
    pub elbow: V3,
    pub end: V3,
    pub residual: f64,
}

/// Analytic two-bone IK (law of cosines). The reach is
/// clamped into the reachable annulus; the elbow lies
/// in the plane the pole names.
pub fn solve_two_bone(c: &TwoBoneConstraint) -> TwoBoneSolution {
    let to_target = sub(c.target, c.root);
    let d_full = norm(to_target);
    let max_reach = c.len_a + c.len_b;
    let min_reach = (c.len_a - c.len_b).abs();
    let d = d_full.clamp(min_reach, max_reach);
    let dir = if d_full > 1e-12 {
        unit(to_target)
    } else {
        [1.0, 0.0, 0.0]
    };
    // Bend direction: the pole's component orthogonal
    // to the root->target axis; any orthogonal axis if
    // the pole is degenerate.
    let pole_vec = sub(c.pole, c.root);
    let perp = sub(pole_vec, scale(dir, dot(pole_vec, dir)));
    let bend = if norm(perp) > 1e-12 {
        unit(perp)
    } else {
        let helper = if dir[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        unit(cross(dir, helper))
    };
    let (elbow, end) = if d < 1e-12 {
        // Fully folded degenerate case (equal lengths,
        // target at the root): the elbow goes to the
        // bend direction at len_a, the end is the root.
        (add(c.root, scale(bend, c.len_a)), c.root)
    } else {
        let cos_a = ((c.len_a * c.len_a + d * d - c.len_b * c.len_b) / (2.0 * c.len_a * d))
            .clamp(-1.0, 1.0);
        let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
        let elbow = add(
            c.root,
            add(scale(dir, c.len_a * cos_a), scale(bend, c.len_a * sin_a)),
        );
        let end = add(c.root, scale(dir, d));
        (elbow, end)
    };
    TwoBoneSolution {
        elbow,
        end,
        residual: dist(end, c.target),
    }
}

/// Chain constraint: a fixed base, the authored joint
/// positions (`lengths.len() + 1` of them), the segment
/// lengths, and the end-effector target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainConstraint {
    pub base: V3,
    pub positions: Vec<V3>,
    pub lengths: Vec<f64>,
    pub target: V3,
}

/// The chain solver's fixed iteration count. Fixed by
/// the determinism contract: no data-dependent stop.
pub const CHAIN_ITERATIONS: usize = 32;

/// Cyclic coordinate descent over the chain, exactly
/// [`CHAIN_ITERATIONS`] sweeps. Every update is a
/// rotation about a joint, so segment lengths are
/// preserved by construction and the base never moves.
pub fn solve_chain(c: &ChainConstraint) -> Vec<V3> {
    let mut positions = c.positions.clone();
    if positions.len() < 2 {
        return positions;
    }
    let last = positions.len() - 1;
    for _ in 0..CHAIN_ITERATIONS {
        for j in (0..last).rev() {
            let joint = positions[j];
            let end = positions[last];
            let to_end = sub(end, joint);
            let to_target = sub(c.target, joint);
            if norm(to_end) < 1e-12 || norm(to_target) < 1e-12 {
                continue;
            }
            let axis_raw = cross(unit(to_end), unit(to_target));
            let sin = norm(axis_raw);
            if sin < 1e-12 {
                continue;
            }
            let axis = scale(axis_raw, 1.0 / sin);
            let cos = dot(unit(to_end), unit(to_target)).clamp(-1.0, 1.0);
            let angle = sin.atan2(cos);
            for p in positions.iter_mut().skip(j + 1) {
                *p = rotate_about(*p, joint, axis, angle);
            }
        }
    }
    positions
}

/// Rodrigues rotation of `point` about the axis through
/// `pivot` with unit direction `axis`, by `angle`.
fn rotate_about(point: V3, pivot: V3, axis: V3, angle: f64) -> V3 {
    let v = sub(point, pivot);
    let (sin, cos) = angle.sin_cos();
    let term1 = scale(v, cos);
    let term2 = scale(cross(axis, v), sin);
    let term3 = scale(axis, dot(axis, v) * (1.0 - cos));
    add(pivot, add(add(term1, term2), term3))
}
