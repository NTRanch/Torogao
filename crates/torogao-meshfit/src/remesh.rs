//! Remesh stage — route C with the sheet-split.
//!
//! The stage the character-finish programme was blocked on,
//! built on the route-C line the remesh route spike measured
//! (spike record §P7 stage-build contract; Owner ruling
//! 2026-12-12, Decision 9): naive surface nets over a
//! flood-filled occupancy field with a morphological close for
//! classification — in-tree, deterministic, seconds per asset.
//! Routes A (Blender voxel) and B (MeshLab chain) are closed
//! on the spike's evidence and are not revisited here.
//!
//! The spike's confirmed cause shapes the stage: a TRELLIS
//! donor's silhouette and surface are dominated by SHEET
//! structures (hair mass, sheet clothing — 5.75 m² of surface
//! on a 0.047 m³ figure), and every occupancy route replaces
//! sheets with a solid approximation whose fidelity caps at
//! M1 ≈ 0.82 against the 0.90 bar. The stage therefore splits
//! the donor into two classes before it remeshes anything:
//!
//! - **Body** — the donor's thick solid. A cell belongs to the
//!   body solid when the occupancy solid, opened by
//!   reconstruction (erode to a thickness core, then geodesically
//!   dilate back through the solid), still contains it; sheets
//!   are thinner than the core and do not survive the opening.
//!   The body solid is remeshed with surface nets and gated on
//!   the finish bars (topology, M1, Chamfer) against the
//!   donor's own body class.
//! - **Sheet** — every donor face that does not lie on the body
//!   solid's boundary: the sheets proper plus non-boundary
//!   residue (e.g. head surface occluded inside the hair
//!   volume). Sheet faces are carried through VERBATIM —
//!   original positions, original indices — split into
//!   edge-connected components, and gated on preservation
//!   (area retention, component census, face accounting),
//!   never on the body's topology/fidelity bars.
//!
//! Cures and refinements built in:
//! (a) the surface-nets non-manifold residue — an output edge
//! carries four quads exactly when the grid face between its
//! two cubes has a checkerboard sign pattern, so the stage
//! eliminates checkerboard faces in the node field (flipping
//! the least-certain corner, the one with the smallest
//! |field|; simultaneous passes first, then a locked
//! sequential sweep for the frustrated configurations the
//! passes oscillate on) before extraction, and cures any
//! degenerate faces the extraction still emits by guarded
//! edge collapse;
//! (b) the census degenerate criterion is reconciled in
//! [`crate::census`] (P0 of the stage build): degeneracy is a
//! dimensionless shape test, not an absolute area floor.
//!
//! A third refinement — replacing the node field's estimated
//! magnitudes near the surface with exact distances to the
//! donor's triangles — was tried and WITHDRAWN on measured
//! evidence (stage record, 2026-12-12): it produced no
//! improvement in the body's exact Chamfer on the frozen
//! donor (p50 3.32 mm vs 3.34 mm without) and broke the cube
//! control (exact-tie distances at aligned geometry emitted
//! 78 degenerate faces). The vote/layer field stands.
//!
//! Determinism: every pass iterates in index order, no hash-map
//! iteration order reaches the output, and twin runs over the
//! same input produce byte-identical GLBs (the stage's M5
//! discipline, inherited from the spike harness).
//!
//! Bounds: the grid is capped at [`CELLS_MAX`] cells; the cure
//! loops carry named step caps and refuse (by report, never by
//! silent truncation) when a cap is exhausted.

use std::collections::{HashMap, VecDeque};

use serde::Serialize;
use serde_json::json;

use crate::census::{PartCensus, census_primitive, face_is_degenerate};
use crate::error::{MeshfitError, Result};
use crate::geom::{self, PrimitiveData};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::measure::{self, ChamferMeasurement, IdentityMeasurement};

/// Grid cell cap, carried from the spike's DESIGN bound at
/// 300M and raised to 600M by the Charakuru G2 lane
/// (2026-12-25): the quad retopo stage's 100,000-face budget
/// on the TRELLIS.2 donor of record (surface area ≈0.153 m²
/// in a near-unit AABB) solves to a ≈1.24 mm cell and a
/// 523,102,866-cell grid, which the spike bound refused.
/// The cap's purpose is unchanged — a hard bound on the
/// field arrays' allocation (≈5.3 GiB at 523M cells across
/// the class/vote/layer/field arrays) — and broker admission
/// governs the machine-level memory budget, as before.
pub const CELLS_MAX: u64 = 600_000_000;

/// Field bias: keeps node values off exact zero so edge
/// crossings are always well-defined.
const FIELD_EPSILON: f32 = 1e-6;

/// A solid cell is body CORE when its thickness — the BFS
/// distance, in cells, to the nearest outside cell, travelling
/// through solid cells only — reaches this many cells. At the
/// stage's 2.4 mm cell this is a local solid thickness of
/// roughly 5 cells ≈ 12 mm: torso, limbs and fingers carry a
/// core; sheet slabs (≤ 3 cells after the close) do not.
pub const BODY_CORE_THICKNESS_CELLS: u16 = 3;

/// Geodesic reconstruction radius, in cells: the body solid is
/// every solid cell within this many solid-steps of a core
/// cell. Restores the body's skin (a skin cell sits ≤ 2 steps
/// from the core through the solid) while excluding sheet
/// cells, whose shortest solid path to the core runs through
/// the skin and out — 3 steps or more.
pub const BODY_RECONSTRUCTION_CELLS: u16 = 2;

/// Cap on checkerboard-elimination passes over the node field.
const CHECKERBOARD_PASSES_MAX: usize = 64;

/// Cap on sign flips in the locked sequential checkerboard
/// sweep (each flip locks its corner, so the sweep also
/// terminates on its own when no alternating quad has an
/// unlocked corner; the cap is the belt to that brace).
const CHECKERBOARD_SWEEP_FLIPS_MAX: usize = 200_000;

/// Cap on guarded edge collapses in the degenerate cure.
const COLLAPSE_STEPS_MAX: usize = 512;

pub(crate) const CLASS_UNKNOWN: u8 = 0;
pub(crate) const CLASS_SURFACE: u8 = 1;
pub(crate) const CLASS_OUTSIDE: u8 = 2;
pub(crate) const CLASS_INSIDE: u8 = 3;

/// Stage options. Cell size is the one physical parameter;
/// the sheet-split thresholds are the named constants above.
#[derive(Debug, Clone, Copy)]
pub struct RemeshOptions {
    /// Grid cell size, metres.
    pub cell_m: f32,
    /// Morphological close for classification (the spike's
    /// proven component for sheet-soup donors). Always on in
    /// the stage's gated runs; the flag exists so the cure
    /// evidence can name the plain field when it is measured.
    pub close: bool,
}

/// One geometry subset: positions plus triangle indices into
/// them. The stage's body, the donor's two classes, and each
/// carried sheet component are all this shape.
#[derive(Debug, Clone)]
pub struct SubsetMesh {
    /// Vertex positions (world frame).
    pub positions: Vec<[f32; 3]>,
    /// Triangle indices, triples.
    pub indices: Vec<u32>,
}

impl SubsetMesh {
    fn as_primitive(&self) -> PrimitiveData {
        PrimitiveData {
            positions: self.positions.clone(),
            normals: None,
            uvs: None,
            indices: self.indices.clone(),
            joints: None,
            weights: None,
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }

    /// Census of this subset under the reconciled instrument.
    pub fn census(&self, name: &str) -> PartCensus {
        census_primitive(name, &self.as_primitive())
    }
}

/// Sheet-class preservation metrics (P2 gates): the carried
/// sheet class against the donor's sheet class, both measured
/// from the geometry, never asserted from the construction.
#[derive(Debug, Clone, Serialize)]
pub struct SheetMetrics {
    /// Donor faces classified sheet (incl. interior residue).
    pub donor_sheet_faces: usize,
    /// Donor faces classified sheet that lie inside the body
    /// volume rather than on a free sheet (accounting split;
    /// carried identically).
    pub donor_sheet_faces_interior: usize,
    /// Sheet faces present in the carried output.
    pub carried_faces: usize,
    /// Donor sheet faces missing from the carried output.
    pub lost_faces: usize,
    /// Edge-connected components in the donor's sheet class.
    pub donor_components: usize,
    /// Edge-connected components in the carried sheet class.
    pub carried_components: usize,
    /// Total surface area of the donor's sheet class, m².
    pub donor_area_m2: f64,
    /// Total surface area of the carried sheet class, m².
    pub carried_area_m2: f64,
    /// carried / donor area.
    pub area_retention: f64,
}

/// The stage's measured report. Every number is an instrument
/// output (census, M1, M2) or a counted stage statistic.
#[derive(Debug, Clone, Serialize)]
pub struct StageReport {
    /// Grid cell size, metres.
    pub cell_m: f32,
    /// Total grid cells.
    pub grid_cells: usize,
    /// Cells the donor's triangles rasterize into.
    pub surface_cells: usize,
    /// Cells classified inside (post-close field).
    pub inside_cells: usize,
    /// Cells in the body core (thickness ≥ the core threshold).
    pub core_cells: usize,
    /// Cells in the reconstructed body solid.
    pub body_solid_cells: usize,
    /// Donor faces classified body.
    pub donor_body_faces: usize,
    /// Donor faces classified sheet (incl. interior residue).
    pub donor_sheet_faces: usize,
    /// Checkerboard sign flips applied to the body field.
    pub body_sign_flips: usize,
    /// Checkerboard sign flips applied to the whole-donor field.
    pub whole_sign_flips: usize,
    /// Elimination passes run on the body field.
    pub body_checkerboard_passes: usize,
    /// Elimination passes run on the whole-donor field.
    pub whole_checkerboard_passes: usize,
    /// Alternating quads remaining in the body field at exit.
    pub body_checkerboards_remaining: usize,
    /// Alternating quads remaining in the whole field at exit.
    pub whole_checkerboards_remaining: usize,
    /// Grid sites [axis, i, j, k] of the first remaining
    /// alternating quads in the body field (diagnosis).
    pub body_checkerboard_sites: Vec<[usize; 4]>,
    /// Grid sites of the first remaining alternating quads in
    /// the whole-donor field (diagnosis).
    pub whole_checkerboard_sites: Vec<[usize; 4]>,
    /// Locked-sweep flips applied to the body field.
    pub body_sweep_flips: usize,
    /// Locked-sweep flips applied to the whole-donor field.
    pub whole_sweep_flips: usize,
    /// Quads the body sweep left stuck (all corners locked).
    pub body_stuck_quads: usize,
    /// Quads the whole-field sweep left stuck.
    pub whole_stuck_quads: usize,
    /// Guarded edge collapses in the body cure.
    pub body_collapses: usize,
    /// Guarded edge collapses in the whole-donor cure.
    pub whole_collapses: usize,
    /// Census of the remeshed body BEFORE the degenerate cure.
    pub body_census_precure: PartCensus,
    /// Census of the remeshed body after the cure (the P3 gate).
    pub body_census: PartCensus,
    /// Census of the whole-donor remesh after the cure (P1 gate).
    pub whole_census: PartCensus,
    /// Sheet preservation metrics (P2 gates).
    pub sheet: SheetMetrics,
    /// M1 identity of the remeshed body vs the donor body class.
    pub body_m1_front: f32,
    /// M1 side view.
    pub body_m1_side: f32,
    /// M1 back view.
    pub body_m1_back: f32,
    /// M2 Chamfer of the remeshed body vs the donor body class.
    pub body_chamfer_mean_mm: f64,
    /// M2 Chamfer p95 (the gated figure), mm.
    pub body_chamfer_p95_mm: f64,
    /// M2 forward mean (body → donor body), mm.
    pub body_chamfer_forward_mean_mm: f64,
    /// M2 reverse mean (donor body → body), mm.
    pub body_chamfer_reverse_mean_mm: f64,
}

/// Everything the stage emits.
pub struct StageOutput {
    /// The remeshed body (world frame).
    pub body: SubsetMesh,
    /// The whole-donor remesh, cured (the P1 artefact).
    pub whole: SubsetMesh,
    /// The donor's body class (the P3 reference).
    pub donor_body: SubsetMesh,
    /// The carried sheet class, one subset per component.
    pub sheet_parts: Vec<SubsetMesh>,
    /// The measured report.
    pub report: StageReport,
}

/// Grid geometry: origin (world), cell size, cell dims.
/// Shared with [`crate::quadretopo`], which builds its field
/// through the same construction so the two stages can never
/// disagree about what the donor's occupancy is.
pub(crate) struct Grid {
    pub(crate) origin: [f32; 3],
    pub(crate) cell: f32,
    pub(crate) dims: [usize; 3],
}

impl Grid {
    pub(crate) fn cell_count(&self) -> usize {
        self.dims[0] * self.dims[1] * self.dims[2]
    }
    fn node_dims(&self) -> [usize; 3] {
        [self.dims[0] + 1, self.dims[1] + 1, self.dims[2] + 1]
    }
    pub(crate) fn cell_index(&self, i: usize, j: usize, k: usize) -> usize {
        (k * self.dims[1] + j) * self.dims[0] + i
    }
    fn node_index(&self, i: usize, j: usize, k: usize) -> usize {
        let nd = self.node_dims();
        (k * nd[1] + j) * nd[0] + i
    }
    fn node_position(&self, i: usize, j: usize, k: usize) -> [f32; 3] {
        [
            self.origin[0] + i as f32 * self.cell,
            self.origin[1] + j as f32 * self.cell,
            self.origin[2] + k as f32 * self.cell,
        ]
    }
}

/// Build the grid over the geometry bounds, padded two cells
/// on every side so the surface never touches the border.
pub(crate) fn make_grid(positions: &[[f32; 3]], cell: f32) -> Result<Grid> {
    let (min, max) = geom::bounds(positions);
    let mut dims = [0_usize; 3];
    let mut origin = [0.0_f32; 3];
    let mut total: u64 = 1;
    for axis in 0..3 {
        let extent = max[axis] - min[axis];
        let cells = (extent / cell).ceil() as usize + 4;
        dims[axis] = cells;
        origin[axis] = min[axis] - 2.0 * cell;
        total = total.saturating_mul(u64::try_from(cells).unwrap_or(u64::MAX));
    }
    if total > CELLS_MAX {
        return Err(MeshfitError::TooLarge {
            what: "remesh grid cells",
            limit: usize::try_from(CELLS_MAX).unwrap_or(usize::MAX),
            actual: usize::try_from(total).unwrap_or(usize::MAX),
        });
    }
    Ok(Grid { origin, cell, dims })
}

/// Rasterize triangles: mark every cell a triangle's AABB
/// touches as SURFACE.
pub(crate) fn mark_surface_cells(
    grid: &Grid,
    positions: &[[f32; 3]],
    indices: &[u32],
    class: &mut [u8],
) {
    let h = grid.cell;
    for face in indices.chunks_exact(3) {
        let (lo, hi) = face_cell_range(grid, positions, face, h);
        for k in lo[2]..=hi[2] {
            for j in lo[1]..=hi[1] {
                for i in lo[0]..=hi[0] {
                    class[grid.cell_index(i, j, k)] = CLASS_SURFACE;
                }
            }
        }
    }
}

/// The cell range a face's AABB covers (inclusive), clamped to
/// the grid.
fn face_cell_range(
    grid: &Grid,
    positions: &[[f32; 3]],
    face: &[u32],
    h: f32,
) -> ([usize; 3], [usize; 3]) {
    let mut lo = [usize::MAX; 3];
    let mut hi = [0_usize; 3];
    for &vertex in face {
        let point = positions[vertex as usize];
        for axis in 0..3 {
            let coord = ((point[axis] - grid.origin[axis]) / h).floor();
            let cell_coord = coord.max(0.0) as usize;
            let cell_coord = cell_coord.min(grid.dims[axis] - 1);
            lo[axis] = lo[axis].min(cell_coord);
            hi[axis] = hi[axis].max(cell_coord);
        }
    }
    (lo, hi)
}

/// Morphological close: a copy of the class field with every
/// cell adjacent (26-neighbourhood) to a SURFACE cell also
/// marked SURFACE. Flood classification on the dilated field
/// bridges sheet openings up to ~2 cells wide that the raw
/// AABB rasterization leaves open; distance layers still
/// measure to the TRUE surface cells.
pub(crate) fn dilate_surface(grid: &Grid, class: &[u8]) -> Vec<u8> {
    let [nx, ny, nz] = grid.dims;
    let mut dilated = class.to_vec();
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                if class[grid.cell_index(i, j, k)] != CLASS_SURFACE {
                    continue;
                }
                for dk in -1_isize..=1 {
                    for dj in -1_isize..=1 {
                        for di in -1_isize..=1 {
                            let (ci, cj, ck) = (i as isize + di, j as isize + dj, k as isize + dk);
                            if ci < 0
                                || cj < 0
                                || ck < 0
                                || ci as usize >= nx
                                || cj as usize >= ny
                                || ck as usize >= nz
                            {
                                continue;
                            }
                            let index = grid.cell_index(ci as usize, cj as usize, ck as usize);
                            if dilated[index] == CLASS_UNKNOWN {
                                dilated[index] = CLASS_SURFACE;
                            }
                        }
                    }
                }
            }
        }
    }
    dilated
}

/// Flood fill from every border cell through non-surface
/// cells: those become OUTSIDE; the rest become INSIDE.
pub(crate) fn classify_cells(grid: &Grid, class: &mut [u8]) {
    let [nx, ny, nz] = grid.dims;
    let mut stack: Vec<usize> = Vec::new();
    let mut seed = |i: usize, j: usize, k: usize, stack: &mut Vec<usize>| {
        let index = grid.cell_index(i, j, k);
        if class[index] == CLASS_UNKNOWN {
            class[index] = CLASS_OUTSIDE;
            stack.push(index);
        }
    };
    for i in 0..nx {
        for j in 0..ny {
            seed(i, j, 0, &mut stack);
            seed(i, j, nz - 1, &mut stack);
        }
    }
    for i in 0..nx {
        for k in 0..nz {
            seed(i, 0, k, &mut stack);
            seed(i, ny - 1, k, &mut stack);
        }
    }
    for j in 0..ny {
        for k in 0..nz {
            seed(0, j, k, &mut stack);
            seed(nx - 1, j, k, &mut stack);
        }
    }
    while let Some(index) = stack.pop() {
        let i = index % nx;
        let j = (index / nx) % ny;
        let k = index / (nx * ny);
        for (a, b, c, valid) in neighbours6(grid, i, j, k) {
            if valid {
                let n_index = grid.cell_index(a, b, c);
                if class[n_index] == CLASS_UNKNOWN {
                    class[n_index] = CLASS_OUTSIDE;
                    stack.push(n_index);
                }
            }
        }
    }
    for value in class.iter_mut() {
        if *value == CLASS_UNKNOWN {
            *value = CLASS_INSIDE;
        }
    }
}

/// The 6-neighbours of a cell, each with its in-grid validity.
fn neighbours6(grid: &Grid, i: usize, j: usize, k: usize) -> [(usize, usize, usize, bool); 6] {
    let [nx, ny, nz] = grid.dims;
    [
        (i.wrapping_sub(1), j, k, i > 0),
        (i + 1, j, k, i + 1 < nx),
        (i, j.wrapping_sub(1), k, j > 0),
        (i, j + 1, k, j + 1 < ny),
        (i, j, k.wrapping_sub(1), k > 0),
        (i, j, k + 1, k + 1 < nz),
    ]
}

/// BFS layer distance (in cells) from the nearest seed cell,
/// over all cells. Seeds are layer 0.
pub(crate) fn layers_from_seeds(grid: &Grid, seeds: &[bool]) -> Vec<u16> {
    let [nx, ny, _] = grid.dims;
    let mut layer = vec![u16::MAX; grid.cell_count()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for (index, &seed) in seeds.iter().enumerate() {
        if seed {
            layer[index] = 0;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let current = layer[index];
        let i = index % nx;
        let j = (index / nx) % ny;
        let k = index / (nx * ny);
        for (a, b, c, valid) in neighbours6(grid, i, j, k) {
            if valid {
                let n_index = grid.cell_index(a, b, c);
                if layer[n_index] == u16::MAX {
                    layer[n_index] = current.saturating_add(1);
                    queue.push_back(n_index);
                }
            }
        }
    }
    layer
}

/// BFS layer distance travelling through solid cells only,
/// seeded at the core cells (layer 0). Non-solid cells and
/// solid cells unreachable from a core stay u16::MAX.
fn geodesic_layers(grid: &Grid, solid: &[bool], core: &[bool]) -> Vec<u16> {
    let [nx, ny, _] = grid.dims;
    let mut layer = vec![u16::MAX; grid.cell_count()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for (index, &is_core) in core.iter().enumerate() {
        if is_core {
            layer[index] = 0;
            queue.push_back(index);
        }
    }
    while let Some(index) = queue.pop_front() {
        let current = layer[index];
        let i = index % nx;
        let j = (index / nx) % ny;
        let k = index / (nx * ny);
        for (a, b, c, valid) in neighbours6(grid, i, j, k) {
            if valid {
                let n_index = grid.cell_index(a, b, c);
                if solid[n_index] && layer[n_index] == u16::MAX {
                    layer[n_index] = current.saturating_add(1);
                    queue.push_back(n_index);
                }
            }
        }
    }
    layer
}

/// Signed field on grid nodes: sign from the adjacent cells'
/// votes (+1 inside / −1 outside / 0 abstain), magnitude from
/// the BFS layer distance to the nearest seed cell. Inside is
/// negative. The vote/layer split is what lets one field
/// builder serve both the whole-donor field (votes from the
/// flood classification, layers to the true surface) and the
/// body field (votes from the body solid, layers to its skin).
pub(crate) fn node_field(grid: &Grid, vote: &[i8], layer: &[u16]) -> Vec<f32> {
    let nd = grid.node_dims();
    let mut field = vec![0.0_f32; nd[0] * nd[1] * nd[2]];
    for k in 0..nd[2] {
        for j in 0..nd[1] {
            for i in 0..nd[0] {
                let mut inside_votes = 0_u32;
                let mut outside_votes = 0_u32;
                let mut min_layer = u16::MAX;
                for dk in -1_isize..=0 {
                    for dj in -1_isize..=0 {
                        for di in -1_isize..=0 {
                            let (ci, cj, ck) = (i as isize + di, j as isize + dj, k as isize + dk);
                            if ci < 0
                                || cj < 0
                                || ck < 0
                                || ci as usize >= grid.dims[0]
                                || cj as usize >= grid.dims[1]
                                || ck as usize >= grid.dims[2]
                            {
                                outside_votes += 1;
                                continue;
                            }
                            let index = grid.cell_index(ci as usize, cj as usize, ck as usize);
                            match vote[index] {
                                1 => inside_votes += 1,
                                -1 => outside_votes += 1,
                                _ => {}
                            }
                            min_layer = min_layer.min(layer[index]);
                        }
                    }
                }
                let magnitude = if min_layer == u16::MAX {
                    4.0 * grid.cell
                } else {
                    (f32::from(min_layer) + 0.5) * grid.cell
                };
                let sign = if inside_votes > outside_votes {
                    -1.0
                } else if outside_votes > inside_votes {
                    1.0
                } else if inside_votes > 0 {
                    -1.0
                } else {
                    1.0
                };
                let near = min_layer == 0;
                let value = if near && inside_votes == outside_votes {
                    sign * 0.25 * grid.cell
                } else {
                    sign * magnitude
                };
                field[grid.node_index(i, j, k)] = value + FIELD_EPSILON;
            }
        }
    }
    field
}

/// Eliminate checkerboard sign patterns from the node field.
///
/// An output edge of the nets carries four quads — and is
/// therefore non-manifold — exactly when the grid face between
/// its two cubes has alternating corner signs. This pass scans
/// every axis-aligned node quad; where the signs alternate it
/// flips the corner with the smallest |field| (the
/// least-certain node: its vote was the closest) to a small
/// value of the opposite sign. Passes repeat to a fixpoint
/// under a named cap; the flip count is reported either way,
/// and the post-extraction census is the arbiter.
/// Outcome of the checkerboard elimination: how many sign
/// flips were applied, how many passes ran, and how many
/// alternating quads remain at exit (with the grid sites of
/// the first few, for diagnosis: [axis, i, j, k]).
#[derive(Debug, Clone, Default)]
pub struct CheckerboardStats {
    /// Total sign flips applied across all passes.
    pub flips: usize,
    /// Passes actually run (the cap is CHECKERBOARD_PASSES_MAX).
    pub passes: usize,
    /// Alternating quads still present at exit.
    pub remaining: usize,
    /// Grid sites of the first remaining alternating quads.
    pub remaining_sites: Vec<[usize; 4]>,
    /// Flips applied by the locked sequential sweep.
    pub sweep_flips: usize,
    /// Quads the sweep could not fix (all corners locked).
    pub stuck_quads: usize,
}

pub(crate) fn eliminate_checkerboards(grid: &Grid, field: &mut [f32]) -> CheckerboardStats {
    let nd = grid.node_dims();
    let flip_magnitude = 0.25 * grid.cell;
    let mut stats = CheckerboardStats::default();
    for pass in 0..CHECKERBOARD_PASSES_MAX {
        stats.passes = pass + 1;
        let mut flips = 0_usize;
        // Node quads in the three axis planes. For plane axis
        // `axis`, the quad at node (i,j,k) spans the other two.
        for axis in 0..3_usize {
            let (du, dv) = match axis {
                0 => ([0, 1, 0], [0, 0, 1]),
                1 => ([1, 0, 0], [0, 0, 1]),
                _ => ([1, 0, 0], [0, 1, 0]),
            };
            for k in 0..nd[2] {
                for j in 0..nd[1] {
                    for i in 0..nd[0] {
                        let (a, b, c) = (i + du[0] + dv[0], j + du[1] + dv[1], k + du[2] + dv[2]);
                        if a >= nd[0] || b >= nd[1] || c >= nd[2] {
                            continue;
                        }
                        let corners = [
                            grid.node_index(i, j, k),
                            grid.node_index(i + du[0], j + du[1], k + du[2]),
                            grid.node_index(a, b, c),
                            grid.node_index(i + dv[0], j + dv[1], k + dv[2]),
                        ];
                        let signs = [
                            field[corners[0]] < 0.0,
                            field[corners[1]] < 0.0,
                            field[corners[2]] < 0.0,
                            field[corners[3]] < 0.0,
                        ];
                        // Cyclic order is corners 0,1,2,3:
                        // alternating means 0==2, 1==3, 0!=1.
                        if !(signs[0] == signs[2] && signs[1] == signs[3] && signs[0] != signs[1]) {
                            continue;
                        }
                        let mut weakest = 0_usize;
                        for slot in 1..4 {
                            if field[corners[slot]].abs() < field[corners[weakest]].abs() {
                                weakest = slot;
                            }
                        }
                        let target = corners[weakest];
                        field[target] = if field[target] < 0.0 {
                            flip_magnitude
                        } else {
                            -flip_magnitude
                        };
                        flips += 1;
                    }
                }
            }
        }
        stats.flips += flips;
        if flips == 0 {
            break;
        }
    }
    // Locked sequential sweep: the simultaneous passes can
    // oscillate on frustrated configurations (measured on
    // the frozen donor: both fields ran the full 64 passes
    // and still carried alternating quads). The sweep takes
    // one alternating quad at a time in scan order and flips
    // its weakest UNLOCKED corner; a flipped corner is locked
    // for the rest of the sweep, so no flip is ever undone
    // and the sweep terminates. A quad whose four corners
    // are all locked is recorded as stuck and skipped.
    {
        use std::collections::HashSet;
        let mut locked = vec![false; field.len()];
        let mut stuck: HashSet<[usize; 4]> = HashSet::new();
        let mut sweep_flips = 0_usize;
        'sweep: loop {
            let mut flipped_this_scan = false;
            for axis in 0..3_usize {
                let (du, dv) = match axis {
                    0 => ([0, 1, 0], [0, 0, 1]),
                    1 => ([1, 0, 0], [0, 0, 1]),
                    _ => ([1, 0, 0], [0, 1, 0]),
                };
                for k in 0..nd[2] {
                    for j in 0..nd[1] {
                        for i in 0..nd[0] {
                            let (a, b, c) =
                                (i + du[0] + dv[0], j + du[1] + dv[1], k + du[2] + dv[2]);
                            if a >= nd[0] || b >= nd[1] || c >= nd[2] {
                                continue;
                            }
                            let site = [axis, i, j, k];
                            if stuck.contains(&site) {
                                continue;
                            }
                            let corners = [
                                grid.node_index(i, j, k),
                                grid.node_index(i + du[0], j + du[1], k + du[2]),
                                grid.node_index(a, b, c),
                                grid.node_index(i + dv[0], j + dv[1], k + dv[2]),
                            ];
                            let signs = [
                                field[corners[0]] < 0.0,
                                field[corners[1]] < 0.0,
                                field[corners[2]] < 0.0,
                                field[corners[3]] < 0.0,
                            ];
                            if !(signs[0] == signs[2]
                                && signs[1] == signs[3]
                                && signs[0] != signs[1])
                            {
                                continue;
                            }
                            // Weakest unlocked corner.
                            let mut weakest: Option<usize> = None;
                            for slot in 0..4 {
                                if locked[corners[slot]] {
                                    continue;
                                }
                                let better = match weakest {
                                    None => true,
                                    Some(current) => {
                                        field[corners[slot]].abs() < field[corners[current]].abs()
                                    }
                                };
                                if better {
                                    weakest = Some(slot);
                                }
                            }
                            let Some(slot) = weakest else {
                                stuck.insert(site);
                                continue;
                            };
                            let target = corners[slot];
                            field[target] = if field[target] < 0.0 {
                                flip_magnitude
                            } else {
                                -flip_magnitude
                            };
                            locked[target] = true;
                            sweep_flips += 1;
                            flipped_this_scan = true;
                            if sweep_flips >= CHECKERBOARD_SWEEP_FLIPS_MAX {
                                break 'sweep;
                            }
                        }
                    }
                }
            }
            if !flipped_this_scan {
                break;
            }
        }
        stats.flips += sweep_flips;
        stats.sweep_flips = sweep_flips;
        stats.stuck_quads = stuck.len();
    }
    // Census the survivors: alternating quads still present
    // in the final field, with their sites.
    for axis in 0..3_usize {
        let (du, dv) = match axis {
            0 => ([0, 1, 0], [0, 0, 1]),
            1 => ([1, 0, 0], [0, 0, 1]),
            _ => ([1, 0, 0], [0, 1, 0]),
        };
        for k in 0..nd[2] {
            for j in 0..nd[1] {
                for i in 0..nd[0] {
                    let (a, b, c) = (i + du[0] + dv[0], j + du[1] + dv[1], k + du[2] + dv[2]);
                    if a >= nd[0] || b >= nd[1] || c >= nd[2] {
                        continue;
                    }
                    let signs = [
                        field[grid.node_index(i, j, k)] < 0.0,
                        field[grid.node_index(i + du[0], j + du[1], k + du[2])] < 0.0,
                        field[grid.node_index(a, b, c)] < 0.0,
                        field[grid.node_index(i + dv[0], j + dv[1], k + dv[2])] < 0.0,
                    ];
                    if signs[0] == signs[2] && signs[1] == signs[3] && signs[0] != signs[1] {
                        stats.remaining += 1;
                        if stats.remaining_sites.len() < 8 {
                            stats.remaining_sites.push([axis, i, j, k]);
                        }
                    }
                }
            }
        }
    }
    stats
}

/// One cube's corner node coordinates, in a fixed order:
/// index = dx + 2*dy + 4*dz.
fn cube_corners(i: usize, j: usize, k: usize) -> [[usize; 3]; 8] {
    let mut corners = [[0_usize; 3]; 8];
    for (slot, corner) in corners.iter_mut().enumerate() {
        *corner = [i + (slot & 1), j + ((slot >> 1) & 1), k + ((slot >> 2) & 1)];
    }
    corners
}

/// The 12 cube edges as corner-slot pairs.
const CUBE_EDGES: [[usize; 2]; 12] = [
    [0, 1],
    [2, 3],
    [4, 5],
    [6, 7],
    [0, 2],
    [1, 3],
    [4, 6],
    [5, 7],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// Surface nets extraction, triangulated form: the quads of
/// [`extract_surface_quads`] split on the (0, 2) diagonal, in
/// emission order. This is the form the remesh stage's gates
/// and GLB exports consume; the split is a representation
/// change only, never a topology change.
fn extract_surface(grid: &Grid, field: &[f32]) -> (Vec<[f32; 3]>, Vec<u32>, usize) {
    let (positions, quads, skipped) = extract_surface_quads(grid, field);
    let mut indices = Vec::with_capacity(quads.len() * 6);
    for quad in &quads {
        indices.extend_from_slice(&[quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]);
    }
    (positions, indices, skipped)
}

/// Surface nets extraction. Returns (positions, quads,
/// skipped_quads). Crack-free by construction: each
/// sign-changing grid edge emits exactly one quad shared by
/// its four adjacent cubes. The quad is the extraction's
/// native face; [`crate::quadretopo`] consumes this form
/// directly so its quad accounting is measured on the
/// extraction itself, not reconstructed from triangles.
pub(crate) fn extract_surface_quads(
    grid: &Grid,
    field: &[f32],
) -> (Vec<[f32; 3]>, Vec<[u32; 4]>, usize) {
    let [nx, ny, nz] = grid.dims;
    let mut cube_vertex = vec![u32::MAX; grid.cell_count()];
    let mut positions: Vec<[f32; 3]> = Vec::new();
    // One vertex per mixed-sign cube, at the mean edge crossing.
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let corners = cube_corners(i, j, k);
                let mut values = [0.0_f32; 8];
                let mut any_negative = false;
                let mut any_positive = false;
                for (slot, corner) in corners.iter().enumerate() {
                    let value = field[grid.node_index(corner[0], corner[1], corner[2])];
                    values[slot] = value;
                    any_negative |= value < 0.0;
                    any_positive |= value > 0.0;
                }
                if !(any_negative && any_positive) {
                    continue;
                }
                let mut sum = [0.0_f32; 3];
                let mut crossings = 0_u32;
                for [a, b] in CUBE_EDGES {
                    let (fa, fb) = (values[a], values[b]);
                    if (fa < 0.0) == (fb < 0.0) {
                        continue;
                    }
                    let t = fa / (fa - fb);
                    let pa = grid.node_position(corners[a][0], corners[a][1], corners[a][2]);
                    let pb = grid.node_position(corners[b][0], corners[b][1], corners[b][2]);
                    for axis in 0..3 {
                        sum[axis] += pa[axis] + (pb[axis] - pa[axis]) * t;
                    }
                    crossings += 1;
                }
                assert!(crossings > 0, "mixed cube must have a crossing");
                let index = u32::try_from(positions.len()).unwrap_or(u32::MAX);
                positions.push([
                    sum[0] / crossings as f32,
                    sum[1] / crossings as f32,
                    sum[2] / crossings as f32,
                ]);
                cube_vertex[grid.cell_index(i, j, k)] = index;
            }
        }
    }
    // One quad per sign-changing grid edge, joining the four
    // adjacent cubes' vertices.
    let mut quads: Vec<[u32; 4]> = Vec::new();
    let mut skipped = 0_usize;
    let nd = grid.node_dims();
    for k in 0..nd[2] {
        for j in 0..nd[1] {
            for i in 0..nd[0] {
                let here = field[grid.node_index(i, j, k)];
                let edge_specs: [([usize; 3], [[isize; 3]; 4]); 3] = [
                    ([1, 0, 0], [[0, -1, -1], [0, 0, -1], [0, 0, 0], [0, -1, 0]]),
                    ([0, 1, 0], [[-1, 0, -1], [-1, 0, 0], [0, 0, 0], [0, 0, -1]]),
                    ([0, 0, 1], [[-1, -1, 0], [0, -1, 0], [0, 0, 0], [-1, 0, 0]]),
                ];
                for (delta, cube_offsets) in edge_specs {
                    let (a, b, c) = (i + delta[0], j + delta[1], k + delta[2]);
                    if a >= nd[0] || b >= nd[1] || c >= nd[2] {
                        continue;
                    }
                    let there = field[grid.node_index(a, b, c)];
                    if (here < 0.0) == (there < 0.0) {
                        continue;
                    }
                    let mut quad = [0_u32; 4];
                    let mut complete = true;
                    for (slot, offset) in cube_offsets.iter().enumerate() {
                        let (ci, cj, ck) = (
                            i as isize + offset[0],
                            j as isize + offset[1],
                            k as isize + offset[2],
                        );
                        if ci < 0
                            || cj < 0
                            || ck < 0
                            || ci as usize >= nx
                            || cj as usize >= ny
                            || ck as usize >= nz
                        {
                            complete = false;
                            break;
                        }
                        let vertex =
                            cube_vertex[grid.cell_index(ci as usize, cj as usize, ck as usize)];
                        if vertex == u32::MAX {
                            complete = false;
                            break;
                        }
                        quad[slot] = vertex;
                    }
                    if !complete {
                        skipped += 1;
                        continue;
                    }
                    if here > 0.0 {
                        quad.reverse();
                    }
                    quads.push(quad);
                }
            }
        }
    }
    (positions, quads, skipped)
}

/// Signed volume of an indexed triangle mesh (world frame).
pub(crate) fn signed_volume(positions: &[[f32; 3]], indices: &[u32]) -> f64 {
    let mut volume = 0.0_f64;
    for face in indices.chunks_exact(3) {
        let a = positions[face[0] as usize];
        let b = positions[face[1] as usize];
        let c = positions[face[2] as usize];
        let cross = [
            b[1] * c[2] - b[2] * c[1],
            b[2] * c[0] - b[0] * c[2],
            b[0] * c[1] - b[1] * c[0],
        ];
        volume += f64::from(a[0]) * f64::from(cross[0])
            + f64::from(a[1]) * f64::from(cross[1])
            + f64::from(a[2]) * f64::from(cross[2]);
    }
    volume / 6.0
}

/// Fix the global winding so the signed volume is positive.
fn orient_outward(positions: &[[f32; 3]], indices: &mut [u32]) {
    if signed_volume(positions, indices) < 0.0 {
        for face in indices.chunks_exact_mut(3) {
            face.swap(1, 2);
        }
    }
}

/// Cure degenerate faces by guarded edge collapse.
///
/// Each step finds the first degenerate face (the census
/// criterion, one source of truth) and tries its edges
/// shortest-first, both merge directions: a merge is accepted
/// only when a full re-census shows the degenerate count
/// strictly down and neither the boundary nor the
/// non-manifold count up. Faces left repeated-index by a
/// merge are dropped. The loop is capped; whatever remains is
/// the caller's census problem, reported, never hidden.
/// Returns the number of accepted collapses. Vertices are
/// compacted (first-use order) at the end.
fn cure_degenerate_faces(positions: &mut Vec<[f32; 3]>, indices: &mut Vec<u32>) -> usize {
    let mut collapsed = 0_usize;
    for _step in 0..COLLAPSE_STEPS_MAX {
        let before = census_primitive(
            "cure",
            &SubsetMesh {
                positions: positions.clone(),
                indices: indices.clone(),
            }
            .as_primitive(),
        );
        if before.degenerate_faces == 0 {
            break;
        }
        let first = indices
            .chunks_exact(3)
            .position(|face| face_is_degenerate(positions, face[0], face[1], face[2]));
        let Some(face_index) = first else {
            break; // census and scan agree by construction; defensive
        };
        let face = [
            indices[face_index * 3],
            indices[face_index * 3 + 1],
            indices[face_index * 3 + 2],
        ];
        // Candidate merges: the face's edges, shortest first.
        let mut edges = [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])];
        edges.sort_by(|x, y| {
            let dx = geom::distance(positions[x.0 as usize], positions[x.1 as usize]);
            let dy = geom::distance(positions[y.0 as usize], positions[y.1 as usize]);
            dx.partial_cmp(&dy).unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut accepted = false;
        for (keep, drop) in edges
            .iter()
            .flat_map(|&(u, v)| [(u, v), (v, u)])
            .collect::<Vec<_>>()
        {
            let mut trial: Vec<u32> = indices
                .iter()
                .map(|&index| if index == drop { keep } else { index })
                .collect();
            trial = trial
                .chunks_exact(3)
                .filter(|face| !(face[0] == face[1] || face[1] == face[2] || face[0] == face[2]))
                .flatten()
                .copied()
                .collect();
            let after = census_primitive(
                "cure-trial",
                &SubsetMesh {
                    positions: positions.clone(),
                    indices: trial.clone(),
                }
                .as_primitive(),
            );
            if after.degenerate_faces < before.degenerate_faces
                && after.boundary_edges <= before.boundary_edges
                && after.nonmanifold_edges <= before.nonmanifold_edges
            {
                *indices = trial;
                collapsed += 1;
                accepted = true;
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    compact_vertices(positions, indices);
    collapsed
}

/// Drop unreferenced vertices, remapping indices in
/// first-use order (deterministic).
fn compact_vertices(positions: &mut Vec<[f32; 3]>, indices: &mut [u32]) {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut kept: Vec<[f32; 3]> = Vec::new();
    for index in indices.iter_mut() {
        let next = u32::try_from(kept.len()).unwrap_or(u32::MAX);
        let mapped = *remap.entry(*index).or_insert_with(|| {
            kept.push(positions[*index as usize]);
            next
        });
        *index = mapped;
    }
    *positions = kept;
}

/// Surface area of the kept faces of an indexed mesh, summed
/// in the mesh's own arrays, m².
fn area_of_faces(positions: &[[f32; 3]], indices: &[u32], keep: &[bool]) -> f64 {
    let mut area = 0.0_f64;
    for (face_index, face) in indices.chunks_exact(3).enumerate() {
        if !keep[face_index] {
            continue;
        }
        let a = positions[face[0] as usize];
        let b = positions[face[1] as usize];
        let c = positions[face[2] as usize];
        let u = [
            f64::from(b[0]) - f64::from(a[0]),
            f64::from(b[1]) - f64::from(a[1]),
            f64::from(b[2]) - f64::from(a[2]),
        ];
        let v = [
            f64::from(c[0]) - f64::from(a[0]),
            f64::from(c[1]) - f64::from(a[1]),
            f64::from(c[2]) - f64::from(a[2]),
        ];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        area += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    }
    area
}

/// Total surface area of an indexed mesh, m² (f64 sum of
/// per-face areas).
pub(crate) fn mesh_area(positions: &[[f32; 3]], indices: &[u32]) -> f64 {
    let mut area = 0.0_f64;
    for face in indices.chunks_exact(3) {
        let a = positions[face[0] as usize];
        let b = positions[face[1] as usize];
        let c = positions[face[2] as usize];
        let u = [
            f64::from(b[0]) - f64::from(a[0]),
            f64::from(b[1]) - f64::from(a[1]),
            f64::from(b[2]) - f64::from(a[2]),
        ];
        let v = [
            f64::from(c[0]) - f64::from(a[0]),
            f64::from(c[1]) - f64::from(a[1]),
            f64::from(c[2]) - f64::from(a[2]),
        ];
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        area += 0.5 * (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
    }
    area
}

/// Classify every donor face: BODY when any cell of its AABB
/// rasterization is a body-skin cell (a body-solid cell with a
/// non-body neighbour — the donor's body surface lies on the
/// body solid's boundary); SHEET otherwise. A sheet face that
/// touches the body solid without touching its skin lies
/// inside the body volume (occluded surface, interior
/// residue); it is counted separately for accounting and
/// carried with the sheet class.
fn classify_donor_faces(
    grid: &Grid,
    positions: &[[f32; 3]],
    indices: &[u32],
    body_solid: &[bool],
    skin: &[bool],
) -> (Vec<bool>, usize) {
    let mut is_body = Vec::with_capacity(indices.len() / 3);
    let mut interior = 0_usize;
    for face in indices.chunks_exact(3) {
        let (lo, hi) = face_cell_range(grid, positions, face, grid.cell);
        let mut touches_skin = false;
        let mut touches_solid = false;
        for k in lo[2]..=hi[2] {
            for j in lo[1]..=hi[1] {
                for i in lo[0]..=hi[0] {
                    let index = grid.cell_index(i, j, k);
                    if skin[index] {
                        touches_skin = true;
                    }
                    if body_solid[index] {
                        touches_solid = true;
                    }
                }
            }
        }
        if touches_solid && !touches_skin {
            interior += 1;
        }
        is_body.push(touches_skin);
    }
    (is_body, interior)
}

/// Extract the subset of faces selected by `keep` (one flag
/// per face), compacting vertices in donor order.
fn extract_subset(positions: &[[f32; 3]], indices: &[u32], keep: &[bool]) -> SubsetMesh {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut out_positions: Vec<[f32; 3]> = Vec::new();
    let mut out_indices: Vec<u32> = Vec::new();
    for (face_index, face) in indices.chunks_exact(3).enumerate() {
        if !keep[face_index] {
            continue;
        }
        for &vertex in face {
            let next = u32::try_from(out_positions.len()).unwrap_or(u32::MAX);
            let mapped = *remap.entry(vertex).or_insert_with(|| {
                out_positions.push(positions[vertex as usize]);
                next
            });
            out_indices.push(mapped);
        }
    }
    SubsetMesh {
        positions: out_positions,
        indices: out_indices,
    }
}

/// Group the selected faces into edge-connected components
/// (two faces connect when they share an undirected edge;
/// vertex-only contact does not connect). Returns one face
/// list per component, ordered by each component's lowest
/// face index (deterministic).
fn face_components(indices: &[u32], keep: &[bool]) -> Vec<Vec<usize>> {
    let face_count = indices.len() / 3;
    let mut parent: Vec<usize> = (0..face_count).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut edge_owner: HashMap<(u32, u32), usize> = HashMap::new();
    for (face_index, face) in indices.chunks_exact(3).enumerate() {
        if !keep[face_index] {
            continue;
        }
        for (u, v) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            let key = if u < v { (u, v) } else { (v, u) };
            match edge_owner.get(&key) {
                Some(&other) => {
                    let (ra, rb) = (find(&mut parent, face_index), find(&mut parent, other));
                    if ra != rb {
                        parent[ra.max(rb)] = ra.min(rb);
                    }
                }
                None => {
                    edge_owner.insert(key, face_index);
                }
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (face_index, &kept) in keep.iter().enumerate() {
        if kept {
            let root = find(&mut parent, face_index);
            groups.entry(root).or_default().push(face_index);
        }
    }
    let mut components: Vec<Vec<usize>> = groups.into_values().collect();
    components.sort_by_key(|faces| faces.first().copied().unwrap_or(usize::MAX));
    components
}

/// Run the nets over one node field and cure the result.
/// Returns (mesh, checkerboard stats, collapses, precure
/// census).
fn nets_and_cure(
    grid: &Grid,
    vote: &[i8],
    layer: &[u16],
    name: &str,
) -> (SubsetMesh, CheckerboardStats, usize, PartCensus) {
    let mut field = node_field(grid, vote, layer);
    let checkers = eliminate_checkerboards(grid, &mut field);
    let (mut positions, mut indices, _skipped) = extract_surface(grid, &field);
    orient_outward(&positions, &mut indices);
    let precure = census_primitive(
        name,
        &SubsetMesh {
            positions: positions.clone(),
            indices: indices.clone(),
        }
        .as_primitive(),
    );
    let collapses = cure_degenerate_faces(&mut positions, &mut indices);
    (
        SubsetMesh { positions, indices },
        checkers,
        collapses,
        precure,
    )
}

/// Run the full remesh stage over one merged world-space
/// geometry (positions + triangle indices). The stage's
/// contract, bounds and class definitions are in the module
/// docs; every gate number lands in the returned report.
pub fn run_stage(
    positions: &[[f32; 3]],
    indices: &[u32],
    options: &RemeshOptions,
) -> Result<StageOutput> {
    if !options.cell_m.is_finite() || options.cell_m <= 0.0 || options.cell_m > 0.1 {
        return Err(MeshfitError::GlbStructure {
            detail: format!("remesh cell size {} m outside (0, 0.1]", options.cell_m),
        });
    }
    if positions.is_empty() || indices.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: "remesh stage refuses empty geometry".to_string(),
        });
    }
    let grid = make_grid(positions, options.cell_m)?;
    // True surface marking + flood classification (with the
    // morphological close, the spike's proven component).
    let mut true_class = vec![CLASS_UNKNOWN; grid.cell_count()];
    mark_surface_cells(&grid, positions, indices, &mut true_class);
    let surface_cells = true_class
        .iter()
        .filter(|&&value| value == CLASS_SURFACE)
        .count();
    let mut class = if options.close {
        dilate_surface(&grid, &true_class)
    } else {
        true_class.clone()
    };
    classify_cells(&grid, &mut class);
    let inside_cells = class.iter().filter(|&&value| value == CLASS_INSIDE).count();

    // Whole-donor field: votes from the classification (surface
    // cells abstain), layers to the TRUE surface.
    let whole_vote: Vec<i8> = class
        .iter()
        .map(|&value| match value {
            CLASS_INSIDE => 1,
            CLASS_OUTSIDE => -1,
            _ => 0,
        })
        .collect();
    let true_surface_seeds: Vec<bool> = true_class
        .iter()
        .map(|&value| value == CLASS_SURFACE)
        .collect();
    let whole_layer = layers_from_seeds(&grid, &true_surface_seeds);
    let (whole, whole_checkers, whole_collapses, _whole_precure) =
        nets_and_cure(&grid, &whole_vote, &whole_layer, "remesh-whole");
    let whole_census = whole.census("remesh-whole");

    // Body solid: thickness core + geodesic reconstruction.
    let outside_seeds: Vec<bool> = class.iter().map(|&value| value == CLASS_OUTSIDE).collect();
    let thickness = layers_from_seeds(&grid, &outside_seeds);
    let solid: Vec<bool> = class
        .iter()
        .zip(true_class.iter())
        .map(|(&classified, &true_value)| classified == CLASS_INSIDE || true_value == CLASS_SURFACE)
        .collect();
    let core: Vec<bool> = solid
        .iter()
        .zip(thickness.iter())
        .map(|(&is_solid, &thick)| is_solid && thick >= BODY_CORE_THICKNESS_CELLS)
        .collect();
    let core_cells = core.iter().filter(|&&value| value).count();
    let geodesic = geodesic_layers(&grid, &solid, &core);
    let body_solid: Vec<bool> = solid
        .iter()
        .zip(geodesic.iter())
        .map(|(&is_solid, &dist)| is_solid && dist <= BODY_RECONSTRUCTION_CELLS)
        .collect();
    let body_solid_cells = body_solid.iter().filter(|&&value| value).count();
    let mut skin = vec![false; grid.cell_count()];
    for k in 0..grid.dims[2] {
        for j in 0..grid.dims[1] {
            for i in 0..grid.dims[0] {
                let index = grid.cell_index(i, j, k);
                if body_solid[index]
                    && neighbours6(&grid, i, j, k)
                        .iter()
                        .any(|&(a, b, c, valid)| !valid || !body_solid[grid.cell_index(a, b, c)])
                {
                    skin[index] = true;
                }
            }
        }
    }

    // Body field: votes from the body solid, layers to its skin.
    let body_vote: Vec<i8> = body_solid
        .iter()
        .map(|&is_solid| if is_solid { 1 } else { -1 })
        .collect();
    let body_layer = layers_from_seeds(&grid, &skin);

    // Sheet-split classification: donor faces against the
    // body solid's skin (see classify_donor_faces).
    let (is_body, interior_sheet_faces) =
        classify_donor_faces(&grid, positions, indices, &body_solid, &skin);
    let donor_body = extract_subset(positions, indices, &is_body);
    let (body, body_checkers, body_collapses, body_precure) =
        nets_and_cure(&grid, &body_vote, &body_layer, "remesh-body");
    let body_census = body.census("remesh-body");
    let is_sheet: Vec<bool> = is_body.iter().map(|&body| !body).collect();
    let sheet_components = face_components(indices, &is_sheet);
    let mut sheet_parts: Vec<SubsetMesh> = Vec::with_capacity(sheet_components.len());
    for component in &sheet_components {
        let mut keep = vec![false; indices.len() / 3];
        for &face_index in component {
            keep[face_index] = true;
        }
        sheet_parts.push(extract_subset(positions, indices, &keep));
    }
    let sheet_combined = extract_subset(positions, indices, &is_sheet);
    // The two sides of the retention figure are measured
    // through different paths: the donor side sums the sheet
    // faces in the donor's own arrays; the carried side sums
    // the extracted subsets. Agreement is an instrument
    // result over the extraction path, not an asserted
    // identity.
    let donor_sheet_area = area_of_faces(positions, indices, &is_sheet);
    let carried_area: f64 = sheet_parts
        .iter()
        .map(|part| mesh_area(&part.positions, &part.indices))
        .sum();
    let donor_sheet_faces = is_sheet.iter().filter(|&&value| value).count();
    let carried_faces = sheet_combined.indices.len() / 3;
    let sheet = SheetMetrics {
        donor_sheet_faces,
        donor_sheet_faces_interior: interior_sheet_faces,
        carried_faces,
        lost_faces: donor_sheet_faces.saturating_sub(carried_faces),
        donor_components: sheet_components.len(),
        carried_components: sheet_parts.len(),
        donor_area_m2: donor_sheet_area,
        carried_area_m2: carried_area,
        area_retention: if donor_sheet_area > 0.0 {
            carried_area / donor_sheet_area
        } else {
            1.0
        },
    };

    // P3 measurements: body vs the donor's body class, through
    // the estate instruments.
    let identity: IdentityMeasurement = measure::measure_identity(
        (&body.positions, &body.indices),
        (&donor_body.positions, &donor_body.indices),
        &[],
    );
    let chamfer: ChamferMeasurement = measure::measure_chamfer(
        (&body.positions, &body.indices),
        (&donor_body.positions, &donor_body.indices),
    );

    let report = StageReport {
        cell_m: options.cell_m,
        grid_cells: grid.cell_count(),
        surface_cells,
        inside_cells,
        core_cells,
        body_solid_cells,
        donor_body_faces: is_body.iter().filter(|&&value| value).count(),
        donor_sheet_faces,
        body_sign_flips: body_checkers.flips,
        whole_sign_flips: whole_checkers.flips,
        body_checkerboard_passes: body_checkers.passes,
        whole_checkerboard_passes: whole_checkers.passes,
        body_checkerboards_remaining: body_checkers.remaining,
        whole_checkerboards_remaining: whole_checkers.remaining,
        body_checkerboard_sites: body_checkers.remaining_sites.clone(),
        whole_checkerboard_sites: whole_checkers.remaining_sites.clone(),
        body_sweep_flips: body_checkers.sweep_flips,
        whole_sweep_flips: whole_checkers.sweep_flips,
        body_stuck_quads: body_checkers.stuck_quads,
        whole_stuck_quads: whole_checkers.stuck_quads,
        body_collapses,
        whole_collapses,
        body_census_precure: body_precure,
        body_census,
        whole_census,
        sheet,
        body_m1_front: identity.front_iou,
        body_m1_side: identity.side_iou,
        body_m1_back: identity.back_iou,
        body_chamfer_mean_mm: f64::from(chamfer.mean) * 1000.0,
        body_chamfer_p95_mm: f64::from(chamfer.p95) * 1000.0,
        body_chamfer_forward_mean_mm: f64::from(chamfer.forward_mean) * 1000.0,
        body_chamfer_reverse_mean_mm: f64::from(chamfer.reverse_mean) * 1000.0,
    };
    Ok(StageOutput {
        body,
        whole,
        donor_body,
        sheet_parts,
        report,
    })
}

/// Assemble a positions+indices GLB from named subsets (one
/// mesh + node per subset, no transforms — the geometry is
/// already in the world frame). Deterministic: same subsets,
/// same bytes.
pub fn subsets_glb_bytes(parts: &[(&str, &SubsetMesh)]) -> Vec<u8> {
    let mut sink = BinSink::new();
    let mut meshes: Vec<serde_json::Value> = Vec::with_capacity(parts.len());
    let mut nodes: Vec<serde_json::Value> = Vec::with_capacity(parts.len());
    for (index, (name, subset)) in parts.iter().enumerate() {
        let position_accessor = sink.accessor_vec3(&subset.positions);
        let index_accessor = sink.accessor_indices(&subset.indices);
        meshes.push(json!({
            "name": name,
            "primitives": [{
                "attributes": { "POSITION": position_accessor },
                "indices": index_accessor,
            }],
        }));
        nodes.push(json!({ "name": name, "mesh": index }));
    }
    let scene_nodes: Vec<usize> = (0..parts.len()).collect();
    let bin_length = sink.bin().len();
    let padded_length = bin_length.div_ceil(4) * 4;
    let document = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit" },
        "scene": 0,
        "scenes": [{ "nodes": scene_nodes }],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{ "byteLength": padded_length }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors(),
    });
    GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    }
    .to_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sentinel cube WITHOUT its planted corruption: a
    /// watertight unit cube (8 verts / 12 faces).
    fn cube_geometry() -> (Vec<[f32; 3]>, Vec<u32>) {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let indices = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            2, 3, 7, 2, 7, 6, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];
        (positions, indices)
    }

    #[test]
    fn nets_on_a_cube_are_topologically_clean() {
        let (positions, indices) = cube_geometry();
        let output = run_stage(
            &positions,
            &indices,
            &RemeshOptions {
                cell_m: 0.1,
                close: true,
            },
        )
        .expect("stage runs on a cube");
        let whole = &output.report.whole_census;
        assert_eq!(whole.boundary_edges, 0);
        assert_eq!(whole.nonmanifold_edges, 0);
        assert_eq!(whole.degenerate_faces, 0);
        let body = &output.report.body_census;
        assert_eq!(body.boundary_edges, 0);
        assert_eq!(body.nonmanifold_edges, 0);
        assert_eq!(body.degenerate_faces, 0);
        // A solid cube is all body: no sheet faces at all.
        assert_eq!(output.report.donor_sheet_faces, 0);
        assert_eq!(output.report.donor_body_faces, 12);
    }

    #[test]
    fn sheet_split_carries_a_thin_plane_verbatim() {
        let (mut positions, mut indices) = cube_geometry();
        // An open 1x1 plane, two triangles, floating at x in
        // [2, 3]: a sheet by construction.
        let base = u32::try_from(positions.len()).unwrap_or(u32::MAX);
        positions.extend_from_slice(&[
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
            [3.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        let output = run_stage(
            &positions,
            &indices,
            &RemeshOptions {
                cell_m: 0.1,
                close: true,
            },
        )
        .expect("stage runs on cube + plane");
        let sheet = &output.report.sheet;
        assert_eq!(sheet.donor_sheet_faces, 2);
        assert_eq!(sheet.carried_faces, 2);
        assert_eq!(sheet.lost_faces, 0);
        assert_eq!(sheet.donor_components, 1);
        assert_eq!(sheet.carried_components, 1);
        assert!((sheet.area_retention - 1.0).abs() < 1e-9);
        assert_eq!(output.report.donor_body_faces, 12);
    }

    #[test]
    fn twin_runs_are_byte_identical() {
        let (positions, indices) = cube_geometry();
        let options = RemeshOptions {
            cell_m: 0.1,
            close: true,
        };
        let first = run_stage(&positions, &indices, &options).expect("first run");
        let second = run_stage(&positions, &indices, &options).expect("second run");
        let first_bytes = subsets_glb_bytes(&[("body", &first.body), ("whole", &first.whole)]);
        let second_bytes = subsets_glb_bytes(&[("body", &second.body), ("whole", &second.whole)]);
        assert_eq!(first_bytes, second_bytes);
    }
}
