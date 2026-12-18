//! Recursive subdivision — the deterministic fractal-mesh
//! generator re-authored from the `rec_subdivision` Geometry
//! Nodes group (sagado / Alex Martinelli; Gumroad run-2
//! artefact RUN2-13, ruled ADAPT 2026-12-10). The behavioural
//! spec was read from the .blend's node structure with the
//! estate census tooling (node/interface/link dump only; the
//! group was never evaluated and no third-party code was
//! executed). Licence: no licence recorded for the artefact
//! (the estate NO-LICENCE STANDARD applies; the absence is
//! recorded as-is).
//!
//! Mechanism, as censused. A repeat loop runs
//! `10 * depth` iterations. Each iteration draws one face
//! uniformly at random (draw id 0, seeded by the 1-based
//! iteration counter), and — unless the face's area is below
//! `min_area_face` — bisects it with the `subdivide_face`
//! worker: per-iteration draws (id = the seed state, which
//! starts at `seed` and increments by 1 per iteration) give a
//! corner `shift` in 0..=2 and two edge ratios in
//! `[min_edge_ratio, max_edge_ratio]`. The worker replaces the
//! quad by two quads cut by a segment joining a point on loop
//! edge `shift` to a point on loop edge `shift + 2`; the cut
//! points sit at the drawn ratios (see [`subdivide_face`] for
//! the exact corner arithmetic). Subdivided faces are stamped
//! with the source's `iter_fact` face attribute,
//! `iteration / (10 * depth)`. After the loop the whole mesh
//! is welded by a merge-by-distance pass at 0.001, exactly as
//! the source's output stage does.
//!
//! Contract ([`subdivide`]): the inputs are the mesh, a
//! [`Params`] carrying the named **depth** and **seed**, and
//! the ratio/area knobs at their source defaults. The same
//! (mesh, depth, seed, params) always yields the same output
//! — integer draws, no wall clock, no hash-map iteration
//! order. Depth is bounded by [`DEPTH_MAX`]; exceeding it (or
//! any other contract breach) is a typed refusal
//! ([`MeshfitError::RecSubdivRefused`] with a named `code`),
//! never a panic and never an unbounded recursion — the
//! "recursion" is a bounded iteration by construction.
//!
//! Stated deviations from the source (lane record, SPEC §5):
//! (1) the RNG is an estate hash draw with the source's
//! (id, seed) structure and ranges; Blender's own Random Value
//! hash is not reproduced, so bit-parity of the *draws* is not
//! claimed — parity is counts and invariants. (2) The source's
//! worker is quad-specific (its wrap constants are 4); a drawn
//! non-quad face makes the iteration a no-op in the port, the
//! same shape as the area gate's no-op, where the source's
//! arithmetic is simply undefined. (3) The port subdivides in
//! place with cut points computed once per edge instead of the
//! source's split/join/merge detour; the final
//! merge-by-distance pass is applied to the whole output, so
//! the resulting topology is the source's post-merge
//! topology. (4) `depth` is the source's `Iterations (x10)`
//! input: total bisections = `10 * depth`.

use crate::error::MeshfitError;
use crate::segmentation::mesh::Mesh as TriMesh;
use crate::segmentation::sha256::sha256_hex;

/// Deepest accepted `depth` (the source's `Iterations (x10)`
/// input). Total bisections are `10 * depth`, so this bounds
/// one run at 1,000 bisections.
pub const DEPTH_MAX: u32 = 100;
/// Output vertex budget for one [`subdivide`] run.
pub const VERTEX_COUNT_MAX: usize = 4_000_000;
/// Output face budget for one [`subdivide`] run.
pub const FACE_COUNT_MAX: usize = 4_000_000;
/// The source output stage's merge-by-distance distance.
pub const MERGE_DISTANCE: f64 = 0.001;

/// Bisections per unit of `depth` (the source's "x10").
const BISECTIONS_PER_DEPTH: u64 = 10;

/// A polygon mesh: vertex positions, faces as index loops
/// (any length >= 3), and the per-face `iter_fact` attribute
/// the source mechanism stamps on the faces it creates.
///
/// The layer's [`TriMesh`] is triangle-only and this mechanism
/// is polygon-native (quad bisection), so — following the
/// FillMesh port's placement reasoning — the generator defines
/// its own mesh type and converts at the boundary
/// ([`PolyMesh::from_triangles`] / [`PolyMesh::to_triangles`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PolyMesh {
    /// Vertex positions, in order.
    pub positions: Vec<[f32; 3]>,
    /// Faces as vertex-index loops, in order.
    pub faces: Vec<Vec<u32>>,
    /// Per-face `iter_fact` (0.0 = never subdivided), parallel
    /// to `faces`.
    pub iter_fact: Vec<f32>,
}

impl PolyMesh {
    /// Validated constructor: finite positions, in-range
    /// indices, faces of at least 3 corners, and a parallel
    /// `iter_fact`. Invalid input is a typed refusal.
    pub fn new(
        positions: Vec<[f32; 3]>,
        faces: Vec<Vec<u32>>,
        iter_fact: Vec<f32>,
    ) -> Result<Self, MeshfitError> {
        let mesh = PolyMesh {
            positions,
            faces,
            iter_fact,
        };
        mesh.validate()?;
        Ok(mesh)
    }

    /// The structural contract every consumer may rely on.
    pub fn validate(&self) -> Result<(), MeshfitError> {
        if self.iter_fact.len() != self.faces.len() {
            return Err(refused(
                "iter-fact-length",
                format!(
                    "iter_fact carries {} entries for {} faces",
                    self.iter_fact.len(),
                    self.faces.len()
                ),
            ));
        }
        if self.positions.len() > VERTEX_COUNT_MAX {
            return Err(refused(
                "vertex-budget",
                format!(
                    "{} vertices over the {VERTEX_COUNT_MAX} budget",
                    self.positions.len()
                ),
            ));
        }
        if self.faces.len() > FACE_COUNT_MAX {
            return Err(refused(
                "face-budget",
                format!(
                    "{} faces over the {FACE_COUNT_MAX} budget",
                    self.faces.len()
                ),
            ));
        }
        for (index, p) in self.positions.iter().enumerate() {
            if !p.iter().all(|c| c.is_finite()) {
                return Err(MeshfitError::NonFiniteGeometry {
                    attribute: "position",
                    index,
                });
            }
        }
        for (index, fact) in self.iter_fact.iter().enumerate() {
            if !fact.is_finite() {
                return Err(MeshfitError::NonFiniteGeometry {
                    attribute: "iter_fact",
                    index,
                });
            }
        }
        let vertex_count = self.positions.len() as u64;
        for (face_index, face) in self.faces.iter().enumerate() {
            if face.len() < 3 {
                return Err(refused(
                    "face-too-small",
                    format!("face {face_index} has {} corners (minimum 3)", face.len()),
                ));
            }
            for &corner in face {
                if u64::from(corner) >= vertex_count {
                    return Err(refused(
                        "index-out-of-range",
                        format!("face {face_index} names vertex {corner} of {vertex_count}"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Vertex count.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// Face count.
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Wrap a triangle mesh: faces become 3-corner loops and
    /// `iter_fact` starts at 0.0 everywhere.
    pub fn from_triangles(mesh: &TriMesh) -> Self {
        PolyMesh {
            positions: mesh.positions.clone(),
            faces: mesh.faces.iter().map(|f| f.to_vec()).collect(),
            iter_fact: vec![0.0; mesh.faces.len()],
        }
    }

    /// Fan-triangulate into the layer's triangle mesh.
    /// `iter_fact` has no triangle-mesh home and is dropped.
    pub fn to_triangles(&self) -> TriMesh {
        let mut faces = Vec::new();
        for face in &self.faces {
            for k in 1..face.len() - 1 {
                faces.push([face[0], face[k], face[k + 1]]);
            }
        }
        TriMesh {
            positions: self.positions.clone(),
            faces,
        }
    }

    /// Canonical bytes: positions as LE f32 in order, then per
    /// face a LE u32 corner count and the LE u32 indices, then
    /// `iter_fact` as LE f32. The twin-run identity bytes.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for p in &self.positions {
            for c in p {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        for face in &self.faces {
            out.extend_from_slice(&(face.len() as u32).to_le_bytes());
            for &corner in face {
                out.extend_from_slice(&corner.to_le_bytes());
            }
        }
        for fact in &self.iter_fact {
            out.extend_from_slice(&fact.to_le_bytes());
        }
        out
    }

    /// `sha256:<hex>` identity over [`Self::canonical_bytes`].
    pub fn id(&self) -> String {
        format!("sha256:{}", sha256_hex(&self.canonical_bytes()))
    }
}

/// The generator's named inputs. `depth` and `seed` are the
/// contract's headline parameters; the rest mirror the source
/// group's interface at its defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Iteration budget in tens (the source's
    /// `Iterations (x10)`): total bisections = `10 * depth`.
    /// Bounded by [`DEPTH_MAX`]; 0 runs no bisection (the
    /// output merge still applies, as in the source).
    pub depth: u32,
    /// Seed of record. The seed state starts here and
    /// increments by 1 per iteration; the face draw is seeded
    /// by the 1-based iteration counter instead (the source's
    /// wiring, kept).
    pub seed: i64,
    /// Lower bound of the edge-ratio draw (source default 0.3).
    pub min_edge_ratio: f32,
    /// Upper bound of the edge-ratio draw (source default 0.6).
    pub max_edge_ratio: f32,
    /// Source's `All Equal Ratio`: when true, both cut ratios
    /// of an iteration are the same draw.
    pub all_equal_ratio: bool,
    /// Source's `Min Area Face`: a drawn face whose area is
    /// below this makes the iteration a no-op (default 0.0 —
    /// never gates).
    pub min_area_face: f32,
}

impl Default for Params {
    /// The source group's interface defaults.
    fn default() -> Self {
        Params {
            depth: 5,
            seed: 0,
            min_edge_ratio: 0.3,
            max_edge_ratio: 0.6,
            all_equal_ratio: true,
            min_area_face: 0.0,
        }
    }
}

impl Params {
    fn validate(&self) -> Result<(), MeshfitError> {
        if self.depth > DEPTH_MAX {
            return Err(refused(
                "depth-bound",
                format!(
                    "depth {} over the {DEPTH_MAX} bound ({} bisections)",
                    self.depth,
                    BISECTIONS_PER_DEPTH * u64::from(DEPTH_MAX)
                ),
            ));
        }
        if !self.min_edge_ratio.is_finite() || !self.max_edge_ratio.is_finite() {
            return Err(refused(
                "ratio-non-finite",
                "edge ratios must be finite".to_string(),
            ));
        }
        if self.min_edge_ratio > self.max_edge_ratio {
            return Err(refused(
                "ratio-range",
                format!(
                    "min_edge_ratio {} above max_edge_ratio {}",
                    self.min_edge_ratio, self.max_edge_ratio
                ),
            ));
        }
        if !(0.0..=1.0).contains(&self.min_edge_ratio)
            || !(0.0..=1.0).contains(&self.max_edge_ratio)
        {
            return Err(refused(
                "ratio-range",
                format!(
                    "edge ratios [{}, {}] outside [0, 1]: a cut point must land on its edge",
                    self.min_edge_ratio, self.max_edge_ratio
                ),
            ));
        }
        if !self.min_area_face.is_finite() || self.min_area_face < 0.0 {
            return Err(refused(
                "min-area",
                format!(
                    "min_area_face {} is not a finite area >= 0",
                    self.min_area_face
                ),
            ));
        }
        Ok(())
    }
}

/// One named refusal, in the layer's `code` + `detail` shape.
fn refused(code: &'static str, detail: String) -> MeshfitError {
    MeshfitError::RecSubdivRefused { code, detail }
}

/// The output-budget guard, checked after every bisection so
/// a run can never grow past its stated budgets mid-flight.
fn check_output_budget(faces: usize, vertices: usize) -> Result<(), MeshfitError> {
    if faces > FACE_COUNT_MAX {
        return Err(refused(
            "face-budget",
            format!("output grew to {faces} faces over the {FACE_COUNT_MAX} budget"),
        ));
    }
    if vertices > VERTEX_COUNT_MAX {
        return Err(refused(
            "vertex-budget",
            format!("output grew to {vertices} vertices over the {VERTEX_COUNT_MAX} budget"),
        ));
    }
    Ok(())
}

/// SplitMix64-style hash draw — the estate stand-in for
/// Blender's Random Value node, keeping its (id, seed)
/// structure: a draw is a pure function of the pair, so the
/// generator's whole draw sequence is fixed by (seed, depth).
fn draw_bits(id: i64, seed: i64) -> u64 {
    let mut z = (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (seed as u64).wrapping_add(0xD1B5_4A32_D192_ED03);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform integer draw in `[min, max]` (inclusive, as the
/// source's Random Value INT). Modulo reduction: the tiny
/// bias is immaterial at these spans and determinism — the
/// contract — is exact.
fn draw_int(id: i64, seed: i64, min: i64, max: i64) -> i64 {
    assert!(min <= max, "draw_int requires min <= max");
    if min == max {
        return min;
    }
    let span = (max - min + 1) as u64;
    min + (draw_bits(id, seed) % span) as i64
}

/// Uniform float draw in `[min, max)`, from the top 53 bits
/// of the draw (an exact dyadic in [0, 1)).
fn draw_float(id: i64, seed: i64, min: f32, max: f32) -> f32 {
    let unit = (draw_bits(id, seed) >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0);
    (f64::from(min) + unit * (f64::from(max) - f64::from(min))) as f32
}

/// Linear interpolation between two corner positions, in f64
/// and rounded once to f32 — the single computation each cut
/// point gets (deviation 3 in the module docs).
fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = f64::from(t);
    [
        (f64::from(a[0]) + (f64::from(b[0]) - f64::from(a[0])) * t) as f32,
        (f64::from(a[1]) + (f64::from(b[1]) - f64::from(a[1])) * t) as f32,
        (f64::from(a[2]) + (f64::from(b[2]) - f64::from(a[2])) * t) as f32,
    ]
}

/// Polygon area by the Newell vector-area magnitude — the
/// same measure the source's Face Area node reports.
fn face_area(positions: &[[f32; 3]], face: &[u32]) -> f64 {
    let mut n = [0.0f64; 3];
    for k in 0..face.len() {
        let a = positions[face[k] as usize];
        let b = positions[face[(k + 1) % face.len()] as usize];
        n[0] += (f64::from(a[1]) - f64::from(b[1])) * (f64::from(a[2]) + f64::from(b[2]));
        n[1] += (f64::from(a[2]) - f64::from(b[2])) * (f64::from(a[0]) + f64::from(b[0]));
        n[2] += (f64::from(a[0]) - f64::from(b[0])) * (f64::from(a[1]) + f64::from(b[1]));
    }
    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}

/// Which ratio governs a corner: the source's Switch.005 —
/// r1 for shifted ids 0 and 1, r2 for 2 and 3.
fn ratio_sel(id: u32, r1: f32, r2: f32) -> f32 {
    if id <= 1 { r1 } else { r2 }
}

/// One bisection of a quad, in loop-corner space — the
/// `subdivide_face` worker group re-authored (its own Seed
/// input is dead in the source; the worker is a pure function
/// of the face, `shift`, and the two ratios).
///
/// Corner arithmetic, exactly as the node graph computes it:
/// with corners c[0..4] in loop order, corner k gets the
/// shifted id `(k + shift) mod 4` and the pair partner
/// `wrap(shift + (role XOR 1))` where `role = (k - shift)
/// mod 4` — the pairs are the loop edges starting at `shift`
/// and `shift + 2`. Two copies of the face are emitted: copy
/// A keeps corners with id in {1, 2} and moves id in {0, 3}
/// toward their partner by `ratio_sel(id)`; copy B keeps
/// id in {0, 3} and moves id in {1, 2} by `1 - ratio_sel(id)`.
/// The moved copies of a pair land on the same point, so the
/// pair (computed once) becomes one shared vertex and the two
/// copies are the two halves of the bisected quad.
///
/// Returns the two replacement faces; new cut vertices are
/// appended to `positions`.
fn bisect_quad(
    positions: &mut Vec<[f32; 3]>,
    corners: [u32; 4],
    shift: u32,
    r1: f32,
    r2: f32,
) -> [[u32; 4]; 2] {
    assert!(shift <= 3, "shift is a mod-4 corner rotation");
    let pos = [
        positions[corners[0] as usize],
        positions[corners[1] as usize],
        positions[corners[2] as usize],
        positions[corners[3] as usize],
    ];
    let mut ids = [0u32; 4];
    let mut partners = [0usize; 4];
    for k in 0..4 {
        ids[k] = (k as u32 + shift) % 4;
        let role = (k as i64 - i64::from(shift)).rem_euclid(4) as u32;
        partners[k] = ((shift + (role ^ 1)) % 4) as usize;
    }
    // One shared cut vertex per corner pair, computed from the
    // pair's copy-A mover (id in {0, 3} — exactly one member of
    // each pair has such an id, by the id table).
    let mut cut: [Option<u32>; 4] = [None; 4];
    for k in 0..4 {
        if cut[k].is_some() {
            continue;
        }
        let mover = if ids[k] == 0 || ids[k] == 3 {
            k
        } else {
            partners[k]
        };
        assert!(
            ids[mover] == 0 || ids[mover] == 3,
            "each corner pair has exactly one copy-A mover"
        );
        let point = lerp(
            pos[mover],
            pos[partners[mover]],
            ratio_sel(ids[mover], r1, r2),
        );
        let index = positions.len() as u32;
        positions.push(point);
        cut[k] = Some(index);
        cut[partners[k]] = Some(index);
    }
    let mut copy_a = [0u32; 4];
    let mut copy_b = [0u32; 4];
    for k in 0..4 {
        copy_a[k] = if ids[k] == 1 || ids[k] == 2 {
            corners[k]
        } else {
            cut[k].expect("cut vertex computed for every corner")
        };
        copy_b[k] = if ids[k] == 0 || ids[k] == 3 {
            corners[k]
        } else {
            cut[k].expect("cut vertex computed for every corner")
        };
    }
    [copy_a, copy_b]
}

/// Bisect one named quad face of `mesh` — the worker group as
/// a callable op (the generator below is this op plus the
/// repeat loop and the output merge). The face is replaced by
/// its two halves; both are stamped with `iter_fact`.
///
/// Refusals: `face-index` (no such face), `face-not-quad`
/// (the mechanism is quad-specific), `ratio-range`
/// (a ratio outside [0, 1] puts the cut point off its edge).
pub fn subdivide_face(
    mesh: &PolyMesh,
    face_index: usize,
    shift: u32,
    r1: f32,
    r2: f32,
    iter_fact: f32,
) -> Result<PolyMesh, MeshfitError> {
    mesh.validate()?;
    if shift > 2 {
        return Err(refused(
            "shift-range",
            format!("shift {shift} outside the source's 0..=2 draw range"),
        ));
    }
    for (name, ratio) in [("r1", r1), ("r2", r2)] {
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err(refused(
                "ratio-range",
                format!("{name} {ratio} is not a finite ratio in [0, 1]"),
            ));
        }
    }
    if !iter_fact.is_finite() {
        return Err(MeshfitError::NonFiniteGeometry {
            attribute: "iter_fact",
            index: face_index,
        });
    }
    let face = mesh.faces.get(face_index).ok_or_else(|| {
        refused(
            "face-index",
            format!("face {face_index} of {} faces", mesh.faces.len()),
        )
    })?;
    if face.len() != 4 {
        return Err(refused(
            "face-not-quad",
            format!(
                "face {face_index} has {} corners; the mechanism bisects quads",
                face.len()
            ),
        ));
    }
    let corners = [face[0], face[1], face[2], face[3]];
    let mut out = mesh.clone();
    let halves = bisect_quad(&mut out.positions, corners, shift, r1, r2);
    out.faces[face_index] = halves[0].to_vec();
    out.faces.push(halves[1].to_vec());
    out.iter_fact[face_index] = iter_fact;
    out.iter_fact.push(iter_fact);
    check_output_budget(out.faces.len(), out.positions.len())?;
    Ok(out)
}

/// Run the generator: `10 * params.depth` bisection
/// iterations over `mesh`, then the output merge. See the
/// module docs for the mechanism and the contract.
pub fn subdivide(mesh: &PolyMesh, params: &Params) -> Result<PolyMesh, MeshfitError> {
    params.validate()?;
    mesh.validate()?;
    if mesh.faces.is_empty() {
        return Err(refused(
            "empty-mesh",
            "the generator needs at least one face to draw from".to_string(),
        ));
    }
    let total = BISECTIONS_PER_DEPTH * u64::from(params.depth);
    let mut out = mesh.clone();
    let mut seed_state = params.seed;
    for step in 0..total {
        // The source's Iter state: initial 1, +1 per iteration.
        let iter = (step + 1) as i64;
        let face_count = out.faces.len();
        assert!(face_count >= 1, "the loop never empties the mesh");
        let chosen = draw_int(0, iter, 0, face_count as i64 - 1) as usize;
        let face = out.faces[chosen].clone();
        if face.len() == 4 {
            let area = face_area(&out.positions, &face);
            if area >= f64::from(params.min_area_face) {
                let shift = draw_int(seed_state, 0, 0, 2) as u32;
                let r1 = draw_float(seed_state, 0, params.min_edge_ratio, params.max_edge_ratio);
                let r2 = if params.all_equal_ratio {
                    r1
                } else {
                    draw_float(seed_state, 1, params.min_edge_ratio, params.max_edge_ratio)
                };
                let corners = [face[0], face[1], face[2], face[3]];
                let halves = bisect_quad(&mut out.positions, corners, shift, r1, r2);
                let fact = (iter as f64 / total as f64) as f32;
                out.faces[chosen] = halves[0].to_vec();
                out.faces.push(halves[1].to_vec());
                out.iter_fact[chosen] = fact;
                out.iter_fact.push(fact);
                check_output_budget(out.faces.len(), out.positions.len())?;
            }
        }
        seed_state = seed_state.wrapping_add(1);
    }
    merge_by_distance(&out, MERGE_DISTANCE)
}

/// Weld every vertex pair within `distance` (the source
/// output stage's Merge by Distance, mode All): classes are
/// rooted at their lowest index, faces that collapse to a
/// repeated corner are dropped, and vertex order is the
/// order of first class appearance — fully deterministic.
///
/// The pair scan sorts vertices lexicographically by
/// position (f32 total order) and sweeps an x-window, so it
/// is O(n log n + window) with no hash-map iteration.
pub fn merge_by_distance(mesh: &PolyMesh, distance: f64) -> Result<PolyMesh, MeshfitError> {
    mesh.validate()?;
    if !distance.is_finite() || distance < 0.0 {
        return Err(refused(
            "merge-distance",
            format!("merge distance {distance} is not a finite distance >= 0"),
        ));
    }
    let n = mesh.positions.len();
    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            let next = parent[x as usize];
            parent[x as usize] = parent[next as usize];
            x = next;
        }
        x
    }
    let mut order: Vec<u32> = (0..n as u32).collect();
    order.sort_by(|&a, &b| {
        let (pa, pb) = (mesh.positions[a as usize], mesh.positions[b as usize]);
        pa[0]
            .total_cmp(&pb[0])
            .then_with(|| pa[1].total_cmp(&pb[1]))
            .then_with(|| pa[2].total_cmp(&pb[2]))
            .then_with(|| a.cmp(&b))
    });
    let limit2 = distance * distance;
    for i in 0..n {
        let pi = mesh.positions[order[i] as usize];
        for j in (i + 1)..n {
            let pj = mesh.positions[order[j] as usize];
            if f64::from(pj[0]) - f64::from(pi[0]) > distance {
                break;
            }
            let d = [
                f64::from(pj[0]) - f64::from(pi[0]),
                f64::from(pj[1]) - f64::from(pi[1]),
                f64::from(pj[2]) - f64::from(pi[2]),
            ];
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= limit2 {
                let (ra, rb) = (find(&mut parent, order[i]), find(&mut parent, order[j]));
                if ra != rb {
                    // Root every class at its lowest index.
                    let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
                    parent[hi as usize] = lo;
                }
            }
        }
    }
    let mut remap = vec![0u32; n];
    let mut positions: Vec<[f32; 3]> = Vec::new();
    for i in 0..n as u32 {
        if find(&mut parent, i) == i {
            remap[i as usize] = positions.len() as u32;
            positions.push(mesh.positions[i as usize]);
        }
    }
    for i in 0..n as u32 {
        let root = find(&mut parent, i);
        remap[i as usize] = remap[root as usize];
    }
    let mut faces: Vec<Vec<u32>> = Vec::new();
    let mut iter_fact: Vec<f32> = Vec::new();
    for (face, &fact) in mesh.faces.iter().zip(&mesh.iter_fact) {
        let mapped: Vec<u32> = face.iter().map(|&c| remap[c as usize]).collect();
        let mut deduped: Vec<u32> = Vec::new();
        for &c in &mapped {
            if !deduped.contains(&c) {
                deduped.push(c);
            }
        }
        if deduped.len() >= 3 {
            // The welded face keeps its distinct corners in
            // loop order (the repeated corner and its
            // zero-length edge dissolve, as in BMesh).
            faces.push(deduped);
            iter_fact.push(fact);
        }
    }
    PolyMesh::new(positions, faces, iter_fact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_are_deterministic_and_in_range() {
        for id in -2..3 {
            for seed in -1..4 {
                assert_eq!(draw_bits(id, seed), draw_bits(id, seed));
                let v = draw_int(id, seed, 0, 2);
                assert!((0..=2).contains(&v), "int draw {v} in [0, 2]");
                let f = draw_float(id, seed, 0.3, 0.6);
                assert!((0.3..0.6).contains(&f), "float draw {f} in [0.3, 0.6)");
            }
        }
        assert_eq!(
            draw_int(0, 0, 5, 5),
            5,
            "degenerate range draws its only value"
        );
    }

    #[test]
    fn budget_guard_refuses_over_budget() {
        assert!(check_output_budget(FACE_COUNT_MAX, VERTEX_COUNT_MAX).is_ok());
        let err = check_output_budget(FACE_COUNT_MAX + 1, 0).unwrap_err();
        assert!(format!("{err}").contains("face-budget"), "got: {err}");
        let err = check_output_budget(0, VERTEX_COUNT_MAX + 1).unwrap_err();
        assert!(format!("{err}").contains("vertex-budget"), "got: {err}");
    }

    #[test]
    fn params_validation_names_its_refusals() {
        let p = Params {
            depth: DEPTH_MAX + 1,
            ..Params::default()
        };
        assert!(format!("{}", p.validate().unwrap_err()).contains("depth-bound"));
        let p = Params {
            min_edge_ratio: 0.7,
            ..Params::default()
        };
        assert!(format!("{}", p.validate().unwrap_err()).contains("ratio-range"));
    }
}
