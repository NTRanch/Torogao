//! Mesh / curve data model for native Geometry Nodes evaluation (GN
//! evaluation programme, stage S1).
//!
//! The shapes mirror Blender's own evaluated-mesh arrays, because the
//! landed export stage (`export::ExportMesh`) consumes exactly those
//! shapes: vertex positions, per-poly (loop_start, loop_total), the
//! vertex index of every loop, and one corner normal per loop. Face
//! `smooth` flags are carried alongside: they are part of the evaluated
//! mesh Blender hands the normal computation (GN primitives are flat,
//! Curve to Mesh side faces are smooth), so corner normals cannot be
//! derived without them.
//!
//! Curves are represented minimally — an evaluated point list plus a
//! cyclic flag and an optional per-end radius scale — which is all the
//! S1 word layer (line / circle profiles through Curve to Mesh) needs.
//! Later stages extend this type; nothing here precludes splines.

/// One polygon: a run of loops plus its smooth-shading flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poly {
    pub loop_start: u32,
    pub loop_total: u32,
    pub smooth: bool,
}

/// An evaluated mesh in Blender array order.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub verts: Vec<[f32; 3]>,
    pub polys: Vec<Poly>,
    pub loops: Vec<u32>,
}

impl Mesh {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one polygon over the given vertex indices; returns the
    /// poly index. Loop order is the caller's ring order.
    pub fn push_poly(&mut self, ring: &[u32], smooth: bool) -> usize {
        let start = self.loops.len() as u32;
        self.loops.extend_from_slice(ring);
        self.polys.push(Poly {
            loop_start: start,
            loop_total: ring.len() as u32,
            smooth,
        });
        self.polys.len() - 1
    }

    /// The vertex ring of one polygon, in loop order.
    pub fn ring(&self, poly: usize) -> &[u32] {
        let p = &self.polys[poly];
        &self.loops[p.loop_start as usize..(p.loop_start + p.loop_total) as usize]
    }

    /// Append `other` after this mesh, offsetting its loop indices
    /// (Join Geometry's evaluated result: plain concatenation in input
    /// order, no welding).
    pub fn join_append(&mut self, other: &Mesh) {
        let base = self.verts.len() as u32;
        self.verts.extend_from_slice(&other.verts);
        for p in &other.polys {
            let start = self.loops.len() as u32;
            let s = p.loop_start as usize;
            self.loops
                .extend(other.loops[s..s + p.loop_total as usize].iter().map(|&v| v + base));
            self.polys.push(Poly {
                loop_start: start,
                loop_total: p.loop_total,
                smooth: p.smooth,
            });
        }
    }
}

/// An evaluated curve: points in evaluation order. `radius` carries a
/// Set Curve Radius field reduced to its two endpoint values, which is
/// exact for the two-point line curves the S1 cone(along=) graph uses
/// (Spline Parameter factor is 0 at the start point, 1 at the end).
#[derive(Clone, Debug)]
pub struct Curve {
    pub points: Vec<[f32; 3]>,
    pub cyclic: bool,
    pub radius: Option<(f32, f32)>,
}

impl Curve {
    pub fn line(start: [f32; 3], end: [f32; 3]) -> Self {
        Curve {
            points: vec![start, end],
            cyclic: false,
            radius: None,
        }
    }
    pub fn circle(points: Vec<[f32; 3]>) -> Self {
        Curve {
            points,
            cyclic: true,
            radius: None,
        }
    }
}
