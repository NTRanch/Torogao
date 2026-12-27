//! Quad retopo stage — the Charakuru G2 build-out: a
//! quad-dominant remesh at a character face budget, chained
//! after [`crate::generate`] in this crate.
//!
//! The Charakuru census (hatch
//! `charakuru-census-20261225/CENSUS.md`, §4 term (ii)) found
//! the local route's topology failure in measured terms: the
//! TRELLIS.2 donor of record carries 45,521,260 triangles
//! against the contract's ~100,000 quad-based faces, and no
//! estate evidence chained TRELLIS.2-density input to a
//! quad retopo at character scale — the [`crate::remesh`]
//! stage's retopo machinery was proven at its 2.4 mm finish
//! cell, and the guided [`crate::retopo`] stage is a
//! stroke-driven patch fill, not a density stage. This stage
//! is the missing link: it takes a donor at generator density
//! and emits ONE quad-dominant mesh at a named face budget.
//!
//! Construction: the stage builds the whole-donor occupancy
//! field on the remesh stage's grid machinery (surface
//! marking, vote/layer node field, checkerboard
//! elimination — shared `pub(crate)` code in
//! [`crate::remesh`]), with the classification replaced by
//! ray-parity voting (below), then extracts surface nets
//! in the extraction's native quad form
//! ([`crate::remesh::extract_surface_quads`]). There is no
//! sheet-split: the G2 contract is a single quad-dominant
//! mesh, and sheet structures enter the occupancy solid like
//! everything else — their fidelity cost is exactly what the
//! report's Chamfer and M1 figures measure, never hidden.
//!
//! Face budget: the cell size is solved from the donor's
//! surface area (nets faces ≈ surface cells ≈ area / cell²),
//! then corrected by measurement — if the extracted face
//! count lands outside the band
//! ([`BAND_LO`]–[`BAND_HI`] × target), the cell is rescaled
//! by √(faces/target) and the stage re-runs, at most
//! [`CELL_ITERATIONS_MAX`] times. Every iteration's cell and
//! face count land in the report; an out-of-band final count
//! is reported as measured, never silently accepted or
//! truncated to fit.
//!
//! Classification: the donor class this stage exists for
//! — raw generator output — is sheet soup: densely and
//! uniformly tessellated, but the sheet does not enclose
//! volume, so the remesh stage's flood classification is
//! the wrong oracle for it at any close radius (measured
//! on the donor of record, and replicated in an
//! independent voxel model: inside cells went 1,137 → 86
//! → 18 → 31 → 19,632 for close radii 0–4 at a 96³ grid —
//! dilation grows the band into the volume faster than it
//! closes the sheet's openings). This stage therefore
//! classifies cells by ray-parity voting: for each of the
//! three axes, a ray cast along the axis from a cell
//! centre crosses the sheet an odd number of times
//! exactly when the centre is inside along that axis; a
//! cell is inside when at least two of the three axes
//! agree. Holes corrupt individual rays, not the
//! majority, so the classification degrades gracefully
//! where the flood fails outright. Surface-marked cells
//! abstain, as in the remesh field; distance layers still
//! measure to the true surface cells.
//!
//! Projection: the nets vertices are then projected onto
//! the donor's triangles (exact closest point, ties to the
//! lowest face index — the Phase 3 retopo vocabulary's
//! `project` operation, and the cure for a measured defect
//! of the field: the whole-donor field's zero level sits
//! systematically inside the true surface, because the
//! morphological close makes every surface-adjacent cell
//! abstain from the node votes and the vote tie-break
//! defaults to outside. On this stage's sphere control the
//! field-only output measured a symmetric Chamfer mean of
//! 59.5 mm at a 39.6 mm cell — ≈1.5 cells of inward bias,
//! forward and reverse alike. Surface nets supplies the
//! topology; projection supplies the placement; the
//! report's Chamfer and M1 figures are measured after
//! projection, on the mesh the stage actually emits.
//!
//! Degenerate quads: a nets quad with a repeated vertex or a
//! degenerate half (the census criterion,
//! [`crate::census::face_is_degenerate`]) is split — each
//! non-degenerate half is emitted as a triangle and counted.
//! The reported quad fraction is therefore a measurement
//! over the emitted faces, not a property claimed from the
//! extraction's shape. A quad whose halves both fail is
//! dropped and counted; nothing is dropped silently.
//!
//! Weld: a dropped half tears a hole, and the census
//! counts the hole's rim as boundary edges. Where the
//! drop is a projection collapse — two of the half's
//! vertices snapped to the same donor point (11,881 of
//! the donor of record's 16,263 dropped halves; all
//! 20,541 of its pre-filter boundary edges are
//! dropped-half edges) — the pair is welded: the two
//! vertex indices merge everywhere, sewing the rim so
//! the kept faces on both sides share the merged
//! vertex and their rim edges pair up. The merge is
//! validated per pair (no kept half gains a repeated
//! vertex or goes degenerate, no edge exceeds two
//! incident halves) and refused pairs are counted. The
//! weld moves no geometry beyond the pair's own
//! micrometre-scale separation; it converts the
//! surface's geometric closure at a fold into
//! topological closure.
//!
//! Manifold repair: the separated double-cover can
//! leave an edge with three or more incident halves —
//! nonmanifold by the census. A repair pass after the
//! weld drops, for each over-subscribed edge, the
//! incident half whose third vertex lies farthest from
//! the edge (the sheet that jumped), until every edge
//! carries at most two halves. The drops are counted
//! in the report (`dropped_nonmanifold_faces`).
//!
//! Determinism: identical discipline to the remesh stage —
//! every pass iterates in index order and twin runs over the
//! same donor produce byte-identical output GLBs.

use serde::Serialize;

use crate::census::{PartCensus, face_is_degenerate};
use crate::error::{MeshfitError, Result};
use crate::measure::{self, ChamferMeasurement, IdentityMeasurement};
use crate::remesh::{self, CLASS_INSIDE, CLASS_OUTSIDE, CLASS_SURFACE, CLASS_UNKNOWN, SubsetMesh};

/// Default face budget: the Charakuru contract's finished
/// character size ("about 100,000 polygons").
pub const TARGET_FACES_DEFAULT: usize = 100_000;

/// Budget band, low side: a run landing at or above
/// BAND_LO × target is on-budget.
pub const BAND_LO: f64 = 0.80;

/// Budget band, high side: a run landing at or below
/// BAND_HI × target is on-budget.
pub const BAND_HI: f64 = 1.25;

/// Cap on cell-size solving iterations (initial estimate
/// plus corrections). The final iteration's mesh is the
/// stage's output whether or not it lands in band; the
/// report names every iteration.
pub const CELL_ITERATIONS_MAX: usize = 3;

/// Hard cap on total extraction attempts in one run (cell
/// corrections + grid-cap retries). Every path through
/// the solver is bounded well under this; the cap exists
/// so no combination of donor pathologies can loop the
/// stage.
pub const ATTEMPTS_MAX: usize = 12;

/// Weld candidate scale: a dropped half whose closest
/// vertex pair lies within this fraction of its longest
/// edge is a projection collapse — the pair snapped to
/// (nearly) one donor point. The scale matches the
/// census degeneracy criterion's altitude bound
/// ([`crate::census::DEGENERATE_SHAPE_EPS`] flags
/// altitude below 1e-3 × longest edge), so the weld
/// harvests exactly the pairs whose collapse the census
/// counted.
pub const WELD_PAIR_REL_EPS: f32 = 1e-3;

/// Stage options. The face budget is the one parameter; the
/// band and iteration cap are the named constants above.
#[derive(Debug, Clone, Copy)]
pub struct QuadRetopoOptions {
    /// Target total face count (quads + split triangles).
    pub target_faces: usize,
}

/// A quad-dominant mesh: quad faces in extraction order,
/// plus the triangles split out of degenerate quads (also in
/// extraction order). The stage's output artefact; its
/// triangulated form is what GLB export and the estate
/// instruments consume.
#[derive(Debug, Clone)]
pub struct QuadMesh {
    /// Vertex positions (world frame).
    pub positions: Vec<[f32; 3]>,
    /// Quad faces, counter-clockwise outward.
    pub quads: Vec<[u32; 4]>,
    /// Triangle faces split from degenerate quads.
    pub triangles: Vec<[u32; 3]>,
}

impl QuadMesh {
    /// Total emitted faces (quads + triangles).
    pub fn face_count(&self) -> usize {
        self.quads.len() + self.triangles.len()
    }

    /// Quad share of emitted faces, measured on the output.
    pub fn quad_fraction(&self) -> f64 {
        let total = self.face_count();
        if total == 0 {
            0.0
        } else {
            self.quads.len() as f64 / total as f64
        }
    }

    /// Keep only the largest edge-connected component of
    /// faces, dropping pocket shells — the extraction of a
    /// folded sheet donor yields one character shell plus
    /// small closed shells inside the folds, and the stage
    /// contract is ONE mesh. Components are faces joined by
    /// shared undirected edges; a tie for largest keeps the
    /// component whose first face appears earliest.
    /// Vertices are compacted in original order, so the
    /// result is deterministic. Returns (dropped faces,
    /// dropped components).
    pub fn keep_largest_component(&mut self) -> (usize, usize) {
        fn find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let next = parent[parent[x as usize] as usize];
                parent[x as usize] = next;
                x = parent[x as usize];
            }
            x
        }
        fn remap_vertex(
            remap: &mut [u32],
            source: &[[f32; 3]],
            positions: &mut Vec<[f32; 3]>,
            vertex: u32,
        ) -> u32 {
            if remap[vertex as usize] == u32::MAX {
                remap[vertex as usize] = positions.len() as u32;
                positions.push(source[vertex as usize]);
            }
            remap[vertex as usize]
        }
        let quad_count = self.quads.len();
        let face_total = quad_count + self.triangles.len();
        if face_total == 0 {
            return (0, 0);
        }
        let mut parent: Vec<u32> = (0..face_total as u32).collect();
        let mut first_on_edge: std::collections::HashMap<(u32, u32), u32> =
            std::collections::HashMap::new();
        for face in 0..face_total {
            let (verts, edge_count) = if face < quad_count {
                let q = self.quads[face];
                ([q[0], q[1], q[2], q[3]], 4)
            } else {
                let t = self.triangles[face - quad_count];
                ([t[0], t[1], t[2], t[0]], 3)
            };
            for e in 0..edge_count {
                let (a, b) = (verts[e], verts[(e + 1) % edge_count]);
                let key = if a < b { (a, b) } else { (b, a) };
                match first_on_edge.get(&key) {
                    Some(&other) => {
                        let ra = find(&mut parent, face as u32);
                        let rb = find(&mut parent, other);
                        if ra != rb {
                            parent[ra as usize] = rb;
                        }
                    }
                    None => {
                        first_on_edge.insert(key, face as u32);
                    }
                }
            }
        }
        let mut sizes: std::collections::HashMap<u32, (usize, usize)> =
            std::collections::HashMap::new();
        for face in 0..face_total {
            let root = find(&mut parent, face as u32);
            let entry = sizes.entry(root).or_insert((0, face));
            entry.0 += 1;
        }
        let components = sizes.len();
        let mut winner: Option<u32> = None;
        let mut winner_size = 0_usize;
        let mut winner_first = usize::MAX;
        for (root, (size, first)) in &sizes {
            if *size > winner_size || (*size == winner_size && *first < winner_first) {
                winner = Some(*root);
                winner_size = *size;
                winner_first = *first;
            }
        }
        let winner = winner.expect("at least one face exists");
        let mut remap = vec![u32::MAX; self.positions.len()];
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut quads: Vec<[u32; 4]> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for (face, quad) in self.quads.iter().enumerate() {
            if find(&mut parent, face as u32) != winner {
                continue;
            }
            let mut mapped = [0_u32; 4];
            for (slot, &vertex) in quad.iter().enumerate() {
                mapped[slot] = remap_vertex(&mut remap, &self.positions, &mut positions, vertex);
            }
            quads.push(mapped);
        }
        for (offset, triangle) in self.triangles.iter().enumerate() {
            if find(&mut parent, (quad_count + offset) as u32) != winner {
                continue;
            }
            let mut mapped = [0_u32; 3];
            for (slot, &vertex) in triangle.iter().enumerate() {
                mapped[slot] = remap_vertex(&mut remap, &self.positions, &mut positions, vertex);
            }
            triangles.push(mapped);
        }
        let dropped_faces = face_total - (quads.len() + triangles.len());
        self.positions = positions;
        self.quads = quads;
        self.triangles = triangles;
        (dropped_faces, components - 1)
    }

    /// The triangulated form: each quad split on its (0, 2)
    /// diagonal (the extraction's own convention), then the
    /// split triangles in order.
    pub fn triangulated(&self) -> SubsetMesh {
        let mut indices = Vec::with_capacity(self.quads.len() * 6 + self.triangles.len() * 3);
        for quad in &self.quads {
            indices.extend_from_slice(&[quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]);
        }
        for triangle in &self.triangles {
            indices.extend_from_slice(triangle);
        }
        SubsetMesh {
            positions: self.positions.clone(),
            indices,
        }
    }
}

/// One extraction attempt: the cell used and the face
/// count produced.
#[derive(Debug, Clone, Serialize)]
pub struct IterationRecord {
    /// Grid cell size, metres.
    pub cell_m: f32,
    /// Total faces extracted at this cell.
    pub faces: usize,
}

/// The stage's measured report. Every number is an
/// instrument output (census, M1, M2) or a counted stage
/// statistic.
#[derive(Debug, Clone, Serialize)]
pub struct QuadRetopoReport {
    /// The face budget the run was given.
    pub target_faces: usize,
    /// Every cell-solving iteration, in order.
    pub iterations: Vec<IterationRecord>,
    /// Final grid cell size, metres.
    pub cell_m: f32,
    /// Total grid cells at the final cell size.
    pub grid_cells: usize,
    /// Cells the donor's triangles rasterize into.
    pub surface_cells: usize,
    /// Cells classified inside by the ray-parity vote.
    pub inside_cells: usize,
    /// Checkerboard sign flips applied to the field.
    pub sign_flips: usize,
    /// Alternating quads remaining in the field at exit.
    pub checkerboards_remaining: usize,
    /// Quads the extraction skipped (an adjacent cube had
    /// no vertex — the nets crack guard).
    pub skipped_quads: usize,
    /// Output vertices projected onto the donor surface.
    pub projected_vertices: usize,
    /// Output vertices no donor triangle was found for
    /// (kept at their nets position, counted, never hidden).
    pub unprojected_vertices: usize,
    /// Extracted quads split into triangles as degenerate.
    pub split_quads: usize,
    /// Triangle halves dropped as degenerate in the split.
    pub dropped_faces: usize,
    /// Coincident vertex pairs harvested from dropped
    /// halves as weld candidates.
    pub weld_candidates: usize,
    /// Candidate pairs welded (index-merged) after
    /// validation.
    pub welded_pairs: usize,
    /// Candidate pairs the weld validation refused (the
    /// merge would have created a nonmanifold edge, a
    /// repeated vertex, or a degenerate kept half).
    pub weld_refusals: usize,
    /// Kept halves dropped by the manifold-repair pass
    /// because their edge carried more than two
    /// incident halves.
    pub dropped_nonmanifold_faces: usize,
    /// Output vertex count.
    pub vertex_count: usize,
    /// Output quad faces.
    pub quad_faces: usize,
    /// Output triangle faces (split from degenerate quads).
    pub triangle_faces: usize,
    /// Output total faces (quads + triangles).
    pub total_faces: usize,
    /// Quad share of output faces.
    pub quad_fraction: f64,
    /// Faces dropped by the largest-component filter
    /// (pocket shells inside sheet folds).
    pub dropped_shell_faces: usize,
    /// Components dropped by the filter.
    pub dropped_shells: usize,
    /// Triangles in the triangulated (GLB) form.
    pub glb_triangles: usize,
    /// Census of the triangulated output.
    pub census: PartCensus,
    /// M1 silhouette identity vs the donor, front view.
    pub m1_front: f32,
    /// M1 side view.
    pub m1_side: f32,
    /// M1 back view.
    pub m1_back: f32,
    /// M2 Chamfer vs the donor, symmetric mean, mm.
    pub chamfer_mean_mm: f64,
    /// M2 Chamfer p95 (the gated figure), mm.
    pub chamfer_p95_mm: f64,
    /// M2 forward mean (output → donor), mm.
    pub chamfer_forward_mean_mm: f64,
    /// M2 reverse mean (donor → output), mm.
    pub chamfer_reverse_mean_mm: f64,
}

/// Everything the stage emits.
pub struct QuadRetopoOutput {
    /// The quad-dominant mesh.
    pub mesh: QuadMesh,
    /// The measured report.
    pub report: QuadRetopoReport,
}

/// Field statistics from one extraction pass.
struct PassStats {
    grid_cells: usize,
    surface_cells: usize,
    inside_cells: usize,
    sign_flips: usize,
    checkerboards_remaining: usize,
    skipped_quads: usize,
    projected_vertices: usize,
    unprojected_vertices: usize,
    split_quads: usize,
    weld_candidates: usize,
    welded_pairs: usize,
    weld_refusals: usize,
    dropped_nonmanifold_faces: usize,
    dropped_faces: usize,
    dropped_shell_faces: usize,
    dropped_shells: usize,
}

/// Sparse uniform-grid accelerator over the donor's
/// triangles for closest-point projection: each donor face
/// is bucketed into every grid cell its AABB touches, but
/// only occupied cells get a bucket — a dense offset array
/// over the whole volume would cost 4 bytes per grid cell
/// (≈2.1 GiB at the character-scale grid), while occupied
/// cells number ≈ the surface cells. Buckets are CSR over
/// the occupied cells: (cell, face) pairs sorted by cell
/// then face index, so bucket contents are in ascending
/// face index and closest-point ties resolve to the lowest
/// face index deterministically. Bucket lookup is a binary
/// search over the occupied cell list.
struct DonorGrid {
    origin: [f32; 3],
    cell: f32,
    dims: [usize; 3],
    /// Occupied linear cell indices, ascending.
    cells: Vec<u64>,
    /// Bucket start per occupied cell, plus the sentinel.
    offsets: Vec<u32>,
    /// Face indices, bucket by bucket.
    faces: Vec<u32>,
}

impl DonorGrid {
    /// Outermost search ring for closest-point queries
    /// (Chebyshev distance in cells from the query cell).
    const MAX_RING: isize = 4;

    fn build(positions: &[[f32; 3]], indices: &[u32], cell: f32) -> DonorGrid {
        let (min, max) = crate::geom::bounds(positions);
        let mut dims = [0_usize; 3];
        let mut origin = [0.0_f32; 3];
        for axis in 0..3 {
            dims[axis] = ((max[axis] - min[axis]) / cell).ceil() as usize + 4;
            origin[axis] = min[axis] - 2.0 * cell;
        }
        let range_of = |face: &[u32]| -> ([usize; 3], [usize; 3]) {
            let mut lo = [usize::MAX; 3];
            let mut hi = [0_usize; 3];
            for &vertex in face {
                let point = positions[vertex as usize];
                for axis in 0..3 {
                    let coord = ((point[axis] - origin[axis]) / cell).floor() as isize;
                    let clamped = coord.clamp(0, dims[axis] as isize - 1) as usize;
                    lo[axis] = lo[axis].min(clamped);
                    hi[axis] = hi[axis].max(clamped);
                }
            }
            (lo, hi)
        };
        let linear = |i: usize, j: usize, k: usize| ((k * dims[1] + j) * dims[0] + i) as u64;
        let mut pairs: Vec<(u64, u32)> = Vec::new();
        for (face_index, face) in indices.chunks_exact(3).enumerate() {
            let (lo, hi) = range_of(face);
            for k in lo[2]..=hi[2] {
                for j in lo[1]..=hi[1] {
                    for i in lo[0]..=hi[0] {
                        pairs.push((linear(i, j, k), face_index as u32));
                    }
                }
            }
        }
        pairs.sort_unstable();
        let mut cells: Vec<u64> = Vec::new();
        let mut offsets: Vec<u32> = Vec::new();
        let mut faces: Vec<u32> = Vec::with_capacity(pairs.len());
        for (cell_key, face) in pairs {
            if cells.last() != Some(&cell_key) {
                cells.push(cell_key);
                offsets.push(faces.len() as u32);
            }
            faces.push(face);
        }
        offsets.push(faces.len() as u32);
        DonorGrid {
            origin,
            cell,
            dims,
            cells,
            offsets,
            faces,
        }
    }

    fn cell_of(&self, point: [f32; 3]) -> [usize; 3] {
        let mut cell = [0_usize; 3];
        for axis in 0..3 {
            let coord = ((point[axis] - self.origin[axis]) / self.cell).floor() as isize;
            cell[axis] = coord.clamp(0, self.dims[axis] as isize - 1) as usize;
        }
        cell
    }

    /// The faces bucketed in cell (i, j, k); empty when the
    /// cell is unoccupied.
    fn bucket(&self, i: usize, j: usize, k: usize) -> &[u32] {
        let key = ((k * self.dims[1] + j) * self.dims[0] + i) as u64;
        match self.cells.binary_search(&key) {
            Ok(slot) => &self.faces[self.offsets[slot] as usize..self.offsets[slot + 1] as usize],
            Err(_) => &[],
        }
    }

    /// Exact closest point on any donor triangle to `point`.
    /// Cells are searched in expanding Chebyshev rings
    /// around the point's cell; the search stops once the
    /// best distance found cannot be improved by any later
    /// ring (a ring-r cell is at least (r − 1) cells away),
    /// and gives up at ring [`Self::MAX_RING`] — a vertex
    /// still unreached is reported unprojected by the
    /// caller, never silently placed. The ring cap binds
    /// because the field's inward bias is ≈1.5 cells with a
    /// tail past 2 (measured on the sphere control: 28 of
    /// ~2,100 vertices unreached at a 2-ring cap). Ties keep
    /// the lowest face index (bucket order + strict
    /// improvement).
    fn closest_point(
        &self,
        point: [f32; 3],
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Option<[f32; 3]> {
        let centre = self.cell_of(point);
        let mut best: Option<(f32, [f32; 3])> = None;
        for ring in 0_isize..=Self::MAX_RING {
            if ring >= 2 {
                if let Some((best_dist2, _)) = best {
                    let min_reach = (ring - 1) as f32 * self.cell;
                    if best_dist2 <= min_reach * min_reach {
                        break;
                    }
                }
            }
            for dk in -ring..=ring {
                for dj in -ring..=ring {
                    for di in -ring..=ring {
                        if di.abs().max(dj.abs()).max(dk.abs()) != ring {
                            continue;
                        }
                        let (ci, cj, ck) = (
                            centre[0] as isize + di,
                            centre[1] as isize + dj,
                            centre[2] as isize + dk,
                        );
                        if ci < 0
                            || cj < 0
                            || ck < 0
                            || ci as usize >= self.dims[0]
                            || cj as usize >= self.dims[1]
                            || ck as usize >= self.dims[2]
                        {
                            continue;
                        }
                        for &face_index in self.bucket(ci as usize, cj as usize, ck as usize) {
                            let face =
                                &indices[face_index as usize * 3..face_index as usize * 3 + 3];
                            let candidate = closest_point_on_triangle(
                                point,
                                positions[face[0] as usize],
                                positions[face[1] as usize],
                                positions[face[2] as usize],
                            );
                            let delta = [
                                candidate[0] - point[0],
                                candidate[1] - point[1],
                                candidate[2] - point[2],
                            ];
                            let dist2 =
                                delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
                            if best.is_none_or(|(best_dist2, _)| dist2 < best_dist2) {
                                best = Some((dist2, candidate));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, candidate)| candidate)
    }
}

/// Closest point on the triangle (a, b, c) to `point`
/// (Ericson's region tests, RTCD 5.1.5).
fn closest_point_on_triangle(point: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    fn sub(u: [f32; 3], v: [f32; 3]) -> [f32; 3] {
        [u[0] - v[0], u[1] - v[1], u[2] - v[2]]
    }
    fn dot(u: [f32; 3], v: [f32; 3]) -> f32 {
        u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
    }
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(point, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(point, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
    }
    let cp = sub(point, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [
            b[0] + (c[0] - b[0]) * w,
            b[1] + (c[1] - b[1]) * w,
            b[2] + (c[2] - b[2]) * w,
        ];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

/// The cell range a face's AABB covers on `grid`
/// (inclusive, clamped) — the same rasterization the
/// surface marking uses, computed here for the ray-vote
/// sweeps.
fn face_cell_range(
    grid: &remesh::Grid,
    positions: &[[f32; 3]],
    face: &[u32],
) -> ([usize; 3], [usize; 3]) {
    let mut lo = [usize::MAX; 3];
    let mut hi = [0_usize; 3];
    for &vertex in face {
        let point = positions[vertex as usize];
        for axis in 0..3 {
            let coord = ((point[axis] - grid.origin[axis]) / grid.cell).floor();
            let clamped = coord.max(0.0) as usize;
            let clamped = clamped.min(grid.dims[axis] - 1);
            lo[axis] = lo[axis].min(clamped);
            hi[axis] = hi[axis].max(clamped);
        }
    }
    (lo, hi)
}

/// Ray-parity classification (module docs, "Classification").
/// For each axis, a cell centre is inside along that axis
/// when a ray along +axis from the centre crosses the
/// donor sheet an odd number of times; a cell is INSIDE
/// when at least two of the three axes vote inside.
/// Surface-marked cells keep CLASS_SURFACE.
///
/// Crossings are gathered per grid row: a triangle
/// contributes a crossing to a row when the row's centre
/// line passes through the triangle's projection onto the
/// plane perpendicular to the axis; the crossing's axis
/// coordinate is the barycentric interpolation.
/// Triangles parallel to the axis (zero projected area)
/// cannot be crossed and are skipped for that axis. Per
/// row, crossings are sorted and swept once, so total
/// work is linear in cells plus crossings. A centre
/// exactly on a shared sheet edge can be counted by both
/// neighbours — a parity error on one axis, absorbed by
/// the majority vote; the rule is fixed, so runs are
/// deterministic.
fn classify_ray_vote(
    grid: &remesh::Grid,
    positions: &[[f32; 3]],
    indices: &[u32],
    class: &mut [u8],
) {
    let dims = grid.dims;
    let mut votes = vec![0_u8; grid.cell_count()];
    for axis in 0..3 {
        let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
        let rows = dims[b] * dims[c];
        let mut crossings: Vec<Vec<f32>> = vec![Vec::new(); rows];
        for face in indices.chunks_exact(3) {
            let p = [
                positions[face[0] as usize],
                positions[face[1] as usize],
                positions[face[2] as usize],
            ];
            let denom = (p[1][b] - p[0][b]) * (p[2][c] - p[0][c])
                - (p[2][b] - p[0][b]) * (p[1][c] - p[0][c]);
            if denom == 0.0 {
                continue;
            }
            let (lo, hi) = face_cell_range(grid, positions, face);
            for jc in lo[c]..=hi[c] {
                let centre_c = grid.origin[c] + (jc as f32 + 0.5) * grid.cell;
                for jb in lo[b]..=hi[b] {
                    let centre_b = grid.origin[b] + (jb as f32 + 0.5) * grid.cell;
                    let u = ((centre_b - p[0][b]) * (p[2][c] - p[0][c])
                        - (p[2][b] - p[0][b]) * (centre_c - p[0][c]))
                        / denom;
                    let v = ((p[1][b] - p[0][b]) * (centre_c - p[0][c])
                        - (centre_b - p[0][b]) * (p[1][c] - p[0][c]))
                        / denom;
                    if u >= 0.0 && v >= 0.0 && u + v <= 1.0 {
                        let cross = p[0][axis]
                            + u * (p[1][axis] - p[0][axis])
                            + v * (p[2][axis] - p[0][axis]);
                        crossings[jc * dims[b] + jb].push(cross);
                    }
                }
            }
        }
        for jc in 0..dims[c] {
            for jb in 0..dims[b] {
                let row = &mut crossings[jc * dims[b] + jb];
                if row.is_empty() {
                    continue;
                }
                row.sort_unstable_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
                let mut ahead = row.len();
                let mut next = 0_usize;
                for ja in 0..dims[axis] {
                    let (i, j, k) = match axis {
                        0 => (ja, jb, jc),
                        1 => (jc, ja, jb),
                        _ => (jb, jc, ja),
                    };
                    let centre_a = grid.origin[axis] + (ja as f32 + 0.5) * grid.cell;
                    while next < row.len() && row[next] <= centre_a {
                        next += 1;
                        ahead -= 1;
                    }
                    if ahead % 2 == 1 {
                        votes[grid.cell_index(i, j, k)] += 1;
                    }
                }
            }
        }
    }
    for (index, value) in class.iter_mut().enumerate() {
        if *value != CLASS_SURFACE {
            *value = if votes[index] >= 2 {
                CLASS_INSIDE
            } else {
                CLASS_OUTSIDE
            };
        }
    }
}

/// Run one field build + quad extraction at a fixed cell
/// size: the remesh stage's grid, marking, layer and node
/// machinery, with ray-parity classification in place of
/// the flood (module docs, "Classification").
/// The weld candidate in one dropped half: its closest
/// vertex pair, when the pair lies within
/// [`WELD_PAIR_REL_EPS`] of the half's longest edge —
/// the pair the projection collapsed onto one donor
/// point. Returned as (lower, higher) index.
fn coincident_pair(positions: &[[f32; 3]], tri: [u32; 3]) -> Option<(u32, u32)> {
    let [x, y, z] = tri;
    let px = positions[x as usize];
    let py = positions[y as usize];
    let pz = positions[z as usize];
    let dist = |p: [f32; 3], q: [f32; 3]| {
        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    let (dxy, dyz, dzx) = (dist(px, py), dist(py, pz), dist(pz, px));
    let longest = dxy.max(dyz).max(dzx);
    if longest <= 0.0 {
        return None;
    }
    let (pair, min_pair) = if dxy <= dyz && dxy <= dzx {
        ((x, y), dxy)
    } else if dyz <= dzx {
        ((y, z), dyz)
    } else {
        ((z, x), dzx)
    };
    if min_pair <= WELD_PAIR_REL_EPS * longest {
        let (u, v) = pair;
        Some(if u < v { (u, v) } else { (v, u) })
    } else {
        None
    }
}

/// Weld coincident projected vertex pairs harvested
/// from dropped degenerate halves.
///
/// Why: on a folded-sheet donor the projection snaps
/// adjacent nets vertices onto the same donor point —
/// a crease point, a fold neck, a thin strand — and
/// every quad half spanning such a pair goes degenerate
/// and is dropped, tearing a hole whose rim the census
/// counts as boundary edges. The attribution on the
/// donor of record (accepted pass): 11,881 of 16,263
/// dropped halves are coincident-pair collapses, and
/// all 20,541 pre-filter boundary edges are edges of a
/// dropped half. Welding a pair — merging the two
/// vertex indices everywhere — sews the rim: the kept
/// faces on both sides of the tear come to share the
/// merged vertex, so their rim edges pair up and stop
/// being boundary. The merge moves no geometry beyond
/// the pair's own separation (≤ [`WELD_PAIR_REL_EPS`]
/// of the half's longest edge, micrometres at the
/// character cell).
///
/// Validation, per candidate, against the live mesh:
/// the merge is refused when any kept half would gain
/// a repeated vertex, any kept half would become
/// degenerate (the census criterion) under the merged
/// positions, or any edge would exceed two incident
/// halves. Candidates are processed in sorted order
/// and every check resolves through the union-find of
/// already-applied welds, so the pass is
/// deterministic. Returns (applied, refused); a pair
/// already in one class counts as applied.
///
fn weld_coincident_pairs(
    positions: &[[f32; 3]],
    quads: &mut [[u32; 4]],
    triangles: &mut [[u32; 3]],
    candidates: &[(u32, u32)],
) -> (usize, usize) {
    // Kept halves in a fixed order: the (0,1,2) and
    // (0,2,3) halves of each quad, then the split
    // triangles. A half's identity is its slot here;
    // the weld resolves its vertices through `parent`
    // at every use.
    let mut halves: Vec<[u32; 3]> = Vec::with_capacity(quads.len() * 2 + triangles.len());
    for quad in quads.iter() {
        halves.push([quad[0], quad[1], quad[2]]);
        halves.push([quad[0], quad[2], quad[3]]);
    }
    for tri in triangles.iter() {
        halves.push(*tri);
    }
    if halves.is_empty() || candidates.is_empty() {
        return (0, 0);
    }
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            let next = parent[parent[x as usize] as usize];
            parent[x as usize] = next;
            x = parent[x as usize];
        }
        x
    }
    fn edge_key(u: u32, v: u32) -> (u32, u32) {
        if u < v { (u, v) } else { (v, u) }
    }
    let vertex_count = positions.len();
    let mut parent: Vec<u32> = (0..vertex_count as u32).collect();
    // Class members per root (only roots carry a list).
    let mut members: Vec<Vec<u32>> = (0..vertex_count as u32).map(|v| vec![v]).collect();
    // Halves touching each vertex, by original index.
    let mut vertex_halves: Vec<Vec<usize>> = vec![Vec::new(); vertex_count];
    for (hi, half) in halves.iter().enumerate() {
        for &v in half {
            vertex_halves[v as usize].push(hi);
        }
    }
    // Edge incidence over the halves (parent is the
    // identity here, so original == resolved).
    let mut incidence: std::collections::HashMap<(u32, u32), u32> =
        std::collections::HashMap::new();
    for half in &halves {
        for (u, v) in [(half[0], half[1]), (half[1], half[2]), (half[2], half[0])] {
            *incidence.entry(edge_key(u, v)).or_insert(0) += 1;
        }
    }
    let mut order: Vec<(u32, u32)> = candidates.to_vec();
    order.sort_unstable();
    order.dedup();
    let mut applied = 0_usize;
    let mut refused = 0_usize;
    for (x, y) in order {
        let rx = find(&mut parent, x);
        let ry = find(&mut parent, y);
        if rx == ry {
            applied += 1;
            continue;
        }
        // Merge the higher root into the lower, so the
        // surviving index is the class's smallest member
        // and the surviving position is deterministic.
        let (keep, drop) = if rx < ry { (rx, ry) } else { (ry, rx) };
        // Affected halves: those touching either class.
        let mut affected: Vec<usize> = Vec::new();
        for &m in members[keep as usize]
            .iter()
            .chain(members[drop as usize].iter())
        {
            affected.extend_from_slice(&vertex_halves[m as usize]);
        }
        affected.sort_unstable();
        affected.dedup();
        // The affected halves' resolved edges, pre-merge.
        let mut before: Vec<[(u32, u32); 3]> = Vec::with_capacity(affected.len());
        for &hi in &affected {
            let h = halves[hi];
            let (a, b, c) = (
                find(&mut parent, h[0]),
                find(&mut parent, h[1]),
                find(&mut parent, h[2]),
            );
            before.push([edge_key(a, b), edge_key(b, c), edge_key(c, a)]);
        }
        // Tentative merge; reverted on any refusal.
        parent[drop as usize] = keep;
        let mut ok = true;
        // (a) No kept half gains a repeated vertex or
        // goes degenerate under the merged positions.
        for &hi in &affected {
            let h = halves[hi];
            let (a, b, c) = (
                find(&mut parent, h[0]),
                find(&mut parent, h[1]),
                find(&mut parent, h[2]),
            );
            if a == b || b == c || a == c || face_is_degenerate(positions, a, b, c) {
                ok = false;
                break;
            }
        }
        // (b) No edge exceeds two incident halves.
        if ok {
            let mut delta: std::collections::HashMap<(u32, u32), i64> =
                std::collections::HashMap::new();
            for (slot, &hi) in affected.iter().enumerate() {
                for key in before[slot] {
                    *delta.entry(key).or_insert(0) -= 1;
                }
                let h = halves[hi];
                let (a, b, c) = (
                    find(&mut parent, h[0]),
                    find(&mut parent, h[1]),
                    find(&mut parent, h[2]),
                );
                for key in [edge_key(a, b), edge_key(b, c), edge_key(c, a)] {
                    *delta.entry(key).or_insert(0) += 1;
                }
            }
            for (key, d) in &delta {
                if incidence.get(key).copied().unwrap_or(0) as i64 + *d > 2 {
                    ok = false;
                    break;
                }
            }
            if ok {
                for (key, d) in delta {
                    let entry = incidence.entry(key).or_insert(0);
                    *entry = (*entry as i64 + d) as u32;
                    if *entry == 0 {
                        incidence.remove(&key);
                    }
                }
            }
        }
        if ok {
            let dropped_members = std::mem::take(&mut members[drop as usize]);
            members[keep as usize].extend(dropped_members);
            applied += 1;
        } else {
            parent[drop as usize] = drop;
            refused += 1;
        }
    }
    if applied > 0 {
        for quad in quads.iter_mut() {
            for v in quad.iter_mut() {
                *v = find(&mut parent, *v);
            }
        }
        for tri in triangles.iter_mut() {
            for v in tri.iter_mut() {
                *v = find(&mut parent, *v);
            }
        }
    }
    (applied, refused)
}

/// Manifold repair: drop kept halves until no edge
/// carries more than two incident halves.
///
/// The extraction's fold double-cover can survive the
/// degenerate conversion as distinct sheets sharing an
/// edge once the fold-aware projection separates the
/// copies onto their own sheets (measured on the donor
/// of record: 16 edges at 3–4 incident halves, several
/// with a far-flung third vertex — the stray sheets
/// that also drive the forward Chamfer tail). For each
/// over-subscribed edge, in sorted edge order, the
/// incident half whose third vertex lies farthest from
/// the edge is dropped — the sheet that jumped — until
/// the edge is manifold again. Dropping only ever
/// lowers other edges' counts, so one pass restores
/// the invariant. Deterministic: sorted edges, and
/// distance ties break to the higher half slot.
/// Returns the number of halves dropped.
fn drop_nonmanifold_halves(
    positions: &[[f32; 3]],
    quads: &mut Vec<[u32; 4]>,
    triangles: &mut Vec<[u32; 3]>,
) -> usize {
    // Halves in the weld's fixed order: the (0,1,2) and
    // (0,2,3) halves of each quad, then the triangles.
    // The rebuild below walks the same order by slot.
    let mut halves: Vec<[u32; 3]> = Vec::with_capacity(quads.len() * 2 + triangles.len());
    for quad in quads.iter() {
        halves.push([quad[0], quad[1], quad[2]]);
        halves.push([quad[0], quad[2], quad[3]]);
    }
    for tri in triangles.iter() {
        halves.push(*tri);
    }
    if halves.is_empty() {
        return 0;
    }
    fn edge_key(u: u32, v: u32) -> (u32, u32) {
        if u < v { (u, v) } else { (v, u) }
    }
    let mut edge_halves: std::collections::HashMap<(u32, u32), Vec<usize>> =
        std::collections::HashMap::new();
    for (hi, half) in halves.iter().enumerate() {
        for (u, v) in [(half[0], half[1]), (half[1], half[2]), (half[2], half[0])] {
            edge_halves.entry(edge_key(u, v)).or_default().push(hi);
        }
    }
    let mut edges: Vec<(u32, u32)> = edge_halves.keys().copied().collect();
    edges.sort_unstable();
    let mut alive: Vec<bool> = vec![true; halves.len()];
    let mut incidence: std::collections::HashMap<(u32, u32), usize> = edge_halves
        .iter()
        .map(|(key, list)| (*key, list.len()))
        .collect();
    let mut dropped = 0_usize;
    for edge in edges {
        while incidence.get(&edge).copied().unwrap_or(0) > 2 {
            // The incident alive half whose third vertex
            // lies farthest from the edge's midpoint.
            let pa = positions[edge.0 as usize];
            let pb = positions[edge.1 as usize];
            let mid = [
                (pa[0] + pb[0]) * 0.5,
                (pa[1] + pb[1]) * 0.5,
                (pa[2] + pb[2]) * 0.5,
            ];
            let mut victim: Option<(f32, usize)> = None;
            for &hi in &edge_halves[&edge] {
                if !alive[hi] {
                    continue;
                }
                let half = halves[hi];
                let third = [half[0], half[1], half[2]]
                    .into_iter()
                    .find(|&v| v != edge.0 && v != edge.1)
                    .expect("a half on the edge has a third vertex off it");
                let p = positions[third as usize];
                let d = [p[0] - mid[0], p[1] - mid[1], p[2] - mid[2]];
                let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                let better = match victim {
                    None => true,
                    Some((best_dist, best_hi)) => {
                        dist > best_dist || (dist == best_dist && hi > best_hi)
                    }
                };
                if better {
                    victim = Some((dist, hi));
                }
            }
            let Some((_, hi)) = victim else {
                break;
            };
            alive[hi] = false;
            dropped += 1;
            let half = halves[hi];
            for (u, v) in [(half[0], half[1]), (half[1], half[2]), (half[2], half[0])] {
                *incidence.entry(edge_key(u, v)).or_insert(0) -= 1;
            }
        }
    }
    if dropped == 0 {
        return 0;
    }
    // Rebuild: a quad with both halves alive stays a
    // quad; with one alive it becomes that triangle;
    // with none it vanishes. Triangles keep or vanish.
    let mut new_quads: Vec<[u32; 4]> = Vec::with_capacity(quads.len());
    let mut new_triangles: Vec<[u32; 3]> = Vec::with_capacity(triangles.len());
    let mut slot = 0_usize;
    for quad in quads.iter() {
        let (h0, h1) = (alive[slot], alive[slot + 1]);
        match (h0, h1) {
            (true, true) => new_quads.push(*quad),
            (true, false) => new_triangles.push([quad[0], quad[1], quad[2]]),
            (false, true) => new_triangles.push([quad[0], quad[2], quad[3]]),
            (false, false) => {}
        }
        slot += 2;
    }
    for tri in triangles.iter() {
        if alive[slot] {
            new_triangles.push(*tri);
        }
        slot += 1;
    }
    *quads = new_quads;
    *triangles = new_triangles;
    dropped
}

fn extract_at_cell(
    positions: &[[f32; 3]],
    indices: &[u32],
    cell_m: f32,
) -> Result<(QuadMesh, PassStats)> {
    let grid = remesh::make_grid(positions, cell_m)?;
    let mut true_class = vec![CLASS_UNKNOWN; grid.cell_count()];
    remesh::mark_surface_cells(&grid, positions, indices, &mut true_class);
    let surface_cells = true_class
        .iter()
        .filter(|&&value| value == CLASS_SURFACE)
        .count();
    let mut class = true_class.clone();
    classify_ray_vote(&grid, positions, indices, &mut class);
    let inside_cells = class.iter().filter(|&&value| value == CLASS_INSIDE).count();
    let vote: Vec<i8> = class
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
    let layer = remesh::layers_from_seeds(&grid, &true_surface_seeds);
    let mut field = remesh::node_field(&grid, &vote, &layer);
    let checkers = remesh::eliminate_checkerboards(&grid, &mut field);
    let (mut out_positions, raw_quads, skipped_quads) =
        remesh::extract_surface_quads(&grid, &field);

    // Projection: the field's zero level is biased inward
    // (module docs); every nets vertex is moved to its exact
    // closest point on the donor. A vertex with no donor
    // triangle in reach keeps its nets position and is
    // counted, never silently placed.
    let donor_grid = DonorGrid::build(positions, indices, cell_m);
    let mut projected_vertices = 0_usize;
    let mut unprojected_vertices = 0_usize;
    for vertex in out_positions.iter_mut() {
        match donor_grid.closest_point(*vertex, positions, indices) {
            Some(point) => {
                *vertex = point;
                projected_vertices += 1;
            }
            None => {
                unprojected_vertices += 1;
            }
        }
    }
    // Degenerate conversion: a quad survives whole only when
    // it has four distinct vertices and both diagonal halves
    // pass the census degeneracy criterion; otherwise its
    // surviving halves are emitted as triangles, counted.
    let mut quads: Vec<[u32; 4]> = Vec::with_capacity(raw_quads.len());
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut split_quads = 0_usize;
    let mut dropped_faces = 0_usize;
    let mut weld_candidates: Vec<(u32, u32)> = Vec::new();
    for quad in raw_quads {
        let [a, b, c, d] = quad;
        let repeated = a == b || b == c || c == d || d == a || a == c || b == d;
        if !repeated
            && !face_is_degenerate(&out_positions, a, b, c)
            && !face_is_degenerate(&out_positions, a, c, d)
        {
            quads.push(quad);
            continue;
        }
        split_quads += 1;
        for triangle in [[a, b, c], [a, c, d]] {
            let [x, y, z] = triangle;
            if x == y || y == z || x == z || face_is_degenerate(&out_positions, x, y, z) {
                dropped_faces += 1;
                if x != y && y != z && x != z {
                    if let Some(pair) = coincident_pair(&out_positions, triangle) {
                        weld_candidates.push(pair);
                    }
                }
            } else {
                triangles.push(triangle);
            }
        }
    }

    // Weld: sew the tears the projection opened (see
    // weld_coincident_pairs). Runs on the kept faces
    // only; the dropped halves stay dropped and counted
    // — the weld closes their rims, it does not
    // resurrect them.
    let weld_candidate_count = weld_candidates.len();
    let (welded_pairs, weld_refusals) =
        weld_coincident_pairs(&out_positions, &mut quads, &mut triangles, &weld_candidates);

    // Manifold repair: whatever still shares an edge
    // beyond two sheets — the separated fold
    // double-cover — loses its stray halves here.
    let dropped_nonmanifold_faces =
        drop_nonmanifold_halves(&out_positions, &mut quads, &mut triangles);

    let mut mesh = QuadMesh {
        positions: out_positions,
        quads,
        triangles,
    };
    // One mesh: pocket shells inside sheet folds are
    // dropped, counted in the stats (module docs).
    let (dropped_shell_faces, dropped_shells) = mesh.keep_largest_component();
    let stats = PassStats {
        grid_cells: grid.cell_count(),
        surface_cells,
        inside_cells,
        sign_flips: checkers.flips,
        checkerboards_remaining: checkers.remaining,
        skipped_quads,
        projected_vertices,
        unprojected_vertices,
        split_quads,
        weld_candidates: weld_candidate_count,
        welded_pairs,
        weld_refusals,
        dropped_nonmanifold_faces,
        dropped_faces,
        dropped_shell_faces,
        dropped_shells,
    };
    Ok((mesh, stats))
}

/// Run the quad retopo stage over one merged world-space
/// geometry (positions + triangle indices) at generator
/// density. The stage's contract, bounds and budget
/// discipline are in the module docs; every gate number
/// lands in the returned report.
pub fn run_quadretopo(
    positions: &[[f32; 3]],
    indices: &[u32],
    options: &QuadRetopoOptions,
) -> Result<QuadRetopoOutput> {
    if options.target_faces == 0 {
        return Err(MeshfitError::GlbStructure {
            detail: "quad retopo target face budget is zero".to_string(),
        });
    }
    if positions.is_empty() || indices.is_empty() {
        return Err(MeshfitError::GlbStructure {
            detail: "quad retopo stage refuses empty geometry".to_string(),
        });
    }
    let area = remesh::mesh_area(positions, indices);
    if !area.is_finite() || area <= 0.0 {
        return Err(MeshfitError::GlbStructure {
            detail: "quad retopo stage refuses a zero-area donor".to_string(),
        });
    }
    // Initial cell from the donor's surface area; corrections
    // rescale by √(faces/target) — faces scale as 1/cell².
    // Total attempts are bounded by the caps together; every
    // attempt is recorded, and the final attempt's mesh is
    // the output, reported as measured whether or not it
    // landed in band.
    let initial_cell = ((area / options.target_faces as f64).sqrt() as f32).clamp(0.000_5, 0.1);
    let (mut mesh, stats, iterations) = {
        let mut cell_m = initial_cell;
        let mut cell_corrections = 0_usize;
        let mut records: Vec<IterationRecord> = Vec::new();
        let mut attempts = 0_usize;
        loop {
            attempts += 1;
            let (pass_mesh, pass_stats) = match extract_at_cell(positions, indices, cell_m) {
                Ok(pair) => pair,
                // A cell finer than the grid cap admits is a
                // solver state, not a stage failure: coarsen
                // and retry (bounded by the attempt cap).
                Err(MeshfitError::TooLarge { .. }) if attempts < ATTEMPTS_MAX => {
                    cell_m = (cell_m * 1.5).clamp(0.000_5, 0.1);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let faces = pass_mesh.face_count();
            records.push(IterationRecord { cell_m, faces });
            let in_band = (faces as f64) >= BAND_LO * options.target_faces as f64
                && (faces as f64) <= BAND_HI * options.target_faces as f64;
            if in_band || attempts >= ATTEMPTS_MAX {
                break (pass_mesh, pass_stats, records);
            }
            if cell_corrections < CELL_ITERATIONS_MAX {
                cell_corrections += 1;
                // A zero-face attempt has no meaningful
                // √(faces/target) factor; coarsen instead —
                // a coarser cell merges sub-cell sheet folds
                // the finer field resolved as separate walls.
                let factor = if faces == 0 {
                    1.5
                } else {
                    ((faces as f64) / options.target_faces as f64).sqrt()
                };
                cell_m = (cell_m * factor as f32).clamp(0.000_5, 0.1);
                continue;
            }
            break (pass_mesh, pass_stats, records);
        }
    };
    if mesh.face_count() == 0 {
        return Err(MeshfitError::GlbStructure {
            detail: "quad retopo stage extracted no faces at any cell tried".to_string(),
        });
    }

    // Global winding: the nets emission is locally wound;
    // the stage's output is outward by the signed-volume
    // test, the same arbiter the remesh stage applies.
    let triangulated = mesh.triangulated();
    if remesh::signed_volume(&triangulated.positions, &triangulated.indices) < 0.0 {
        for quad in mesh.quads.iter_mut() {
            quad.reverse();
        }
        for triangle in mesh.triangles.iter_mut() {
            triangle.swap(1, 2);
        }
    }
    let triangulated = mesh.triangulated();
    let census = triangulated.census("quadretopo");
    let identity: IdentityMeasurement = measure::measure_identity(
        (&triangulated.positions, &triangulated.indices),
        (positions, indices),
        &[],
    );
    let chamfer: ChamferMeasurement = measure::measure_chamfer(
        (&triangulated.positions, &triangulated.indices),
        (positions, indices),
    );
    let report = QuadRetopoReport {
        target_faces: options.target_faces,
        cell_m: iterations
            .last()
            .map_or(initial_cell, |record| record.cell_m),
        iterations,
        grid_cells: stats.grid_cells,
        surface_cells: stats.surface_cells,
        inside_cells: stats.inside_cells,
        sign_flips: stats.sign_flips,
        checkerboards_remaining: stats.checkerboards_remaining,
        skipped_quads: stats.skipped_quads,
        projected_vertices: stats.projected_vertices,
        unprojected_vertices: stats.unprojected_vertices,
        split_quads: stats.split_quads,
        dropped_faces: stats.dropped_faces,
        weld_candidates: stats.weld_candidates,
        welded_pairs: stats.welded_pairs,
        weld_refusals: stats.weld_refusals,
        dropped_nonmanifold_faces: stats.dropped_nonmanifold_faces,
        dropped_shell_faces: stats.dropped_shell_faces,
        dropped_shells: stats.dropped_shells,
        vertex_count: mesh.positions.len(),
        quad_faces: mesh.quads.len(),
        triangle_faces: mesh.triangles.len(),
        total_faces: mesh.face_count(),
        quad_fraction: mesh.quad_fraction(),
        glb_triangles: triangulated.indices.len() / 3,
        census,
        m1_front: identity.front_iou,
        m1_side: identity.side_iou,
        m1_back: identity.back_iou,
        chamfer_mean_mm: f64::from(chamfer.mean) * 1000.0,
        chamfer_p95_mm: f64::from(chamfer.p95) * 1000.0,
        chamfer_forward_mean_mm: f64::from(chamfer.forward_mean) * 1000.0,
        chamfer_reverse_mean_mm: f64::from(chamfer.reverse_mean) * 1000.0,
    };
    Ok(QuadRetopoOutput { mesh, report })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Triangulated UV sphere: a closed, smooth donor at
    /// known density, generated in-test (no fixture files).
    fn uv_sphere(radius: f32, width: usize, height: usize) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for j in 0..=height {
            let phi = std::f32::consts::PI * j as f32 / height as f32;
            for i in 0..=width {
                let theta = 2.0 * std::f32::consts::PI * i as f32 / width as f32;
                positions.push([
                    radius * phi.sin() * theta.cos(),
                    radius * phi.cos(),
                    radius * phi.sin() * theta.sin(),
                ]);
            }
        }
        let stride = (width + 1) as u32;
        for j in 0..height as u32 {
            for i in 0..width as u32 {
                let a = j * stride + i;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        (positions, indices)
    }

    #[test]
    fn sphere_lands_in_band_quad_dominant_and_clean() {
        let (positions, indices) = uv_sphere(0.5, 96, 72);
        let output = run_quadretopo(
            &positions,
            &indices,
            &QuadRetopoOptions {
                target_faces: 2_000,
            },
        )
        .expect("stage runs on a sphere");
        let report = &output.report;
        assert!(
            (report.total_faces as f64) >= BAND_LO * 2_000.0
                && (report.total_faces as f64) <= BAND_HI * 2_000.0,
            "faces {} outside the budget band for 2000",
            report.total_faces
        );
        assert!(
            report.quad_fraction >= 0.90,
            "quad fraction {} below 0.90",
            report.quad_fraction
        );
        assert_eq!(report.census.nonmanifold_edges, 0);
        assert_eq!(report.census.degenerate_faces, 0);
        assert_eq!(report.census.boundary_edges, 0);
        // Projection reached every vertex on a closed donor.
        assert_eq!(report.unprojected_vertices, 0);
        assert_eq!(
            report.projected_vertices + report.unprojected_vertices,
            report.vertex_count
        );
        // Deviation: p95 within one final cell of the donor.
        assert!(
            report.chamfer_p95_mm <= f64::from(report.cell_m) * 1000.0,
            "chamfer p95 {} mm exceeds one cell {} m (mean {}, forward {}, reverse {})",
            report.chamfer_p95_mm,
            report.cell_m,
            report.chamfer_mean_mm,
            report.chamfer_forward_mean_mm,
            report.chamfer_reverse_mean_mm
        );
        assert!(report.m1_front > 0.90, "M1 front {}", report.m1_front);
    }

    #[test]
    fn largest_component_filter_drops_pocket_shells() {
        // Component A: two quads sharing an edge (6
        // vertices). Component B: one lone quad. The filter
        // keeps A, drops B, compacts vertices in order.
        let mut mesh = QuadMesh {
            positions: (0..10).map(|i| [i as f32, 0.0, 0.0]).collect(),
            quads: vec![[0, 1, 2, 3], [1, 4, 5, 2], [6, 7, 8, 9]],
            triangles: Vec::new(),
        };
        let (dropped_faces, dropped_shells) = mesh.keep_largest_component();
        assert_eq!((dropped_faces, dropped_shells), (1, 1));
        assert_eq!(mesh.quads.len(), 2);
        assert_eq!(mesh.positions.len(), 6);
        assert_eq!(mesh.quads[0], [0, 1, 2, 3]);
        assert_eq!(mesh.quads[1], [1, 4, 5, 2]);
    }

    #[test]
    fn ellipsoid_classifies_with_distinct_axis_dims() {
        // Distinct radii per axis → distinct grid dims per
        // axis, so a transposed axis in the ray-vote sweep
        // lands votes in the wrong cells (or out of bounds)
        // instead of cancelling out on a symmetric grid.
        let (mut positions, indices) = uv_sphere(0.5, 96, 72);
        for point in positions.iter_mut() {
            point[1] *= 0.6;
            point[2] *= 0.4;
        }
        let output = run_quadretopo(
            &positions,
            &indices,
            &QuadRetopoOptions { target_faces: 800 },
        )
        .expect("stage runs on an ellipsoid donor");
        let report = &output.report;
        assert_eq!(report.census.boundary_edges, 0);
        assert_eq!(report.census.nonmanifold_edges, 0);
        assert!(
            (report.total_faces as f64) >= BAND_LO * 800.0
                && (report.total_faces as f64) <= BAND_HI * 800.0,
            "faces {} outside the budget band for 800",
            report.total_faces
        );
        assert!(report.quad_fraction >= 0.90);
        assert!(
            report.m1_front > 0.85,
            "M1 front {} — classification placed the surface wrong",
            report.m1_front
        );
    }

    #[test]
    fn open_soup_donor_classifies_by_ray_vote() {
        // The sphere with its top cap cut away: an open
        // sheet-soup donor. Flood classification claims the
        // whole interior through the hole (the bowl dynamic
        // that falsified the flood for this stage); ray-parity
        // voting loses only the rays that pass through the
        // opening, and the majority still classifies the
        // interior. The extraction must be watertight and
        // land in band, quad-dominant.
        let (positions, indices) = uv_sphere(0.5, 96, 72);
        let mut soup: Vec<u32> = Vec::new();
        for face in indices.chunks_exact(3) {
            let centroid_y = (positions[face[0] as usize][1]
                + positions[face[1] as usize][1]
                + positions[face[2] as usize][1])
                / 3.0;
            if centroid_y <= 0.42 {
                soup.extend_from_slice(face);
            }
        }
        let output = run_quadretopo(&positions, &soup, &QuadRetopoOptions { target_faces: 800 })
            .expect("stage runs on an open soup donor");
        let report = &output.report;
        assert_eq!(
            report.census.boundary_edges, 0,
            "extraction not watertight on the open soup donor"
        );
        assert_eq!(report.census.nonmanifold_edges, 0);
        assert!(
            (report.total_faces as f64) >= BAND_LO * 800.0
                && (report.total_faces as f64) <= BAND_HI * 800.0,
            "faces {} outside the budget band for 800",
            report.total_faces
        );
        assert!(
            report.quad_fraction >= 0.90,
            "quad fraction {} below 0.90",
            report.quad_fraction
        );
    }

    #[test]
    fn twin_runs_are_byte_identical() {
        let (positions, indices) = uv_sphere(0.5, 64, 48);
        let options = QuadRetopoOptions {
            target_faces: 1_200,
        };
        let first = run_quadretopo(&positions, &indices, &options).expect("first run");
        let second = run_quadretopo(&positions, &indices, &options).expect("second run");
        let first_tri = first.mesh.triangulated();
        let second_tri = second.mesh.triangulated();
        assert_eq!(first_tri.positions, second_tri.positions);
        assert_eq!(first_tri.indices, second_tri.indices);
        assert_eq!(first.report.total_faces, second.report.total_faces);
        assert_eq!(first.report.cell_m, second.report.cell_m);
    }

    #[test]
    fn budget_scales_with_target() {
        let (positions, indices) = uv_sphere(0.5, 96, 72);
        let coarse = run_quadretopo(
            &positions,
            &indices,
            &QuadRetopoOptions { target_faces: 500 },
        )
        .expect("coarse run");
        let fine = run_quadretopo(
            &positions,
            &indices,
            &QuadRetopoOptions {
                target_faces: 4_000,
            },
        )
        .expect("fine run");
        assert!(coarse.report.total_faces < fine.report.total_faces);
        assert!(coarse.report.cell_m > fine.report.cell_m);
        assert!(coarse.report.quad_fraction >= 0.90);
        assert!(fine.report.quad_fraction >= 0.90);
    }

    #[test]
    fn refusals_are_named() {
        let (positions, indices) = uv_sphere(0.5, 16, 12);
        let zero_target =
            run_quadretopo(&positions, &indices, &QuadRetopoOptions { target_faces: 0 });
        assert!(zero_target.is_err());
        let empty = run_quadretopo(&[], &[], &QuadRetopoOptions { target_faces: 100 });
        assert!(empty.is_err());
    }

    #[test]
    fn weld_sews_a_coincident_rim() {
        // Two quads sharing a geometric edge but no index:
        // the seam between them is two boundary edges.
        // Welding the coincident pairs sews it.
        let positions: Vec<[f32; 3]> = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 0.0, 0.0],
        ];
        let mut quads: Vec<[u32; 4]> = vec![[0, 1, 2, 3], [4, 5, 6, 7]];
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let (applied, refused) =
            weld_coincident_pairs(&positions, &mut quads, &mut triangles, &[(0, 4), (1, 7)]);
        assert_eq!((applied, refused), (2, 0));
        assert_eq!(quads[1], [0, 5, 6, 1]);
        let mesh = QuadMesh {
            positions,
            quads,
            triangles,
        };
        let census = mesh.triangulated().census("weld-test");
        assert_eq!(census.boundary_edges, 6);
        assert_eq!(census.nonmanifold_edges, 0);
        assert_eq!(census.degenerate_faces, 0);
    }

    #[test]
    fn weld_refuses_a_nonmanifold_merge() {
        // Quads A and B already share edge (0,1) as
        // indices (two incident halves). Quad C carries
        // the coincident copy (4,7) of the same edge.
        // Welding (0,4) is safe; welding (1,7) after it
        // would put a third half on edge (0,1) — refused.
        let positions: Vec<[f32; 3]> = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [1.0, 2.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, -1.0, 0.0],
            [0.0, -1.0, 0.0],
        ];
        let mut quads: Vec<[u32; 4]> = vec![[0, 1, 2, 3], [1, 0, 8, 9], [4, 7, 6, 5]];
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        let (applied, refused) =
            weld_coincident_pairs(&positions, &mut quads, &mut triangles, &[(0, 4), (1, 7)]);
        assert_eq!((applied, refused), (1, 1));
        assert_eq!(quads[2], [0, 7, 6, 5]);
    }

    /// A U-channel donor: the boundary surface (as soup)
    /// of a union of cubes forming a U in plan — walls
    /// one cube thick, a two-cube channel between them —
    /// extruded four cubes high. Thin walls and a narrow
    /// channel: fold geometry at extraction scale.
    fn u_channel_donor() -> (Vec<[f32; 3]>, Vec<u32>) {
        let filled = |i: usize, j: usize| i == 0 || i == 3 || j == 0;
        let (nx, nz, ny) = (4_usize, 4_usize, 4_usize);
        let s = 0.075_f32;
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let mut quad = |positions: &mut Vec<[f32; 3]>, indices: &mut Vec<u32>, c: [[f32; 3]; 4]| {
            let base = positions.len() as u32;
            positions.extend_from_slice(&c);
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        for k in 0..ny {
            for j in 0..nz {
                for i in 0..nx {
                    if !filled(i, j) {
                        continue;
                    }
                    let (x0, x1) = (i as f32 * s, (i + 1) as f32 * s);
                    let (y0, y1) = (k as f32 * s, (k + 1) as f32 * s);
                    let (z0, z1) = (j as f32 * s, (j + 1) as f32 * s);
                    if i == 0 || !filled(i - 1, j) {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                        );
                    }
                    if i + 1 >= nx || !filled(i + 1, j) {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
                        );
                    }
                    if j == 0 || !filled(i, j - 1) {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                        );
                    }
                    if j + 1 >= nz || !filled(i, j + 1) {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                        );
                    }
                    if k == 0 {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x0, y0, z0], [x0, y0, z1], [x1, y0, z1], [x1, y0, z0]],
                        );
                    }
                    if k + 1 >= ny {
                        quad(
                            &mut positions,
                            &mut indices,
                            [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                        );
                    }
                }
            }
        }
        (positions, indices)
    }

    #[test]
    fn manifold_repair_drops_the_jumped_sheet() {
        // Three triangles on edge (0,1): two local, one
        // whose third vertex sits far away. The repair
        // drops the far one and keeps the manifold pair.
        let positions: Vec<[f32; 3]> = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.5, 1.0, 0.0],
            [0.5, -1.0, 0.0],
            [0.5, 40.0, 0.0],
        ];
        let mut quads: Vec<[u32; 4]> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = vec![[0, 1, 2], [1, 0, 3], [0, 1, 4]];
        let dropped = drop_nonmanifold_halves(&positions, &mut quads, &mut triangles);
        assert_eq!(dropped, 1);
        assert_eq!(triangles, vec![[0, 1, 2], [1, 0, 3]]);
    }

    #[test]
    fn folded_channel_donor_keeps_invariants() {
        let (positions, indices) = u_channel_donor();
        let output = run_quadretopo(
            &positions,
            &indices,
            &QuadRetopoOptions { target_faces: 200 },
        )
        .expect("stage runs on the channel donor");
        let report = &output.report;
        assert_eq!(report.census.nonmanifold_edges, 0);
        assert_eq!(report.census.degenerate_faces, 0);
        assert!(
            report.welded_pairs > 0,
            "the weld never engaged on the channel donor: welds {}",
            report.welded_pairs
        );
    }
}
