//! Procedural sci-fi panel generator — format `torogao-panelgen/1`.
//!
//! # Provenance
//!
//! The design was re-derived from the censused SciFi Panel Generator
//! asset (a Blender 3.04 Geometry Nodes file: 24 plane meshes, each
//! driven by one of 24 node trees S0..S23, plus 24 panel textures).
//! The census (RUN2-CENSUS-TOOLS-20261210.md §RUN2-X-SCP, plus this
//! lane's interface dump) established the panel grammar firsthand:
//! every tree is one repeated detail pass — Subdivide Mesh,
//! Distribute Points On Faces, Geometry Proximity + Noise Texture
//! shaping, Extrude Mesh, Scale Elements, Split Edges, Join Geometry —
//! and the 24 variants differ only in how many passes are stacked
//! (S0: 1 pass; S1..S12: 2 passes with extra extrude/scale stages;
//! S13..S23: two 2-pass recipes joined, 4 passes). The group interface
//! exposes only `Geometry`: every varying quantity is baked inside
//! the trees. No source code was executed or transcribed; the wrapper
//! Python was not read. No licence was recorded for the asset, so the
//! NO-LICENCE STANDARD posture applies and is recorded as-is.
//!
//! # Parameter model (estate re-derivation)
//!
//! The baked per-tree variation is re-expressed as named parameters:
//!
//! - `seed` — the noise/proximity randomness of the source passes,
//!   made explicit and contractual instead of baked per variant.
//! - `cells_across` — the Subdivide Mesh resolution analogue: the
//!   feature grid laid over the panel face.
//! - `detail_density` — the Distribute Points density analogue: the
//!   fraction of grid cells that carry a relief feature.
//! - `relief_height` — the Extrude Mesh offset analogue: the maximum
//!   feature height above the base slab.
//! - `taper` — the Scale Elements analogue: how far each feature's
//!   top face shrinks toward its centre (0 = straight walls).
//! - `detail_passes` — the stacked-pass count (censused families:
//!   1, 2, and 4). Later passes fill still-empty cells with smaller,
//!   lower features, as the source's stacked passes layer detail.
//!
//! # Deliberate divergences from the source
//!
//! - The source output is a subdivided plane whose un-extruded area
//!   has zero thickness. This generator emits a closed base slab
//!   (`base_thickness` > 0) so every output is a set of closed solids.
//! - Source passes stack detail on detail; here a grid cell claimed
//!   by an earlier pass is skipped by later passes, so feature
//!   footprints are disjoint by construction and no two solids
//!   interpenetrate. Layering is expressed through per-pass height
//!   falloff and footprint shrink instead.
//!
//! # Determinism contract (D-1397)
//!
//! Generation is a pure function of `PanelParams`. All randomness
//! comes from SplitMix64 streams seeded from `seed` and the pass
//! index; the per-cell draw order is fixed and independent of the
//! draw outcomes, so `serialize_canonical` is byte-identical across
//! runs and machines for identical parameters (twin-run identity).
//!
//! # Bounds
//!
//! Every parameter is range-checked before any allocation; see
//! `PanelParams::validate`. Output is bounded by the grid: at most
//! `cells_across * cells_down` features, each 8 vertices / 12
//! triangles, plus the 8 / 12 base slab.

#![forbid(unsafe_code)]

use std::fmt;

#[cfg(test)]
mod tests;

/// Widest panel width accepted, in panel units.
pub const WIDTH_MAX: f32 = 10_000.0;
/// Widest panel depth accepted, in panel units.
pub const DEPTH_MAX: f32 = 10_000.0;
/// Thickest base slab accepted, in panel units.
pub const BASE_THICKNESS_MAX: f32 = 100.0;
/// Tallest relief accepted, in panel units.
pub const RELIEF_HEIGHT_MAX: f32 = 100.0;
/// Most detail passes accepted (the censused families use 1, 2, 4).
pub const DETAIL_PASSES_MAX: u8 = 4;
/// Finest feature grid accepted, in cells across the panel width.
pub const CELLS_ACROSS_MAX: u32 = 64;
/// Finest feature grid accepted, in cells down the panel depth.
pub const CELLS_DOWN_MAX: u32 = 256;
/// Strongest taper accepted; the top face keeps at least 10% scale.
pub const TAPER_MAX: f32 = 0.9;

/// Named parameters of one panel generation. See the crate docs for
/// the mapping onto the censused design's node idiom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelParams {
    /// Seed for every pass's random stream.
    pub seed: u64,
    /// Panel width along x, in panel units. Range: (0, WIDTH_MAX].
    pub width: f32,
    /// Panel depth along y, in panel units. Range: (0, DEPTH_MAX].
    pub depth: f32,
    /// Base slab thickness along z. Range: (0, BASE_THICKNESS_MAX].
    pub base_thickness: f32,
    /// Maximum feature height above the slab. Range: [0, RELIEF_HEIGHT_MAX].
    pub relief_height: f32,
    /// Stacked detail passes. Range: 1..=DETAIL_PASSES_MAX.
    pub detail_passes: u8,
    /// Feature grid resolution across the width. Range: 1..=CELLS_ACROSS_MAX.
    pub cells_across: u32,
    /// Fraction of grid cells carrying a feature. Range: [0.0, 1.0].
    /// Monotone: for a fixed seed, raising it never removes a feature.
    pub detail_density: f32,
    /// Top-face shrink of each feature. Range: [0.0, TAPER_MAX].
    pub taper: f32,
}

impl PanelParams {
    /// A mid-range parameter set, handy as a starting point:
    /// 24 cells across, 2 passes, half the cells carrying relief.
    pub fn defaults() -> Self {
        PanelParams {
            seed: 1,
            width: 100.0,
            depth: 100.0,
            base_thickness: 2.0,
            relief_height: 6.0,
            detail_passes: 2,
            cells_across: 24,
            detail_density: 0.5,
            taper: 0.35,
        }
    }

    /// Grid rows down the depth, derived from `cells_across` and the
    /// panel aspect so cells stay near-square. Deterministic.
    pub fn cells_down(&self) -> u32 {
        let rows = (self.cells_across as f32 * self.depth / self.width).ceil();
        (rows as u32).clamp(1, CELLS_DOWN_MAX)
    }

    /// Range-check every parameter. Returns the first violation as a
    /// typed error with a stable code; leaves nothing allocated.
    pub fn validate(&self) -> Result<(), PanelError> {
        if !self.width.is_finite() || self.width <= 0.0 || self.width > WIDTH_MAX {
            return Err(PanelError::WidthOutOfRange);
        }
        if !self.depth.is_finite() || self.depth <= 0.0 || self.depth > DEPTH_MAX {
            return Err(PanelError::DepthOutOfRange);
        }
        if !self.base_thickness.is_finite()
            || self.base_thickness <= 0.0
            || self.base_thickness > BASE_THICKNESS_MAX
        {
            return Err(PanelError::BaseThicknessOutOfRange);
        }
        if !self.relief_height.is_finite()
            || self.relief_height < 0.0
            || self.relief_height > RELIEF_HEIGHT_MAX
        {
            return Err(PanelError::ReliefHeightOutOfRange);
        }
        if self.detail_passes == 0 || self.detail_passes > DETAIL_PASSES_MAX {
            return Err(PanelError::DetailPassesOutOfRange);
        }
        if self.cells_across == 0 || self.cells_across > CELLS_ACROSS_MAX {
            return Err(PanelError::CellsAcrossOutOfRange);
        }
        if !self.detail_density.is_finite()
            || self.detail_density < 0.0
            || self.detail_density > 1.0
        {
            return Err(PanelError::DetailDensityOutOfRange);
        }
        if !self.taper.is_finite() || self.taper < 0.0 || self.taper > TAPER_MAX {
            return Err(PanelError::TaperOutOfRange);
        }
        Ok(())
    }
}

/// A parameter rejection. Each variant carries a stable code so
/// callers can match failures without parsing message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelError {
    /// `width` outside (0, WIDTH_MAX] or non-finite.
    WidthOutOfRange,
    /// `depth` outside (0, DEPTH_MAX] or non-finite.
    DepthOutOfRange,
    /// `base_thickness` outside (0, BASE_THICKNESS_MAX] or non-finite.
    BaseThicknessOutOfRange,
    /// `relief_height` outside [0, RELIEF_HEIGHT_MAX] or non-finite.
    ReliefHeightOutOfRange,
    /// `detail_passes` outside 1..=DETAIL_PASSES_MAX.
    DetailPassesOutOfRange,
    /// `cells_across` outside 1..=CELLS_ACROSS_MAX.
    CellsAcrossOutOfRange,
    /// `detail_density` outside [0.0, 1.0] or non-finite.
    DetailDensityOutOfRange,
    /// `taper` outside [0.0, TAPER_MAX] or non-finite.
    TaperOutOfRange,
}

impl PanelError {
    /// Stable machine-readable code for this rejection.
    pub fn code(&self) -> &'static str {
        match self {
            PanelError::WidthOutOfRange => "TPG-WIDTH",
            PanelError::DepthOutOfRange => "TPG-DEPTH",
            PanelError::BaseThicknessOutOfRange => "TPG-BASE-THICKNESS",
            PanelError::ReliefHeightOutOfRange => "TPG-RELIEF-HEIGHT",
            PanelError::DetailPassesOutOfRange => "TPG-DETAIL-PASSES",
            PanelError::CellsAcrossOutOfRange => "TPG-CELLS-ACROSS",
            PanelError::DetailDensityOutOfRange => "TPG-DETAIL-DENSITY",
            PanelError::TaperOutOfRange => "TPG-TAPER",
        }
    }
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "panel parameter rejected [{}]", self.code())
    }
}

impl std::error::Error for PanelError {}

/// One generated panel: a base slab plus zero or more relief
/// features, each a closed solid. Solids never interpenetrate:
/// feature footprints are grid cells' interiors, hence disjoint.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelMesh {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
    solid_triangles: Vec<std::ops::Range<usize>>,
    solid_vertices: Vec<std::ops::Range<usize>>,
}

impl PanelMesh {
    /// Vertex positions, in construction order (slab first, then
    /// features in pass / row-major cell order).
    pub fn positions(&self) -> &[[f32; 3]] {
        &self.positions
    }

    /// Triangle indices into `positions`, grouped by solid.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Triangle-index range of each solid, in construction order.
    /// Solid 0 is the base slab; the rest are relief features.
    pub fn solid_triangles(&self) -> &[std::ops::Range<usize>] {
        &self.solid_triangles
    }

    /// Vertex range of each solid, parallel to `solid_triangles`.
    pub fn solid_vertices(&self) -> &[std::ops::Range<usize>] {
        &self.solid_vertices
    }

    /// Number of solids, including the base slab.
    pub fn solid_count(&self) -> usize {
        self.solid_triangles.len()
    }

    /// Number of relief features (solids minus the base slab).
    pub fn feature_count(&self) -> usize {
        self.solid_triangles.len() - 1
    }

    /// Highest z reached by any vertex.
    pub fn max_height(&self) -> f32 {
        self.positions.iter().map(|p| p[2]).fold(0.0f32, f32::max)
    }

    /// Canonical byte form: the format tag, then every position as
    /// little-endian f32 bits in order, then every triangle index as
    /// little-endian u32 in order. Byte-identical for identical
    /// parameters (the twin-run determinism check).
    pub fn serialize_canonical(&self) -> Vec<u8> {
        let mut bytes =
            Vec::with_capacity(20 + self.positions.len() * 12 + self.triangles.len() * 12);
        bytes.extend_from_slice(b"torogao-panelgen/1\n");
        bytes.extend_from_slice(&(self.positions.len() as u32).to_le_bytes());
        for p in &self.positions {
            for component in p {
                bytes.extend_from_slice(&component.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&(self.triangles.len() as u32).to_le_bytes());
        for t in &self.triangles {
            for index in t {
                bytes.extend_from_slice(&index.to_le_bytes());
            }
        }
        bytes
    }
}

/// SplitMix64 stream: small, fast, and identical on every platform,
/// which is what the determinism contract needs.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform draw in [0.0, 1.0) with 24-bit resolution.
    fn next_unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Geometry of one closed box frustum: centred at (cx, cy) in plan,
/// bottom half-extents (hx, hy) at z0, top half-extents scaled by
/// `top_scale` at z1.
struct FrustumSpec {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    z0: f32,
    z1: f32,
    top_scale: f32,
}

/// Push one closed box frustum (8 vertices, 12 triangles, outward
/// winding) described by `spec`.
fn push_frustum(positions: &mut Vec<[f32; 3]>, triangles: &mut Vec<[u32; 3]>, spec: &FrustumSpec) {
    let (cx, cy, hx, hy) = (spec.cx, spec.cy, spec.hx, spec.hy);
    let (z0, z1) = (spec.z0, spec.z1);
    let base = positions.len() as u32;
    let tx = hx * spec.top_scale;
    let ty = hy * spec.top_scale;
    let corners: [[f32; 3]; 8] = [
        [cx - hx, cy - hy, z0],
        [cx + hx, cy - hy, z0],
        [cx + hx, cy + hy, z0],
        [cx - hx, cy + hy, z0],
        [cx - tx, cy - ty, z1],
        [cx + tx, cy - ty, z1],
        [cx + tx, cy + ty, z1],
        [cx - tx, cy + ty, z1],
    ];
    positions.extend_from_slice(&corners);
    let faces: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2], // bottom (-z)
        [4, 5, 6],
        [4, 6, 7], // top (+z)
        [0, 1, 5],
        [0, 5, 4], // -y side
        [1, 2, 6],
        [1, 6, 5], // +x side
        [2, 3, 7],
        [2, 7, 6], // +y side
        [3, 0, 4],
        [3, 4, 7], // -x side
    ];
    for face in faces {
        triangles.push([base + face[0], base + face[1], base + face[2]]);
    }
}

/// Accumulates the solids of one panel, recording each solid's
/// triangle and vertex ranges as it is pushed.
struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
    solid_triangles: Vec<std::ops::Range<usize>>,
    solid_vertices: Vec<std::ops::Range<usize>>,
}

impl MeshBuilder {
    fn new(solid_capacity: usize) -> Self {
        MeshBuilder {
            positions: Vec::with_capacity(8 * solid_capacity),
            triangles: Vec::with_capacity(12 * solid_capacity),
            solid_triangles: Vec::with_capacity(solid_capacity),
            solid_vertices: Vec::with_capacity(solid_capacity),
        }
    }

    fn push_solid(&mut self, spec: &FrustumSpec) {
        let tri_start = self.triangles.len();
        let vert_start = self.positions.len();
        push_frustum(&mut self.positions, &mut self.triangles, spec);
        self.solid_triangles.push(tri_start..self.triangles.len());
        self.solid_vertices.push(vert_start..self.positions.len());
    }

    fn finish(self) -> PanelMesh {
        PanelMesh {
            positions: self.positions,
            triangles: self.triangles,
            solid_triangles: self.solid_triangles,
            solid_vertices: self.solid_vertices,
        }
    }
}

/// Generate one panel from named parameters + a seed.
///
/// Validates first (a rejection allocates nothing), then builds the
/// base slab and the detail passes. Deterministic: see crate docs.
pub fn generate(params: &PanelParams) -> Result<PanelMesh, PanelError> {
    params.validate()?;
    let cells_across = params.cells_across as usize;
    let cells_down = params.cells_down() as usize;
    // Upper bound on features is the cell count; reserve exactly the
    // slab + that bound so the build never reallocates mid-stream.
    let mut builder = MeshBuilder::new(cells_across * cells_down + 1);

    // Solid 0: the base slab, a straight-walled box.
    builder.push_solid(&FrustumSpec {
        cx: 0.0,
        cy: 0.0,
        hx: params.width / 2.0,
        hy: params.depth / 2.0,
        z0: 0.0,
        z1: params.base_thickness,
        top_scale: 1.0,
    });

    if params.relief_height > 0.0 {
        build_passes(params, cells_across, cells_down, &mut builder);
    }

    Ok(builder.finish())
}

/// The stacked detail passes. A cell claimed by an earlier pass is
/// skipped by later passes (draws still consumed, in fixed order),
/// which keeps every feature footprint inside its own cell.
fn build_passes(
    params: &PanelParams,
    cells_across: usize,
    cells_down: usize,
    builder: &mut MeshBuilder,
) {
    let cell_x = params.width / cells_across as f32;
    let cell_y = params.depth / cells_down as f32;
    let mut claimed = vec![false; cells_across * cells_down];
    for pass in 0..params.detail_passes {
        let pass_seed = params
            .seed
            .wrapping_add(0x9E37_79B9_7F4A_7C15u64.wrapping_mul(pass as u64 + 1));
        let mut rng = SplitMix64::new(pass_seed);
        let height_falloff = 1.0 / (1.0 + 0.6 * pass as f32);
        let footprint_shrink = 0.78f32.powi(pass as i32);
        for row in 0..cells_down {
            for col in 0..cells_across {
                // Fixed draw order per cell, independent of outcome:
                // this is what makes density monotone for a fixed seed.
                let u_present = rng.next_unit();
                let u_jx = rng.next_unit();
                let u_jy = rng.next_unit();
                let u_w = rng.next_unit();
                let u_d = rng.next_unit();
                let u_h = rng.next_unit();
                let cell = row * cells_across + col;
                if claimed[cell] || u_present >= params.detail_density {
                    continue;
                }
                claimed[cell] = true;
                let half_w = cell_x * (0.35 + 0.55 * u_w) * footprint_shrink / 2.0;
                let half_d = cell_y * (0.35 + 0.55 * u_d) * footprint_shrink / 2.0;
                let cx = -params.width / 2.0
                    + (col as f32 + 0.5) * cell_x
                    + (u_jx - 0.5) * (cell_x - 2.0 * half_w);
                let cy = -params.depth / 2.0
                    + (row as f32 + 0.5) * cell_y
                    + (u_jy - 0.5) * (cell_y - 2.0 * half_d);
                let height = params.relief_height * height_falloff * (0.25 + 0.75 * u_h);
                builder.push_solid(&FrustumSpec {
                    cx,
                    cy,
                    hx: half_w,
                    hy: half_d,
                    z0: params.base_thickness,
                    z1: params.base_thickness + height,
                    top_scale: 1.0 - params.taper,
                });
            }
        }
    }
}
