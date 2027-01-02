//! Small linear-algebra surface shared by the pure modules.
//!
//! `Mat4` is **column-major** (`m[col * 4 + row]`), matching the
//! 3D-tiles input convention of record (BLOSM-READ §6.4): tileset
//! transform arrays arrive column-major and accumulate in that order.

/// A 3D point/vector in metres (frame depends on the caller).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl V3 {
    // Named methods rather than operator traits: the estate math
    // style (cf. torogao-render3d's V3) keeps arithmetic explicit
    // at call sites.
    #![allow(clippy::should_implement_trait)]

    pub const ZERO: V3 = V3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub fn new(x: f64, y: f64, z: f64) -> V3 {
        V3 { x, y, z }
    }

    pub fn add(self, other: V3) -> V3 {
        V3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    pub fn sub(self, other: V3) -> V3 {
        V3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub fn scale(self, factor: f64) -> V3 {
        V3::new(self.x * factor, self.y * factor, self.z * factor)
    }

    pub fn dot(self, other: V3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: V3) -> V3 {
        V3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }
}

/// A 4x4 matrix, column-major storage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    pub m: [f64; 16],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 {
        m: [
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ],
    };

    /// Build from a column-major array (the tileset wire order).
    pub fn from_column_major(m: [f64; 16]) -> Mat4 {
        Mat4 { m }
    }

    pub fn translation(t: V3) -> Mat4 {
        let mut out = Mat4::IDENTITY;
        out.m[12] = t.x;
        out.m[13] = t.y;
        out.m[14] = t.z;
        out
    }

    pub fn rotation_x(angle_rad: f64) -> Mat4 {
        let (s, c) = angle_rad.sin_cos();
        Mat4 {
            m: [
                1.0, 0.0, 0.0, 0.0, //
                0.0, c, s, 0.0, //
                0.0, -s, c, 0.0, //
                0.0, 0.0, 0.0, 1.0,
            ],
        }
    }

    pub fn rotation_z(angle_rad: f64) -> Mat4 {
        let (s, c) = angle_rad.sin_cos();
        Mat4 {
            m: [
                c, s, 0.0, 0.0, //
                -s, c, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0, //
                0.0, 0.0, 0.0, 1.0,
            ],
        }
    }

    /// `self * other` (apply `other` first, then `self`).
    pub fn multiply(self, other: Mat4) -> Mat4 {
        let mut out = [0.0f64; 16];
        for col in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += self.m[k * 4 + row] * other.m[col * 4 + k];
                }
                out[col * 4 + row] = sum;
            }
        }
        Mat4 { m: out }
    }

    /// Transform a point (w = 1, with perspective divide guarded).
    pub fn transform_point(self, p: V3) -> V3 {
        let x = self.m[0] * p.x + self.m[4] * p.y + self.m[8] * p.z + self.m[12];
        let y = self.m[1] * p.x + self.m[5] * p.y + self.m[9] * p.z + self.m[13];
        let z = self.m[2] * p.x + self.m[6] * p.y + self.m[10] * p.z + self.m[14];
        let w = self.m[3] * p.x + self.m[7] * p.y + self.m[11] * p.z + self.m[15];
        assert!(w != 0.0, "transform_point: homogeneous w is zero");
        if w != 1.0 {
            V3::new(x / w, y / w, z / w)
        } else {
            V3::new(x, y, z)
        }
    }

    /// Transform a direction (w = 0, no translation).
    pub fn transform_vector(self, v: V3) -> V3 {
        V3::new(
            self.m[0] * v.x + self.m[4] * v.y + self.m[8] * v.z,
            self.m[1] * v.x + self.m[5] * v.y + self.m[9] * v.z,
            self.m[2] * v.x + self.m[6] * v.y + self.m[10] * v.z,
        )
    }

    pub fn translation_part(self) -> V3 {
        V3::new(self.m[12], self.m[13], self.m[14])
    }
}
