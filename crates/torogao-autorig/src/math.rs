//! Minimal deterministic 3D math (column-major Mat4, unit quaternions).
//! No external math crate: the workspace does not carry one for this
//! surface, and every operation here is a fixed sequence of f32 ops.

pub type V3 = [f32; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn norm(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-12 {
        scale(a, 1.0 / l)
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// Distance from point `p` to segment `a..b`, and the closest point.
pub fn segment_distance(p: V3, a: V3, b: V3) -> f32 {
    let ab = sub(b, a);
    let denom = dot(ab, ab);
    let t = if denom > 1e-12 {
        (dot(sub(p, a), ab) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let c = add(a, scale(ab, t));
    len(sub(p, c))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Quat = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };
    pub fn axis_angle(axis: V3, radians: f32) -> Quat {
        let a = norm(axis);
        let s = (radians * 0.5).sin();
        Quat {
            x: a[0] * s,
            y: a[1] * s,
            z: a[2] * s,
            w: (radians * 0.5).cos(),
        }
    }
    /// Euler angles (x, y, z) in radians, applied as R = Rz * Ry * Rx.
    pub fn euler(x: f32, y: f32, z: f32) -> Quat {
        let qx = Quat::axis_angle([1.0, 0.0, 0.0], x);
        let qy = Quat::axis_angle([0.0, 1.0, 0.0], y);
        let qz = Quat::axis_angle([0.0, 0.0, 1.0], z);
        qz.compose(qy).compose(qx)
    }
    pub fn compose(self, o: Quat) -> Quat {
        Quat {
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        }
    }
    pub fn rotate(self, v: V3) -> V3 {
        // v' = q v q*
        let qv = [self.x, self.y, self.z];
        let t = scale(
            [
                qv[1] * v[2] - qv[2] * v[1],
                qv[2] * v[0] - qv[0] * v[2],
                qv[0] * v[1] - qv[1] * v[0],
            ],
            2.0,
        );
        add(
            v,
            add(
                scale(t, self.w),
                [
                    qv[1] * t[2] - qv[2] * t[1],
                    qv[2] * t[0] - qv[0] * t[2],
                    qv[0] * t[1] - qv[1] * t[0],
                ],
            ),
        )
    }
}

/// Column-major 4x4 matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4([
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]);
    pub fn translation(t: V3) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[12] = t[0];
        m.0[13] = t[1];
        m.0[14] = t[2];
        m
    }
    pub fn from_quat(q: Quat) -> Mat4 {
        let (x, y, z, w) = (q.x, q.y, q.z, q.w);
        Mat4([
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + z * w),
            2.0 * (x * z - y * w),
            0.0,
            2.0 * (x * y - z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + x * w),
            0.0,
            2.0 * (x * z + y * w),
            2.0 * (y * z - x * w),
            1.0 - 2.0 * (x * x + y * y),
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ])
    }
    pub fn compose(self, o: Mat4) -> Mat4 {
        let mut r = [0.0f32; 16];
        for c in 0..4 {
            for row in 0..4 {
                let mut s = 0.0f32;
                for k in 0..4 {
                    s += self.0[k * 4 + row] * o.0[c * 4 + k];
                }
                r[c * 4 + row] = s;
            }
        }
        Mat4(r)
    }
    pub fn transform_point(self, p: V3) -> V3 {
        let m = &self.0;
        [
            m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
            m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
            m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
        ]
    }
}
