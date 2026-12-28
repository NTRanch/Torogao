//! Small f64 vector/matrix algebra — the subset of mathutils the
//! foundry builders use, with the same operation shapes.

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3(pub [f64; 3]);

impl V3 {
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        V3([x, y, z])
    }
    pub fn zero() -> Self {
        V3([0.0; 3])
    }
    pub fn x(&self) -> f64 {
        self.0[0]
    }
    pub fn y(&self) -> f64 {
        self.0[1]
    }
    pub fn z(&self) -> f64 {
        self.0[2]
    }
    pub fn dot(&self, o: &V3) -> f64 {
        self.0[0] * o.0[0] + self.0[1] * o.0[1] + self.0[2] * o.0[2]
    }
    pub fn cross(&self, o: &V3) -> V3 {
        V3([
            self.0[1] * o.0[2] - self.0[2] * o.0[1],
            self.0[2] * o.0[0] - self.0[0] * o.0[2],
            self.0[0] * o.0[1] - self.0[1] * o.0[0],
        ])
    }
    pub fn length(&self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn normalized(&self) -> V3 {
        let l = self.length();
        if l == 0.0 {
            return *self;
        }
        V3([self.0[0] / l, self.0[1] / l, self.0[2] / l])
    }
    pub fn lerp(&self, o: &V3, t: f64) -> V3 {
        *self + (*o - *self) * t
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        V3([self.0[0] + o.0[0], self.0[1] + o.0[1], self.0[2] + o.0[2]])
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        V3([self.0[0] - o.0[0], self.0[1] - o.0[1], self.0[2] - o.0[2]])
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        V3([-self.0[0], -self.0[1], -self.0[2]])
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, s: f64) -> V3 {
        V3([self.0[0] * s, self.0[1] * s, self.0[2] * s])
    }
}

/// 3x3 matrix, column-major basis: `cols[i]` is the image of the
/// i-th basis vector (Blender bone frames: X, Y, Z columns).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    pub cols: [V3; 3],
}

impl Mat3 {
    pub fn identity() -> Self {
        Mat3 {
            cols: [
                V3::new(1.0, 0.0, 0.0),
                V3::new(0.0, 1.0, 0.0),
                V3::new(0.0, 0.0, 1.0),
            ],
        }
    }
    pub fn mul_v(&self, v: &V3) -> V3 {
        self.cols[0] * v.0[0] + self.cols[1] * v.0[1] + self.cols[2] * v.0[2]
    }
    pub fn mul_m(&self, o: &Mat3) -> Mat3 {
        Mat3 {
            cols: [
                self.mul_v(&o.cols[0]),
                self.mul_v(&o.cols[1]),
                self.mul_v(&o.cols[2]),
            ],
        }
    }
    pub fn transposed(&self) -> Mat3 {
        let c = &self.cols;
        Mat3 {
            cols: [
                V3::new(c[0].0[0], c[1].0[0], c[2].0[0]),
                V3::new(c[0].0[1], c[1].0[1], c[2].0[1]),
                V3::new(c[0].0[2], c[1].0[2], c[2].0[2]),
            ],
        }
    }
    /// Inverse of a rotation (orthonormal) matrix: the transpose.
    pub fn inverted_rot(&self) -> Mat3 {
        self.transposed()
    }
    pub fn det(&self) -> f64 {
        self.cols[0].dot(&self.cols[1].cross(&self.cols[2]))
    }
}

/// Quaternion in (x, y, z, w) order, glTF order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Quat {
    pub fn identity() -> Self {
        Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        }
    }
    pub fn from_axis_angle(axis: &V3, angle: f64) -> Self {
        let a = axis.normalized();
        let s = (angle / 2.0).sin();
        Quat {
            x: a.0[0] * s,
            y: a.0[1] * s,
            z: a.0[2] * s,
            w: (angle / 2.0).cos(),
        }
    }
    pub fn mul(&self, o: &Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
    pub fn normalized(&self) -> Quat {
        let l = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if l == 0.0 {
            return Quat::identity();
        }
        Quat {
            x: self.x / l,
            y: self.y / l,
            z: self.z / l,
            w: self.w / l,
        }
    }
    pub fn to_mat3(&self) -> Mat3 {
        let (x, y, z, w) = (self.x, self.y, self.z, self.w);
        Mat3 {
            cols: [
                V3::new(
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y + z * w),
                    2.0 * (x * z - y * w),
                ),
                V3::new(
                    2.0 * (x * y - z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z + x * w),
                ),
                V3::new(
                    2.0 * (x * z + y * w),
                    2.0 * (y * z - x * w),
                    1.0 - 2.0 * (x * x + y * y),
                ),
            ],
        }
    }
    /// Matrix -> quaternion, Blender's `mat3_normalized_to_quat`
    /// branch structure, with its canonicalisation (w >= 0).
    /// Indices below are in math convention M[row][col] =
    /// cols[col][row] (Blender's C arrays are column-major, so
    /// the source's mat[a][b] is cols[a][b] here — the difference
    /// terms are NOT symmetric under that swap; the pairing below
    /// is the validated one).
    pub fn from_mat3(m: &Mat3) -> Quat {
        let c = &m.cols;
        let (m00, m11, m22) = (c[0].0[0], c[1].0[1], c[2].0[2]);
        let trace = m00 + m11 + m22;
        let mut q: [f64; 4]; // w, x, y, z scratch in Blender order
        if trace > 0.0 {
            let s = 2.0 * (1.0 + trace).sqrt();
            q = [0.25 * s, 0.0, 0.0, 0.0];
            let si = 1.0 / s;
            q[1] = (c[1].0[2] - c[2].0[1]) * si;
            q[2] = (c[2].0[0] - c[0].0[2]) * si;
            q[3] = (c[0].0[1] - c[1].0[0]) * si;
        } else if m00 > m11 && m00 > m22 {
            let s = 2.0 * (1.0 + m00 - m11 - m22).sqrt();
            q = [0.0, 0.25 * s, 0.0, 0.0];
            let si = 1.0 / s;
            q[0] = (c[1].0[2] - c[2].0[1]) * si;
            q[2] = (c[1].0[0] + c[0].0[1]) * si;
            q[3] = (c[2].0[0] + c[0].0[2]) * si;
        } else if m11 > m22 {
            let s = 2.0 * (1.0 + m11 - m00 - m22).sqrt();
            q = [0.0, 0.0, 0.25 * s, 0.0];
            let si = 1.0 / s;
            q[0] = (c[2].0[0] - c[0].0[2]) * si;
            q[1] = (c[1].0[0] + c[0].0[1]) * si;
            q[3] = (c[2].0[1] + c[1].0[2]) * si;
        } else {
            let s = 2.0 * (1.0 + m22 - m00 - m11).sqrt();
            q = [0.0, 0.0, 0.0, 0.25 * s];
            let si = 1.0 / s;
            q[0] = (c[0].0[1] - c[1].0[0]) * si;
            q[1] = (c[2].0[0] + c[0].0[2]) * si;
            q[2] = (c[2].0[1] + c[1].0[2]) * si;
        }
        if q[0] < 0.0 {
            q = [-q[0], -q[1], -q[2], -q[3]];
        }
        Quat {
            x: q[1],
            y: q[2],
            z: q[3],
            w: q[0],
        }
        .normalized()
    }
}

pub fn gauss(x: f64, mu: f64, sig: f64) -> f64 {
    (-((x - mu) * (x - mu)) / (2.0 * sig * sig)).exp()
}

pub fn sstep(a: f64, b: f64, x: f64) -> f64 {
    if x <= a {
        return 0.0;
    }
    if x >= b {
        return 1.0;
    }
    let t = (x - a) / (b - a);
    t * t * (3.0 - 2.0 * t)
}

pub fn ang_norm(mut a: f64) -> f64 {
    while a > std::f64::consts::PI {
        a -= 2.0 * std::f64::consts::PI;
    }
    while a < -std::f64::consts::PI {
        a += 2.0 * std::f64::consts::PI;
    }
    a
}

/// Python's `round(x, n)` (round-half-even on the exact value),
/// via the decimal formatter, which also rounds half-even.
pub fn py_round(x: f64, n: u32) -> f64 {
    let s = format!("{:.*}", n as usize, x);
    s.parse::<f64>().unwrap_or(x)
}

/// sRGB -> linear, the builders' `_srgb2lin`.
pub fn srgb2lin(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quat_mat_roundtrip_all_branches() {
        // Covers the trace branch and all three diagonal branches
        // of from_mat3, plus the w >= 0 canonicalisation.
        let axes = [
            V3::new(1.0, 0.0, 0.0),
            V3::new(0.0, 1.0, 0.0),
            V3::new(0.0, 0.0, 1.0),
            V3::new(1.0, 1.0, 1.0).normalized(),
            V3::new(0.3, -0.8, 0.52).normalized(),
        ];
        for axis in axes {
            for ang in [0.1, 1.2, 2.4, 3.0, -2.9] {
                let q = Quat::from_axis_angle(&axis, ang);
                let q2 = Quat::from_mat3(&q.to_mat3());
                let d = (q.x * q2.x + q.y * q2.y + q.z * q2.z + q.w * q2.w).abs();
                assert!((1.0 - d) < 1e-12, "axis {axis:?} ang {ang}: dot {d}");
                assert!(q2.w >= 0.0);
            }
        }
    }
}
