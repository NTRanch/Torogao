//! Small f64 4x4 matrix helpers (column-major, glTF convention).

pub type Mat4 = [[f64; 4]; 4]; // [column][row]

pub fn identity() -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        m[i][i] = 1.0;
    }
    m
}

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

pub fn translation_of(m: &Mat4) -> [f64; 3] {
    [m[3][0], m[3][1], m[3][2]]
}

pub fn transform_point(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

/// General 4x4 inverse via Gauss-Jordan with partial pivoting.
/// (Index loops are the natural form for elimination; clippy's
/// iterator suggestion does not survive the two-row borrow.)
#[allow(clippy::needless_range_loop)]
pub fn inverse(m: &Mat4) -> Option<Mat4> {
    // Work row-major internally.
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[c][r];
            a[r][c + 4] = if r == c { 1.0 } else { 0.0 };
        }
    }
    for col in 0..4 {
        let mut pivot = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[pivot][col].abs() {
                pivot = r;
            }
        }
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let d = a[col][col];
        for j in 0..8 {
            a[col][j] /= d;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    for j in 0..8 {
                        a[r][j] -= f * a[col][j];
                    }
                }
            }
        }
    }
    let mut out = [[0.0; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[c][r] = a[r][c + 4];
        }
    }
    Some(out)
}

/// Local matrix from a glTF node's TRS (defaults: identity).
pub fn node_local(node: &serde_json::Value) -> Mat4 {
    if let Some(m) = node.get("matrix").and_then(|v| v.as_array()) {
        let mut out = [[0.0; 4]; 4];
        for c in 0..4 {
            for r in 0..4 {
                out[c][r] = m[c * 4 + r].as_f64().unwrap_or(0.0);
            }
        }
        return out;
    }
    let t = node.get("translation").and_then(|v| v.as_array());
    let tv = |i: usize| {
        t.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    let q = node.get("rotation").and_then(|v| v.as_array());
    let qv = |i: usize, d: f64| {
        q.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(d)
    };
    let (x, y, z, w) = (qv(0, 0.0), qv(1, 0.0), qv(2, 0.0), qv(3, 1.0));
    let s = node.get("scale").and_then(|v| v.as_array());
    let sv = |i: usize| {
        s.and_then(|a| a.get(i))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
    };
    let rot = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
        ],
        [
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
        ],
        [
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut out = identity();
    for c in 0..3 {
        for r in 0..3 {
            out[c][r] = rot[c][r] * sv(c);
        }
    }
    out[3][0] = tv(0);
    out[3][1] = tv(1);
    out[3][2] = tv(2);
    out
}

pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
