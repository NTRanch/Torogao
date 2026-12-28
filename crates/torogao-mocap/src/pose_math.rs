//! Deterministic float64 rotation helpers. Port of the Python
//! `mocap/pose_math.py`; quaternions are (x, y, z, w), glTF order.

use crate::{Mat3, Quat, V3};

pub const EPS: f64 = 1e-12;

pub fn norm(v: V3) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub fn normalize(v: V3) -> V3 {
    let n = norm(v);
    if n < EPS {
        return [0.0; 3];
    }
    [v[0] / n, v[1] / n, v[2] / n]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(v: V3, s: f64) -> V3 {
    [v[0] * s, v[1] * s, v[2] * s]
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

/// Rotation matrix -> quaternion (x, y, z, w), canonical sign (w >= 0).
pub fn quat_from_matrix(r: Mat3) -> Quat {
    let t = r[0][0] + r[1][1] + r[2][2];
    let (mut x, mut y, mut z, mut w);
    if t > 0.0 {
        let s = (t + 1.0).sqrt() * 2.0;
        w = 0.25 * s;
        x = (r[2][1] - r[1][2]) / s;
        y = (r[0][2] - r[2][0]) / s;
        z = (r[1][0] - r[0][1]) / s;
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        w = (r[2][1] - r[1][2]) / s;
        x = 0.25 * s;
        y = (r[0][1] + r[1][0]) / s;
        z = (r[0][2] + r[2][0]) / s;
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        w = (r[0][2] - r[2][0]) / s;
        x = (r[0][1] + r[1][0]) / s;
        y = 0.25 * s;
        z = (r[1][2] + r[2][1]) / s;
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        w = (r[1][0] - r[0][1]) / s;
        x = (r[0][2] + r[2][0]) / s;
        y = (r[1][2] + r[2][1]) / s;
        z = 0.25 * s;
    }
    let n = (x * x + y * y + z * z + w * w).sqrt();
    x /= n;
    y /= n;
    z /= n;
    w /= n;
    if w < 0.0 {
        x = -x;
        y = -y;
        z = -z;
        w = -w;
    }
    [x, y, z, w]
}

pub fn matrix_from_quat(q: Quat) -> Mat3 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// Hamilton product a*b for (x, y, z, w) quaternions.
pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Shortest-arc slerp; deterministic lerp fallback near parallel.
pub fn quat_slerp(a: Quat, b_in: Quat, t: f64) -> Quat {
    let mut b = b_in;
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        d = -d;
    }
    if d > 0.9995 {
        let q = [
            a[0] + t * (b[0] - a[0]),
            a[1] + t * (b[1] - a[1]),
            a[2] + t * (b[2] - a[2]),
            a[3] + t * (b[3] - a[3]),
        ];
        let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        return [q[0] / n, q[1] / n, q[2] / n, q[3] / n];
    }
    let theta = d.min(1.0).acos();
    let s = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / s;
    let wb = (t * theta).sin() / s;
    [
        wa * a[0] + wb * b[0],
        wa * a[1] + wb * b[1],
        wa * a[2] + wb * b[2],
        wa * a[3] + wb * b[3],
    ]
}

pub fn mat_mul(a: Mat3, b: Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

pub fn mat_transpose(a: Mat3) -> Mat3 {
    [
        [a[0][0], a[1][0], a[2][0]],
        [a[0][1], a[1][1], a[2][1]],
        [a[0][2], a[1][2], a[2][2]],
    ]
}

pub fn mat_vec(a: Mat3, v: V3) -> V3 {
    [
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2],
    ]
}

/// Orthonormal basis (columns X, Y, Z) with Y along `direction` and Z as
/// close to `ref` as orthogonality allows. Port of `frame_y_along`.
pub fn frame_y_along(direction: V3, refv: V3) -> Mat3 {
    let y = normalize(direction);
    let mut z = sub(refv, scale(y, dot(refv, y)));
    if norm(z) < 1e-6 {
        let axes: [V3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut ref2 = axes[0];
        let mut best = dot(axes[0], y).abs();
        for a in axes.iter().skip(1) {
            let v = dot(*a, y).abs();
            if v < best {
                best = v;
                ref2 = *a;
            }
        }
        z = sub(ref2, scale(y, dot(ref2, y)));
    }
    let z = normalize(z);
    let x = cross(y, z);
    // columns are X, Y, Z
    [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]
}

/// Column `i` of a matrix.
pub fn column(m: Mat3, i: usize) -> V3 {
    [m[0][i], m[1][i], m[2][i]]
}

/// Flip quaternion signs along time so consecutive dots are >= 0.
pub fn sign_continuity(quats: &mut [Quat]) {
    for i in 1..quats.len() {
        let d = quats[i][0] * quats[i - 1][0]
            + quats[i][1] * quats[i - 1][1]
            + quats[i][2] * quats[i - 1][2]
            + quats[i][3] * quats[i - 1][3];
        if d < 0.0 {
            quats[i] = [-quats[i][0], -quats[i][1], -quats[i][2], -quats[i][3]];
        }
    }
}
