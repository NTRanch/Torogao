//! Forward kinematics over the contract skeleton, replicating
//! the client package's own FK (`smart.py::fk`) in plain f64
//! arithmetic:
//!
//! ```text
//! q_world[j] = q_world[parent] * q_local[j]
//! p[j]       = p[parent] + q_world[parent] * (rest[j] - rest[parent])
//! p[pelvis]  = root_positions[frame]
//! ```
//!
//! Quaternions here are (w, x, y, z) — the file's component order.
//! The composition is the Hamilton product, matching the scipy
//! `Rotation` multiplication the client uses (`R(q1 * q2)` applies
//! q2 first, then q1). Local quaternions are normalised before
//! composition, as scipy's `from_quat` normalises on construction;
//! validation has already bounded every norm to 1 ± 0.02, so the
//! normalisation can never divide by zero.
//!
//! This module is the parity surface: the independent Python
//! re-derivation in `tests/parity_check.py` implements the same
//! equations from the census, and the committed expectations under
//! `tests/expected/` are checked against both.

use crate::motion::{MotionDoc, PARENTS};

/// Hamilton product `a * b` for (w, x, y, z) quaternions: the
/// rotation that applies `b`, then `a`.
pub fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (aw, ax, ay, az) = (a[0], a[1], a[2], a[3]);
    let (bw, bx, by, bz) = (b[0], b[1], b[2], b[3]);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

/// Rotate vector `v` by unit quaternion `q` (w, x, y, z).
pub fn quat_rotate(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let (w, x, y, z) = (q[0], q[1], q[2], q[3]);
    // t = 2 * (u x v), u = (x, y, z); v' = v + w*t + (u x t).
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

fn normalise(q: [f64; 4]) -> [f64; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

/// World positions of all 22 joints for one frame, given the
/// frame's local rotations (file order, (w, x, y, z)) and the
/// pelvis world position.
pub fn fk_frame(rest: &[[f64; 3]; 22], local: &[[f64; 4]; 22], root: [f64; 3]) -> [[f64; 3]; 22] {
    let mut q_world = [[0.0; 4]; 22];
    let mut p = [[0.0; 3]; 22];
    for j in 0..22 {
        let q_local = normalise(local[j]);
        let parent = PARENTS[j];
        if parent < 0 {
            q_world[j] = q_local;
            p[j] = root;
        } else {
            let pu = parent as usize;
            q_world[j] = quat_mul(q_world[pu], q_local);
            let offset = [
                rest[j][0] - rest[pu][0],
                rest[j][1] - rest[pu][1],
                rest[j][2] - rest[pu][2],
            ];
            let rotated = quat_rotate(q_world[pu], offset);
            p[j] = [
                p[pu][0] + rotated[0],
                p[pu][1] + rotated[1],
                p[pu][2] + rotated[2],
            ];
        }
    }
    p
}

/// World positions for every frame of a validated document.
pub fn fk_all(doc: &MotionDoc) -> Vec<[[f64; 3]; 22]> {
    doc.rotations
        .iter()
        .zip(doc.root_positions.iter())
        .map(|(local, root)| fk_frame(&doc.rest, local, *root))
        .collect()
}
