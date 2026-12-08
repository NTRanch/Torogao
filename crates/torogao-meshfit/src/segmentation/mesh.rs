//! Triangle mesh + the canonical-bytes identity of `partmap/1` §2.

use crate::segmentation::sha256::sha256_hex;

#[derive(Debug, Clone)]
pub struct Mesh {
    /// Vertex positions, reader order (all primitives concatenated).
    pub positions: Vec<[f32; 3]>,
    /// Triangle vertex indices, face order (see PARTMAP-CONTRACT §2).
    pub faces: Vec<[u32; 3]>,
}

impl Mesh {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }
    pub fn vertex(&self, i: u32) -> [f64; 3] {
        let p = self.positions[i as usize];
        [p[0] as f64, p[1] as f64, p[2] as f64]
    }
    pub fn face_centroid(&self, f: usize) -> [f64; 3] {
        let t = self.faces[f];
        let (a, b, c) = (self.vertex(t[0]), self.vertex(t[1]), self.vertex(t[2]));
        [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ]
    }
    /// Unnormalised face normal (cross product); zero for degenerate faces.
    pub fn face_normal_raw(&self, f: usize) -> [f64; 3] {
        let t = self.faces[f];
        let (a, b, c) = (self.vertex(t[0]), self.vertex(t[1]), self.vertex(t[2]));
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    }
    pub fn face_normal(&self, f: usize) -> [f64; 3] {
        let n = self.face_normal_raw(f);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l > 0.0 {
            [n[0] / l, n[1] / l, n[2] / l]
        } else {
            [0.0, 0.0, 0.0]
        }
    }
    pub fn bbox(&self) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] as f64);
                hi[k] = hi[k].max(p[k] as f64);
            }
        }
        (lo, hi)
    }
    pub fn diag(&self) -> f64 {
        let (lo, hi) = self.bbox();
        ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
    }
    /// `partmap/1` §2 canonical bytes: positions as LE f32 in reader
    /// order, then face indices as LE u32 in face order.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.positions.len() * 12 + self.faces.len() * 12);
        for p in &self.positions {
            for c in p {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for f in &self.faces {
            for i in f {
                out.extend_from_slice(&i.to_le_bytes());
            }
        }
        out
    }
    /// `sha256:<hex>` mesh identifier of `partmap/1` §1.
    pub fn id(&self) -> String {
        format!("sha256:{}", sha256_hex(&self.canonical_bytes()))
    }
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn norm(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0; 3]
    }
}
pub fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
