//! The estate brick: parametric geometry, authored here.
//!
//! The source mechanism takes its brick as a *parameter* (any mesh,
//! referenced by object), so no seller geometry carries over. This
//! module authors the estate's 1×1 brick from the dimensions the
//! census measured on the shipped brick (LEGO-CENSUS.md §3, refined
//! by this build's own measurement — see LEGO.md): a body box and a
//! single central stud, in cell units at resolution 1, centred on
//! the placement origin in x/y, base at `base_z` above it.
//!
//! The body and the stud are each closed solids; they interpenetrate
//! at the stud's seat (no boolean is performed), which is invisible
//! in any render and keeps the authoring trivially auditable.

use std::f64::consts::TAU;
use std::fmt;

use crate::mesh::Mesh;

/// Brick dimensions, in cell units (resolution 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrickDims {
    /// Footprint width in cells (x).
    pub width_cells: f64,
    /// Footprint depth in cells (y).
    pub depth_cells: f64,
    /// Height of the body's base above the placement origin.
    pub base_z: f64,
    /// Height of the body's top face.
    pub body_top_z: f64,
    /// Height of the stud's top face.
    pub stud_top_z: f64,
    /// Stud radius.
    pub stud_radius: f64,
    /// Stud facet count.
    pub stud_segments: u32,
}

impl Default for BrickDims {
    /// The measured shipped brick: base 0.0516, body top 1.2668
    /// (body height 1.2152 ≈ the 1.21 stacking pitch), stud top
    /// 1.4696, stud radius 0.3071.
    fn default() -> Self {
        BrickDims {
            width_cells: 1.0,
            depth_cells: 1.0,
            base_z: 0.0516,
            body_top_z: 1.2668,
            stud_top_z: 1.4696,
            stud_radius: 0.3071,
            stud_segments: 24,
        }
    }
}

/// A brick-dimension contract violation, named.
#[derive(Debug, Clone, PartialEq)]
pub enum BrickError {
    /// A dimension is non-finite.
    NonFinite {
        /// Name of the offending field.
        field: &'static str,
    },
    /// Footprint or stud radius is not positive.
    NotPositive {
        /// Name of the offending field.
        field: &'static str,
    },
    /// The z ordering `base < body top < stud top` does not hold.
    ZOrder,
    /// Stud segment count outside `3..=4096`.
    SegmentsOutOfRange {
        /// The offending count.
        segments: u32,
    },
}

impl fmt::Display for BrickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrickError::NonFinite { field } => write!(f, "brick dimension {field} must be finite"),
            BrickError::NotPositive { field } => {
                write!(f, "brick dimension {field} must be positive")
            }
            BrickError::ZOrder => {
                write!(f, "brick z order must be base < body top < stud top")
            }
            BrickError::SegmentsOutOfRange { segments } => {
                write!(f, "stud segments {segments} outside 3..=4096")
            }
        }
    }
}

impl std::error::Error for BrickError {}

impl BrickDims {
    fn validate(&self) -> Result<(), BrickError> {
        for (field, value) in [
            ("width_cells", self.width_cells),
            ("depth_cells", self.depth_cells),
            ("base_z", self.base_z),
            ("body_top_z", self.body_top_z),
            ("stud_top_z", self.stud_top_z),
            ("stud_radius", self.stud_radius),
        ] {
            if !value.is_finite() {
                return Err(BrickError::NonFinite { field });
            }
        }
        for (field, value) in [
            ("width_cells", self.width_cells),
            ("depth_cells", self.depth_cells),
            ("stud_radius", self.stud_radius),
        ] {
            if value <= 0.0 {
                return Err(BrickError::NotPositive { field });
            }
        }
        if !(self.base_z < self.body_top_z && self.body_top_z < self.stud_top_z) {
            return Err(BrickError::ZOrder);
        }
        if !(3..=4096).contains(&self.stud_segments) {
            return Err(BrickError::SegmentsOutOfRange {
                segments: self.stud_segments,
            });
        }
        Ok(())
    }
}

/// Author the brick mesh for `dims`. Corner UVs are all `(0, 0)` —
/// the brick's own UV layout carries no mechanism; colour arrives
/// per placement, not per brick.
///
/// # Errors
/// The named [`BrickError`] for the first violated dimension rule.
pub fn brick_mesh(dims: &BrickDims) -> Result<Mesh, BrickError> {
    dims.validate()?;
    let hx = dims.width_cells / 2.0;
    let hy = dims.depth_cells / 2.0;
    let z0 = dims.base_z;
    let z1 = dims.body_top_z;
    let z2 = dims.stud_top_z;

    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();

    // Body box: 8 corners, 12 triangles, outward winding.
    let base = positions.len() as u32;
    positions.extend_from_slice(&[
        [-hx, -hy, z0],
        [hx, -hy, z0],
        [hx, hy, z0],
        [-hx, hy, z0],
        [-hx, -hy, z1],
        [hx, -hy, z1],
        [hx, hy, z1],
        [-hx, hy, z1],
    ]);
    for (a, b, c) in [
        (0, 2, 1),
        (0, 3, 2), // bottom
        (4, 5, 6),
        (4, 6, 7), // top
        (0, 1, 5),
        (0, 5, 4), // front (-y)
        (2, 3, 7),
        (2, 7, 6), // back (+y)
        (3, 0, 4),
        (3, 4, 7), // left (-x)
        (1, 2, 6),
        (1, 6, 5), // right (+x)
    ] {
        triangles.push([base + a, base + b, base + c]);
    }

    // Stud: side quads + top and bottom cap fans.
    let n = dims.stud_segments;
    let r = dims.stud_radius;
    let ring_base = positions.len() as u32;
    for i in 0..n {
        let theta = TAU * (i as f64) / (n as f64);
        positions.push([r * theta.cos(), r * theta.sin(), z1]);
    }
    for i in 0..n {
        let theta = TAU * (i as f64) / (n as f64);
        positions.push([r * theta.cos(), r * theta.sin(), z2]);
    }
    let bottom_centre = positions.len() as u32;
    positions.push([0.0, 0.0, z1]);
    let top_centre = positions.len() as u32;
    positions.push([0.0, 0.0, z2]);
    let bot = |i: u32| ring_base + (i % n);
    let top = |i: u32| ring_base + n + (i % n);
    for i in 0..n {
        let j = i + 1;
        // side
        triangles.push([bot(i), bot(j), top(j)]);
        triangles.push([bot(i), top(j), top(i)]);
        // top cap (+z)
        triangles.push([top_centre, top(i), top(j)]);
        // bottom cap (-z)
        triangles.push([bottom_centre, bot(j), bot(i)]);
    }

    let corner_uvs = vec![[0.0, 0.0]; 3 * triangles.len()];
    Ok(Mesh {
        positions,
        triangles,
        corner_uvs,
    })
}
