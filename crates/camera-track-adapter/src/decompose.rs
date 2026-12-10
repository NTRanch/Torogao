//! World-matrix decomposition: a written 4x4 (the exporter's own
//! layout) to translation / rotation (quaternion, xyzw) / scale,
//! plus the inverse composition used to measure reconstruction
//! error. Two layout conventions exist in the wild and they are
//! NOT interchangeable; which one the emitter uses is a measured
//! decision (the Blender probe in the adapter record), named by
//! `TRACK_CONVENTION` in `emit.rs`.
//!
//! - `MathutilsRows`: the written rows are mathutils rows
//!   (Blender >= 2.63 reading): translation is the 4th column,
//!   basis vectors are the columns of the 3x3.
//! - `VoodooAuthored`: the tracker's own row-vector layout:
//!   translation is row 4, basis images are the rows of the 3x3,
//!   and the column-convention rotation is the transpose.

use crate::dialect::DecodeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convention {
    MathutilsRows,
    VoodooAuthored,
}

/// A decomposed world transform: translation, rotation quaternion
/// in (x, y, z, w) order (the motion-clip rotation spelling),
/// scale. Rotation is sign-canonicalised (w >= 0; ties broken on
/// x, then y, then z) so decomposition is a deterministic
/// function of the matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Decomposed {
    pub translation: [f64; 3],
    pub rotation_xyzw: [f64; 4],
    pub scale: [f64; 3],
}

/// Decompose a written matrix under `convention`. Refuses a
/// degenerate axis (zero scale) or a reflection (negative
/// determinant): a camera track is a proper rigid motion plus
/// positive scale, and anything else is a corrupt export, not a
/// guess.
pub fn decompose(m: &[[f64; 4]; 4], convention: Convention) -> Result<Decomposed, DecodeError> {
    // Extract translation, per-axis scale, and the orthonormal
    // column-convention rotation R (as rows).
    let (translation, scale, r) = match convention {
        Convention::MathutilsRows => {
            let t = [m[0][3], m[1][3], m[2][3]];
            let mut cols = [[0.0; 3]; 3];
            let mut s = [0.0; 3];
            for j in 0..3 {
                let c = [m[0][j], m[1][j], m[2][j]];
                s[j] = norm(c);
                if s[j] == 0.0 {
                    return Err(zero_axis(j));
                }
                cols[j] = [c[0] / s[j], c[1] / s[j], c[2] / s[j]];
            }
            // R's rows from the orthonormal columns.
            let r = [
                [cols[0][0], cols[1][0], cols[2][0]],
                [cols[0][1], cols[1][1], cols[2][1]],
                [cols[0][2], cols[1][2], cols[2][2]],
            ];
            (t, s, r)
        }
        Convention::VoodooAuthored => {
            let t = [m[3][0], m[3][1], m[3][2]];
            let mut rows = [[0.0; 3]; 3];
            let mut s = [0.0; 3];
            for i in 0..3 {
                let row = [m[i][0], m[i][1], m[i][2]];
                s[i] = norm(row);
                if s[i] == 0.0 {
                    return Err(zero_axis(i));
                }
                rows[i] = [row[0] / s[i], row[1] / s[i], row[2] / s[i]];
            }
            // Row-vector basis images -> column-convention R is
            // the transpose of the normalised written 3x3.
            let r = [
                [rows[0][0], rows[1][0], rows[2][0]],
                [rows[0][1], rows[1][1], rows[2][1]],
                [rows[0][2], rows[1][2], rows[2][2]],
            ];
            (t, s, r)
        }
    };

    let det = det3(r);
    if det <= 0.0 {
        return Err(DecodeError::new(
            "ADAPT-DECOMP-REFLECTION",
            format!(
                "world matrix decomposes to a reflection (det {det}); \
                 a camera track is a proper rotation plus positive scale"
            ),
        ));
    }

    Ok(Decomposed {
        translation,
        rotation_xyzw: quat_from_mat3(r),
        scale,
    })
}

/// Rebuild the written-layout matrix from a decomposition, for
/// reconstruction-error measurement. The exact inverse of
/// `decompose` under the same convention.
pub fn compose(d: &Decomposed, convention: Convention) -> [[f64; 4]; 4] {
    let r = mat3_from_quat(d.rotation_xyzw);
    let s = d.scale;
    let t = d.translation;
    let mut m = [[0.0; 4]; 4];
    match convention {
        Convention::MathutilsRows => {
            for i in 0..3 {
                for j in 0..3 {
                    m[i][j] = r[i][j] * s[j];
                }
                m[i][3] = t[i];
            }
            m[3] = [0.0, 0.0, 0.0, 1.0];
        }
        Convention::VoodooAuthored => {
            // Written 3x3 = diag(s) * R^T.
            for i in 0..3 {
                for j in 0..3 {
                    m[i][j] = s[i] * r[j][i];
                }
                m[i][3] = 0.0;
            }
            m[3] = [t[0], t[1], t[2], 1.0];
        }
    }
    m
}

/// Maximum absolute elementwise difference between two matrices.
pub fn max_abs_diff(a: &[[f64; 4]; 4], b: &[[f64; 4]; 4]) -> f64 {
    let mut worst = 0.0_f64;
    for i in 0..4 {
        for j in 0..4 {
            let d = (a[i][j] - b[i][j]).abs();
            if d > worst {
                worst = d;
            }
        }
    }
    worst
}

fn zero_axis(axis: usize) -> DecodeError {
    DecodeError::new(
        "ADAPT-DECOMP-ZERO-AXIS",
        format!("world matrix axis {axis} has zero length; the track is degenerate"),
    )
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn det3(r: [[f64; 3]; 3]) -> f64 {
    r[0][0] * (r[1][1] * r[2][2] - r[1][2] * r[2][1])
        - r[0][1] * (r[1][0] * r[2][2] - r[1][2] * r[2][0])
        + r[0][2] * (r[1][0] * r[2][1] - r[1][1] * r[2][0])
}

/// Rotation matrix (rows, column convention) to a quaternion in
/// (x, y, z, w) order, Shepperd's method, sign-canonicalised.
pub fn quat_from_mat3(r: [[f64; 3]; 3]) -> [f64; 4] {
    let trace = r[0][0] + r[1][1] + r[2][2];
    let (mut x, mut y, mut z, mut w);
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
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
    if n > 0.0 {
        x /= n;
        y /= n;
        z /= n;
        w /= n;
    }
    // Sign canonicalisation: w >= 0; if w == 0, the first nonzero
    // of x, y, z is positive. Deterministic decomposition output.
    let flip =
        w < 0.0 || (w == 0.0 && (x < 0.0 || (x == 0.0 && (y < 0.0 || (y == 0.0 && z < 0.0)))));
    if flip {
        x = -x;
        y = -y;
        z = -z;
        w = -w;
    }
    [x, y, z, w]
}

/// Quaternion (x, y, z, w) to a rotation matrix (rows, column
/// convention). The quaternion is normalised first.
pub fn mat3_from_quat(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [x, y, z, w] = q;
    let n = (x * x + y * y + z * z + w * w).sqrt();
    if n == 0.0 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The forum specimen's frame 0, verbatim.
    const SPECIMEN_FRAME0: [[f64; 4]; 4] = [
        [0.999458, -0.003389, -0.032760, 0.0],
        [-0.002443, -0.999580, 0.028874, 0.0],
        [-0.032844, -0.028779, -0.999046, 0.0],
        [0.268443, -0.906921, -0.898772, 1.0],
    ];

    #[test]
    fn voodoo_authored_reads_translation_from_row_four() {
        let d = decompose(&SPECIMEN_FRAME0, Convention::VoodooAuthored)
            .expect("specimen frame decomposes");
        assert_eq!(d.translation, [0.268443, -0.906921, -0.898772]);
        // Near diag(1,-1,-1): a ~180-degree rotation about X.
        assert!(d.rotation_xyzw[0].abs() > 0.999);
        assert!(d.rotation_xyzw[3].abs() < 0.05);
        for s in d.scale {
            assert!((s - 1.0).abs() < 0.01, "scale {s}");
        }
    }

    #[test]
    fn round_trip_reconstruction_is_tight_under_both_conventions() {
        for convention in [Convention::VoodooAuthored, Convention::MathutilsRows] {
            // MathutilsRows on this matrix reads a zero translation
            // column; build a proper mathutils-layout matrix for
            // that convention's round trip instead.
            let m = match convention {
                Convention::VoodooAuthored => SPECIMEN_FRAME0,
                Convention::MathutilsRows => [
                    [0.999458, -0.002443, -0.032844, 0.268443],
                    [-0.003389, -0.999580, -0.028779, -0.906921],
                    [-0.032760, 0.028874, -0.999046, -0.898772],
                    [0.0, 0.0, 0.0, 1.0],
                ],
            };
            let d = decompose(&m, convention).expect("decomposes");
            let rebuilt = compose(&d, convention);
            assert!(
                max_abs_diff(&m, &rebuilt) < 1e-5,
                "{convention:?} reconstruction error {}",
                max_abs_diff(&m, &rebuilt)
            );
        }
    }

    #[test]
    fn reflection_is_refused() {
        let mirror = [
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let err = decompose(&mirror, Convention::VoodooAuthored).expect_err("a mirror must refuse");
        assert_eq!(err.code, "ADAPT-DECOMP-REFLECTION");
    }
}
