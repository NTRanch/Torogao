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
    /// The mesh's edge array, where a stage's output order is part of
    /// the next stage's behaviour: Fill Curve emits the CDT edge
    /// array (Extrude Mesh walks it in array order), and Curve to
    /// Mesh's wire form emits the consecutive pairs of its splines.
    /// Every other producer leaves this empty; consumers that need
    /// edges (Extrude Mesh) require it.
    pub edges: Vec<[u32; 2]>,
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
        if base == 0 {
            self.edges = other.edges.to_vec();
        } else if !self.edges.is_empty() && !other.edges.is_empty() {
            self.edges
                .extend(other.edges.iter().map(|&[a, b]| [a + base, b + base]));
        } else {
            self.edges.clear();
        }
    }
}

/// One evaluated spline of a curve: points in evaluation order.
/// `radius` carries a Set Curve Radius field reduced to its two
/// endpoint values, which is exact for the two-point line curves the
/// S1 cone(along=) graph uses (Spline Parameter factor is 0 at the
/// start point, 1 at the end).
#[derive(Clone, Debug)]
pub struct CurveSpline {
    pub points: Vec<[f32; 3]>,
    pub cyclic: bool,
    pub radius: Option<(f32, f32)>,
}

/// An evaluated curve: one or more splines (Join Geometry of curves
/// concatenates the inputs' splines, in input order).
#[derive(Clone, Debug)]
pub struct Curve {
    pub splines: Vec<CurveSpline>,
}

impl Curve {
    pub fn single(points: Vec<[f32; 3]>, cyclic: bool) -> Self {
        Curve {
            splines: vec![CurveSpline {
                points,
                cyclic,
                radius: None,
            }],
        }
    }
    pub fn line(start: [f32; 3], end: [f32; 3]) -> Self {
        Curve::single(vec![start, end], false)
    }
    pub fn circle(points: Vec<[f32; 3]>) -> Self {
        Curve::single(points, true)
    }
    /// The curve's only spline (the single-spline producers and
    /// consumers: lines, circles, Beziers, evaluated splines).
    pub fn spline(&self) -> &CurveSpline {
        assert_eq!(self.splines.len(), 1, "expected a single-spline curve");
        &self.splines[0]
    }
}
