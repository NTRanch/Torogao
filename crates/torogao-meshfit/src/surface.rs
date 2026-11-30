//! Donor surface index and orientation-free normal field
//! (Phase 3 volume transfer).
//!
//! The Phase 2 conform snapped movable vertices to the
//! nearest donor *vertex*. On thin limbs that collapses the
//! cross-section: where the donor's stance displaces a limb
//! by more than its radius, every rig vertex on the limb —
//! both walls — snaps to whichever donor wall is nearest,
//! and the limb flattens or tears (measured on the synthetic
//! thin-limb control: cross-section thickness 34% of the
//! donor's, ring area 62%, ring torn to 2.06× its width).
//!
//! This module is the replacement mechanism: a BVH over the
//! donor's actual triangles answering closest-point-on-
//! triangle queries, gated by a normal-compatibility test.
//! The compatibility test cannot use the donor's face
//! normals: TRELLIS-class exports are unoriented — on the C3
//! donor, face normals point outward on only ~47% of sampled
//! faces (measured 2026-11-29), so winding carries no
//! orientation information. The donor's outward direction is
//! therefore estimated from the local point distribution
//! instead: PCA over the donor vertices in a small window
//! around a patch gives the patch's plane direction (the
//! covariance's smallest eigenvector), and the window
//! centroid — which sits toward the patch's interior, since
//! the patch curves away from it — signs it. Where the
//! patch has no dominant plane at the window scale, or the
//! centroid cannot sign it, the estimate is *undefined* and
//! the candidate is accepted on distance alone (a flat
//! patch's sheet ambiguity does not arise the way a tube's
//! does), with the acceptance counted in the conform
//! record — measured, never hidden.
//!
//! Determinism: the BVH build partitions by median under a
//! total-order comparator (centroid coordinate, then
//! triangle index), and query results combine candidates by
//! lexicographic (distance, triangle index) minimum, so a
//! twin run over the same frozen donor produces the same
//! tree and the same hits bit-for-bit.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Triangles per BVH leaf.
pub const LEAF_TRIANGLES: usize = 16;

/// Edge length of the normal field's voxel cells, in rig
/// units (metres at the estate's scale). The grid is only an
/// accelerator for window gathers. Provenance: ~8× the C3
/// donor's ~1 mm triangle scale (fine enough to follow
/// patch curvature) and ~1/6 of a shin radius (coarse enough
/// that a neighbourhood stays on one body part).
pub const FIELD_CELL_M: f32 = 0.008;

/// Half-extent of the box window the normal field gathers
/// around a query point, in rig units. The window is
/// centred on the point itself — a grid-anchored window
/// tilts the estimate toward whichever side of the cell
/// holds more points (measured on the thin-limb fixture:
/// a −x wall estimating as mostly +z). Provenance: 1.5
/// cells; ~1/4 of a shin radius, so the window stays on one
/// wall of a limb, and ~12× the donor's triangle scale, so
/// it aggregates hundreds of donor vertices on the proof
/// donor.
pub const FIELD_RADIUS_M: f32 = 0.012;

/// A centroid offset along the estimated normal shorter
/// than this, in rig units, cannot sign the normal: the
/// patch is flat at the field's scale and its outward
/// direction is undefined. Provenance: below the sagitta
/// depth of the estate's tightest limb at the field window
/// (ρ²/4R ≈ 0.6 mm at R = 0.06 m) and above f32 aggregation
/// noise (~0.01 mm).
pub const FIELD_OFFSET_MIN_M: f32 = 0.0002;

/// Planarity ceiling for the field estimate: when the
/// window covariance's smallest eigenvalue exceeds this
/// fraction of the middle one, the patch has no dominant
/// plane (a junction, a hair mass, a 1-D sliver of points)
/// and its direction is undefined.
pub const FIELD_PLANARITY_MAX: f64 = 0.25;

/// Minimum window population for a field estimate: below
/// this the covariance is not a measurement.
pub const FIELD_MIN_POINTS: u64 = 6;

/// One accepted surface projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceHit {
    /// The closest compatible point on the donor surface.
    pub point: [f32; 3],
    /// Distance from the query point, in rig units.
    pub distance: f32,
    /// Index of the hit triangle in the index's triangle
    /// list (filtered document order).
    pub triangle: u32,
    /// True when the hit patch had a defined field normal
    /// (the compatibility test ran); false when the patch
    /// was flat at field scale and the hit was accepted on
    /// distance alone.
    pub field_defined: bool,
}

#[derive(Debug, Clone, Copy)]
struct BvhNode {
    min: [f32; 3],
    max: [f32; 3],
    /// Left child node index; `u32::MAX` marks a leaf.
    left: u32,
    /// Leaf: first entry in the triangle order array.
    start: u32,
    /// Leaf: triangle count.
    count: u32,
}

/// A BVH over a donor triangle surface, answering
/// closest-compatible-point queries.
pub struct SurfaceIndex {
    positions: Vec<[f32; 3]>,
    /// Non-degenerate triangles (vertex indices), in
    /// filtered document order.
    triangles: Vec<[u32; 3]>,
    /// Triangles dropped at build: repeated/collinear
    /// vertices (zero squared area) or out-of-range indices.
    excluded_triangles: usize,
    nodes: Vec<BvhNode>,
    /// Triangle indices in BVH leaf order.
    order: Vec<u32>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn point_aabb_distance(point: [f32; 3], min: [f32; 3], max: [f32; 3]) -> f32 {
    let mut sum = 0.0f32;
    for axis in 0..3 {
        let delta = if point[axis] < min[axis] {
            min[axis] - point[axis]
        } else if point[axis] > max[axis] {
            point[axis] - max[axis]
        } else {
            0.0
        };
        sum += delta * delta;
    }
    sum.sqrt()
}

/// Closest point on triangle `abc` to `point`, with the
/// barycentric weights of the result. The Voronoi-region
/// walk (Ericson, Real-Time Collision Detection §5.1.5);
/// the caller guarantees a non-degenerate triangle.
fn closest_point_on_triangle(
    point: [f32; 3],
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(point, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = sub(point, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (
            [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]],
            [1.0 - v, v, 0.0],
        );
    }
    let cp = sub(point, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (
            [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]],
            [1.0 - w, 0.0, w],
        );
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        return (
            [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]],
            [0.0, 1.0 - w, w],
        );
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (
        [
            a[0] + ab[0] * v + ac[0] * w,
            a[1] + ab[1] * v + ac[1] * w,
            a[2] + ab[2] * v + ac[2] * w,
        ],
        [1.0 - v - w, v, w],
    )
}

impl SurfaceIndex {
    /// Build the index over `positions`/`indices`. Triangles
    /// with out-of-range indices or zero squared area are
    /// excluded and counted (see
    /// [`SurfaceIndex::excluded_triangles`]).
    pub fn new(positions: Vec<[f32; 3]>, indices: &[u32]) -> SurfaceIndex {
        let mut triangles: Vec<[u32; 3]> = Vec::with_capacity(indices.len() / 3);
        let mut excluded = 0usize;
        for tri in indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= positions.len() || i1 >= positions.len() || i2 >= positions.len() {
                excluded += 1;
                continue;
            }
            let (a, b, c) = (positions[i0], positions[i1], positions[i2]);
            let n = cross(sub(b, a), sub(c, a));
            if dot(n, n) == 0.0 {
                excluded += 1;
                continue;
            }
            triangles.push([tri[0], tri[1], tri[2]]);
        }
        // Transient per-triangle AABBs (build only): node
        // bounds are unions over these, and the partition
        // axis key is the AABB centre.
        let aabbs: Vec<([f32; 3], [f32; 3])> = triangles
            .iter()
            .map(|tri| {
                let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
                for &index in tri {
                    let p = positions[index as usize];
                    for axis in 0..3 {
                        min[axis] = min[axis].min(p[axis]);
                        max[axis] = max[axis].max(p[axis]);
                    }
                }
                (min, max)
            })
            .collect();
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        let mut nodes: Vec<BvhNode> = Vec::new();
        if !triangles.is_empty() {
            nodes.push(BvhNode {
                min: [0.0; 3],
                max: [0.0; 3],
                left: u32::MAX,
                start: 0,
                count: 0,
            });
            // Work stack of (node, start, end). Median splits
            // keep the tree balanced by construction, so the
            // stack stays logarithmic in breadth-first phases
            // and the build terminates on any input.
            let mut stack: Vec<(u32, usize, usize)> = vec![(0, 0, triangles.len())];
            while let Some((node_idx, start, end)) = stack.pop() {
                let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
                for &tri in &order[start..end] {
                    let (tmin, tmax) = aabbs[tri as usize];
                    for axis in 0..3 {
                        min[axis] = min[axis].min(tmin[axis]);
                        max[axis] = max[axis].max(tmax[axis]);
                    }
                }
                let count = end - start;
                if count <= LEAF_TRIANGLES {
                    nodes[node_idx as usize] = BvhNode {
                        min,
                        max,
                        left: u32::MAX,
                        start: start as u32,
                        count: count as u32,
                    };
                    continue;
                }
                // Split at the median of the node's widest
                // AABB axis, under a total order (centroid
                // coordinate, then triangle index): the
                // partition sets are a pure function of the
                // input, and the median split keeps the tree
                // balanced on any input.
                let mut axis = 0usize;
                let mut widest = f32::NEG_INFINITY;
                for candidate in 0..3 {
                    if max[candidate] - min[candidate] > widest {
                        widest = max[candidate] - min[candidate];
                        axis = candidate;
                    }
                }
                let mid = start + count / 2;
                order[start..end].select_nth_unstable_by(mid - start, |&a, &b| {
                    let (amin, amax) = aabbs[a as usize];
                    let (bmin, bmax) = aabbs[b as usize];
                    let ca = 0.5 * (amin[axis] + amax[axis]);
                    let cb = 0.5 * (bmin[axis] + bmax[axis]);
                    ca.partial_cmp(&cb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(a.cmp(&b))
                });
                let left_idx = nodes.len() as u32;
                nodes.push(BvhNode {
                    min: [0.0; 3],
                    max: [0.0; 3],
                    left: u32::MAX,
                    start: 0,
                    count: 0,
                });
                let right_idx = nodes.len() as u32;
                nodes.push(BvhNode {
                    min: [0.0; 3],
                    max: [0.0; 3],
                    left: u32::MAX,
                    start: 0,
                    count: 0,
                });
                nodes[node_idx as usize] = BvhNode {
                    min,
                    max,
                    left: left_idx,
                    start: 0,
                    count: 0,
                };
                stack.push((right_idx, mid, end));
                stack.push((left_idx, start, mid));
            }
        }
        SurfaceIndex {
            positions,
            triangles,
            excluded_triangles: excluded,
            nodes,
            order,
        }
    }

    /// Triangles in the index (degenerate ones excluded).
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Triangles dropped at build time.
    pub fn excluded_triangles(&self) -> usize {
        self.excluded_triangles
    }

    /// The closest point on the surface to `query`, with no
    /// orientation test — the plain distance query the part
    /// separation classifier (Phase 4) reads. Same best-first
    /// discipline and determinism as
    /// [`SurfaceIndex::closest_compatible`]: candidates are
    /// tested in best-first AABB order and the result is the
    /// lexicographic (distance, triangle) minimum among
    /// triangles inside `max_distance`; `test_budget` bounds
    /// the search and its exhaustion is returned, never
    /// silent. Returns the hit, the number of triangles
    /// tested, and whether the budget stopped the search.
    pub fn closest_point(
        &self,
        query: [f32; 3],
        max_distance: f32,
        test_budget: usize,
    ) -> (Option<SurfaceHit>, usize, bool) {
        if self.nodes.is_empty() {
            return (None, 0, false);
        }
        let mut best: Option<SurfaceHit> = None;
        let mut tested = 0usize;
        let mut heap: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
        let root_distance = point_aabb_distance(query, self.nodes[0].min, self.nodes[0].max);
        heap.push(Reverse((root_distance.to_bits(), 0)));
        while let Some(Reverse((_, node_idx))) = heap.pop() {
            let node = self.nodes[node_idx as usize];
            let node_distance = point_aabb_distance(query, node.min, node.max);
            let limit = best.map_or(max_distance, |hit| hit.distance);
            if node_distance > limit {
                break;
            }
            if node.left == u32::MAX {
                for &tri_idx in &self.order[node.start as usize..(node.start + node.count) as usize]
                {
                    if tested >= test_budget {
                        return (best, tested, true);
                    }
                    tested += 1;
                    let tri = self.triangles[tri_idx as usize];
                    let (a, b, c) = (
                        self.positions[tri[0] as usize],
                        self.positions[tri[1] as usize],
                        self.positions[tri[2] as usize],
                    );
                    let (point, _) = closest_point_on_triangle(query, a, b, c);
                    let distance = dot(sub(point, query), sub(point, query)).sqrt();
                    if distance > max_distance {
                        continue;
                    }
                    if let Some(hit) = best
                        && (distance > hit.distance
                            || (distance == hit.distance && tri_idx >= hit.triangle))
                    {
                        continue;
                    }
                    best = Some(SurfaceHit {
                        point,
                        distance,
                        triangle: tri_idx,
                        field_defined: false,
                    });
                }
            } else {
                for child in [node.left, node.left + 1] {
                    let child_node = self.nodes[child as usize];
                    let child_distance = point_aabb_distance(query, child_node.min, child_node.max);
                    if child_distance <= max_distance {
                        heap.push(Reverse((child_distance.to_bits(), child)));
                    }
                }
            }
        }
        (best, tested, false)
    }

    /// The closest point on the surface to `query` whose
    /// patch normal is compatible with `query_normal`
    /// (`field_normal · query_normal >= min_normal_dot`), or
    /// whose patch normal is undefined at field scale.
    /// Candidates are tested in best-first AABB order until
    /// no untested triangle can beat the current hit, the
    /// search radius is exhausted, or `test_budget`
    /// triangles have been tested. Returns the hit, the
    /// number of triangles tested, and whether the budget
    /// stopped the search (an honest-degradation signal the
    /// caller records).
    pub fn closest_compatible(
        &self,
        field: &NormalField,
        query: [f32; 3],
        query_normal: [f32; 3],
        min_normal_dot: f32,
        max_distance: f32,
        test_budget: usize,
    ) -> (Option<SurfaceHit>, usize, bool) {
        if self.nodes.is_empty() {
            return (None, 0, false);
        }
        let mut best: Option<SurfaceHit> = None;
        let mut tested = 0usize;
        // Min-heap by (AABB distance bits, node index):
        // distances are non-negative, so the bit pattern
        // orders like the value.
        let mut heap: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
        let root_distance = point_aabb_distance(query, self.nodes[0].min, self.nodes[0].max);
        heap.push(Reverse((root_distance.to_bits(), 0)));
        while let Some(Reverse((_, node_idx))) = heap.pop() {
            let node = self.nodes[node_idx as usize];
            let node_distance = point_aabb_distance(query, node.min, node.max);
            let limit = best.map_or(max_distance, |hit| hit.distance);
            if node_distance > limit {
                // The heap pops in distance order: nothing
                // left can beat the current hit (or reach
                // inside the search radius).
                break;
            }
            if node.left == u32::MAX {
                for &tri_idx in &self.order[node.start as usize..(node.start + node.count) as usize]
                {
                    if tested >= test_budget {
                        return (best, tested, true);
                    }
                    tested += 1;
                    let tri = self.triangles[tri_idx as usize];
                    let (a, b, c) = (
                        self.positions[tri[0] as usize],
                        self.positions[tri[1] as usize],
                        self.positions[tri[2] as usize],
                    );
                    let (point, _) = closest_point_on_triangle(query, a, b, c);
                    let distance = dot(sub(point, query), sub(point, query)).sqrt();
                    if distance > max_distance {
                        continue;
                    }
                    if let Some(hit) = best
                        && (distance > hit.distance
                            || (distance == hit.distance && tri_idx >= hit.triangle))
                    {
                        continue;
                    }
                    let centroid = [
                        (a[0] + b[0] + c[0]) / 3.0,
                        (a[1] + b[1] + c[1]) / 3.0,
                        (a[2] + b[2] + c[2]) / 3.0,
                    ];
                    let (compatible, field_defined) = match field.estimate(centroid) {
                        Some(field_normal) => {
                            (dot(field_normal, query_normal) >= min_normal_dot, true)
                        }
                        None => (true, false),
                    };
                    if compatible {
                        best = Some(SurfaceHit {
                            point,
                            distance,
                            triangle: tri_idx,
                            field_defined,
                        });
                    }
                }
            } else {
                for child in [node.left, node.left + 1] {
                    let child_node = self.nodes[child as usize];
                    let child_distance = point_aabb_distance(query, child_node.min, child_node.max);
                    if child_distance <= max_distance {
                        heap.push(Reverse((child_distance.to_bits(), child)));
                    }
                }
            }
        }
        (best, tested, false)
    }
}

/// The orientation-free outward-normal field over a point
/// set. Points are grouped into voxels by a stable counting
/// sort (document order inside each cell); an estimate
/// gathers the points inside a box window centred on the
/// query point and accumulates them in cell order (f64
/// accumulators), so the field is a pure function of the
/// input.
pub struct NormalField {
    origin: [f32; 3],
    cell: f32,
    dims: [usize; 3],
    /// All points, grouped by voxel cell.
    points: Vec<[f32; 3]>,
    /// Per-cell start offset into `points`.
    cell_starts: Vec<u32>,
    /// Per-cell point count.
    cell_counts: Vec<u32>,
}

impl NormalField {
    /// Group `points` into voxels of edge `cell`.
    pub fn new(points: &[[f32; 3]], cell: f32) -> NormalField {
        assert!(cell > 0.0, "field cell must be positive");
        if points.is_empty() {
            return NormalField {
                origin: [0.0; 3],
                cell,
                dims: [0; 3],
                points: Vec::new(),
                cell_starts: Vec::new(),
                cell_counts: Vec::new(),
            };
        }
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for point in points {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        let mut dims = [0usize; 3];
        for axis in 0..3 {
            dims[axis] = (((max[axis] - min[axis]) / cell) as usize + 1).max(1);
        }
        let total = dims[0] * dims[1] * dims[2];
        let index_of = |point: [f32; 3]| -> usize {
            let mut coords = [0usize; 3];
            for axis in 0..3 {
                let raw = ((point[axis] - min[axis]) / cell) as usize;
                coords[axis] = raw.min(dims[axis] - 1);
            }
            (coords[2] * dims[1] + coords[1]) * dims[0] + coords[0]
        };
        let mut cell_counts = vec![0u32; total];
        for point in points {
            cell_counts[index_of(*point)] += 1;
        }
        let mut cell_starts = vec![0u32; total];
        let mut running = 0u32;
        for idx in 0..total {
            cell_starts[idx] = running;
            running += cell_counts[idx];
        }
        // Stable fill: scanning in document order with a
        // per-cell cursor keeps each cell's points in
        // document order.
        let mut grouped = vec![[0.0f32; 3]; points.len()];
        let mut cursors = cell_starts.clone();
        for point in points {
            let idx = index_of(*point);
            grouped[cursors[idx] as usize] = *point;
            cursors[idx] += 1;
        }
        NormalField {
            origin: min,
            cell,
            dims,
            points: grouped,
            cell_starts,
            cell_counts,
        }
    }

    /// Estimate the outward normal at a surface `point`.
    /// Direction: the smallest-eigenvalue eigenvector of
    /// the covariance of the points inside the
    /// [`FIELD_RADIUS_M`] box window centred on the point
    /// (PCA — accurate even where the window wraps a curved
    /// patch, where a raw centroid offset points along the
    /// chord instead of the radius). Sign: the centroid
    /// offset's component along that direction — the patch
    /// curves away from its centroid, so the surface point
    /// sits on the outward side. `None` when the window is
    /// too small, the patch has no dominant plane
    /// ([`FIELD_PLANARITY_MAX`]), or the offset cannot sign
    /// the direction ([`FIELD_OFFSET_MIN_M`]): the patch's
    /// direction is then undefined, which the caller treats
    /// as an honest unknown, not a zero.
    pub fn estimate(&self, point: [f32; 3]) -> Option<[f32; 3]> {
        if self.dims[0] == 0 {
            return None;
        }
        // Cell range overlapped by the window, clamped to
        // the grid.
        let mut lo = [0usize; 3];
        let mut hi = [0usize; 3];
        for axis in 0..3 {
            let raw_lo = ((point[axis] - FIELD_RADIUS_M - self.origin[axis]) / self.cell) as i64;
            let raw_hi = ((point[axis] + FIELD_RADIUS_M - self.origin[axis]) / self.cell) as i64;
            lo[axis] = raw_lo.max(0) as usize;
            hi[axis] = raw_hi.min(self.dims[axis] as i64 - 1).max(0) as usize;
        }
        let mut sum = [0.0f64; 3];
        let mut square = [0.0f64; 6];
        let mut count = 0u64;
        for cz in lo[2]..=hi[2] {
            for cy in lo[1]..=hi[1] {
                for cx in lo[0]..=hi[0] {
                    let idx = (cz * self.dims[1] + cy) * self.dims[0] + cx;
                    let start = self.cell_starts[idx] as usize;
                    let end = start + self.cell_counts[idx] as usize;
                    for candidate in &self.points[start..end] {
                        if (candidate[0] - point[0]).abs() <= FIELD_RADIUS_M
                            && (candidate[1] - point[1]).abs() <= FIELD_RADIUS_M
                            && (candidate[2] - point[2]).abs() <= FIELD_RADIUS_M
                        {
                            let p = [
                                f64::from(candidate[0]),
                                f64::from(candidate[1]),
                                f64::from(candidate[2]),
                            ];
                            for axis in 0..3 {
                                sum[axis] += p[axis];
                            }
                            square[0] += p[0] * p[0];
                            square[1] += p[0] * p[1];
                            square[2] += p[0] * p[2];
                            square[3] += p[1] * p[1];
                            square[4] += p[1] * p[2];
                            square[5] += p[2] * p[2];
                            count += 1;
                        }
                    }
                }
            }
        }
        if count < FIELD_MIN_POINTS {
            return None;
        }
        let n = count as f64;
        let centroid = [sum[0] / n, sum[1] / n, sum[2] / n];
        // Covariance E[ppᵀ] − ccᵀ (the 1/n factor cancels in
        // the eigenvector and the ratio test).
        let cov = [
            [
                square[0] / n - centroid[0] * centroid[0],
                square[1] / n - centroid[0] * centroid[1],
                square[2] / n - centroid[0] * centroid[2],
            ],
            [
                square[1] / n - centroid[0] * centroid[1],
                square[3] / n - centroid[1] * centroid[1],
                square[4] / n - centroid[1] * centroid[2],
            ],
            [
                square[2] / n - centroid[0] * centroid[2],
                square[4] / n - centroid[1] * centroid[2],
                square[5] / n - centroid[2] * centroid[2],
            ],
        ];
        let (mut normal, lambda_min, lambda_mid) = smallest_eigenvector(cov);
        if lambda_mid <= 0.0 || lambda_min / lambda_mid > FIELD_PLANARITY_MAX {
            return None;
        }
        let offset = [
            f64::from(point[0]) - centroid[0],
            f64::from(point[1]) - centroid[1],
            f64::from(point[2]) - centroid[2],
        ];
        let signed = offset[0] * normal[0] + offset[1] * normal[1] + offset[2] * normal[2];
        if signed.abs() < f64::from(FIELD_OFFSET_MIN_M) {
            return None;
        }
        if signed < 0.0 {
            normal = [-normal[0], -normal[1], -normal[2]];
        }
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if length == 0.0 {
            return None;
        }
        Some([
            (normal[0] / length) as f32,
            (normal[1] / length) as f32,
            (normal[2] / length) as f32,
        ])
    }
}

/// The eigenvector of the smallest eigenvalue of a
/// symmetric 3×3 matrix, with the two smallest eigenvalues,
/// by cyclic Jacobi rotation: a fixed sweep count over a
/// fixed pair order, so the result is a pure function of
/// the input. Eigenvalue ties resolve to the lowest axis
/// index.
fn smallest_eigenvector(cov: [[f64; 3]; 3]) -> ([f64; 3], f64, f64) {
    let mut a = cov;
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _sweep in 0..12 {
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let apq = a[p][q];
            if apq.abs() < 1e-14 {
                continue;
            }
            let tau = (a[q][q] - a[p][p]) / (2.0 * apq);
            let t = tau.signum() / (tau.abs() + (1.0 + tau * tau).sqrt());
            let c = 1.0 / (1.0 + t * t).sqrt();
            let s = t * c;
            for row in &mut a {
                let akp = row[p];
                let akq = row[q];
                row[p] = c * akp - s * akq;
                row[q] = s * akp + c * akq;
            }
            // Row rotation; the pair list has p < q, so the
            // two rows split cleanly.
            let (first, second) = a.split_at_mut(q);
            let row_p = &mut first[p];
            let row_q = &mut second[0];
            for k in 0..3 {
                let apk = row_p[k];
                let aqk = row_q[k];
                row_p[k] = c * apk - s * aqk;
                row_q[k] = s * apk + c * aqk;
            }
            for row in &mut v {
                let vkp = row[p];
                let vkq = row[q];
                row[p] = c * vkp - s * vkq;
                row[q] = s * vkp + c * vkq;
            }
        }
    }
    let mut order = [0usize, 1, 2];
    order.sort_by(|&i, &j| {
        a[i][i]
            .partial_cmp(&a[j][j])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(i.cmp(&j))
    });
    let smallest = order[0];
    (
        [v[0][smallest], v[1][smallest], v[2][smallest]],
        a[order[0]][order[0]],
        a[order[1]][order[1]],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::tube_pair;

    /// Deterministic pseudo-random stream (LCG) for the
    /// brute-force cross-check: fixed seed, no entropy.
    struct Lcg(u64);

    impl Lcg {
        fn next_f32(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
        }
    }

    fn brute_force_closest(
        positions: &[[f32; 3]],
        triangles: &[[u32; 3]],
        query: [f32; 3],
    ) -> ([f32; 3], f32) {
        let mut best: Option<([f32; 3], f32)> = None;
        for tri in triangles {
            let (a, b, c) = (
                positions[tri[0] as usize],
                positions[tri[1] as usize],
                positions[tri[2] as usize],
            );
            let (point, _) = closest_point_on_triangle(query, a, b, c);
            let distance = dot(sub(point, query), sub(point, query)).sqrt();
            if best.is_none_or(|(_, d)| distance < d) {
                best = Some((point, distance));
            }
        }
        best.expect("non-empty triangle set")
    }

    #[test]
    fn bvh_matches_brute_force_on_random_soup() {
        let mut rng = Lcg(0x5eed_2026_1129);
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        // 600 random triangles scattered in a 2 m cube:
        // enough to force several BVH levels.
        for _ in 0..600 {
            let base = positions.len() as u32;
            let centre = [
                rng.next_f32() * 2.0 - 1.0,
                rng.next_f32() * 2.0 - 1.0,
                rng.next_f32() * 2.0 - 1.0,
            ];
            for _ in 0..3 {
                positions.push([
                    centre[0] + (rng.next_f32() - 0.5) * 0.2,
                    centre[1] + (rng.next_f32() - 0.5) * 0.2,
                    centre[2] + (rng.next_f32() - 0.5) * 0.2,
                ]);
            }
            indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
        let index = SurfaceIndex::new(positions.clone(), &indices);
        assert_eq!(index.triangle_count(), 600);
        // Empty field: every patch is undefined, so the
        // query is a pure closest-point search.
        let field = NormalField::new(&[], FIELD_CELL_M);
        let triangles: Vec<[u32; 3]> = indices
            .chunks_exact(3)
            .map(|tri| [tri[0], tri[1], tri[2]])
            .collect();
        for _ in 0..64 {
            let query = [
                rng.next_f32() * 2.4 - 1.2,
                rng.next_f32() * 2.4 - 1.2,
                rng.next_f32() * 2.4 - 1.2,
            ];
            let (hit, _, exhausted) =
                index.closest_compatible(&field, query, [0.0, 0.0, 1.0], -1.0, 10.0, usize::MAX);
            assert!(!exhausted);
            let hit = hit.expect("soup surrounds the query range");
            let (want_point, want_distance) = brute_force_closest(&positions, &triangles, query);
            assert!(
                (hit.distance - want_distance).abs() < 1e-5,
                "BVH distance {} != brute force {want_distance}",
                hit.distance
            );
            assert!(
                dot(sub(hit.point, want_point), sub(hit.point, want_point)).sqrt() < 1e-4,
                "BVH point {:?} != brute force {want_point:?}",
                hit.point
            );
        }
    }

    #[test]
    fn degenerate_triangles_are_excluded_and_counted() {
        // One real triangle, one collinear, one with a
        // repeated index, one out of range.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
        ];
        let indices = vec![0, 1, 2, 0, 1, 3, 0, 1, 1, 0, 1, 99];
        let index = SurfaceIndex::new(positions, &indices);
        assert_eq!(index.triangle_count(), 1);
        assert_eq!(index.excluded_triangles(), 3);
    }

    #[test]
    fn field_normal_points_outward_on_a_tube() {
        // The orientation-free estimate must recover the
        // outward direction on curved patches of both walls
        // of a tube — the discrimination the transfer lives
        // on — from positions alone. The fixture carries the
        // donor class's dense tessellation: the field window
        // must contain a genuine 2-D patch.
        let (positions, _normals, _indices) = tube_pair(0.15, 0.05, 1.0, 129, 64);
        let field = NormalField::new(&positions, FIELD_CELL_M);
        // Right tube, +x wall (point at centre_x + radius).
        let outer = field
            .estimate([0.20, 0.5, 0.0])
            .expect("outer wall patch has a defined field normal");
        assert!(
            outer[0] > 0.9,
            "outer wall estimate must point +x, got {outer:?}"
        );
        // Right tube, -x wall (facing the midline).
        let inner = field
            .estimate([0.10, 0.5, 0.0])
            .expect("inner wall patch has a defined field normal");
        assert!(
            inner[0] < -0.9,
            "inner wall estimate must point -x, got {inner:?}"
        );
        // Front wall.
        let front = field
            .estimate([0.15, 0.5, 0.05])
            .expect("front wall patch has a defined field normal");
        assert!(
            front[2] > 0.9,
            "front wall estimate must point +z, got {front:?}"
        );
        // The shoulder patch, 45° around the tube: the
        // estimate must follow the radius there too — the
        // case a raw centroid-offset direction gets wrong
        // (it reads the chord, not the radius).
        let shoulder_point = [
            0.15 + 0.05 * std::f32::consts::FRAC_1_SQRT_2,
            0.5,
            0.05 * std::f32::consts::FRAC_1_SQRT_2,
        ];
        let shoulder = field
            .estimate(shoulder_point)
            .expect("shoulder patch has a defined field normal");
        let radial = [
            std::f32::consts::FRAC_1_SQRT_2,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ];
        assert!(
            dot(shoulder, radial) > 0.95,
            "shoulder estimate must be radial, got {shoulder:?}"
        );
    }

    #[test]
    fn field_normal_is_undefined_on_a_flat_patch() {
        // A perfectly flat point grid has a dominant plane
        // but nothing signs it: the centroid lies in the
        // plane, so the outward direction is honestly
        // undefined.
        let mut positions = Vec::new();
        for i in 0..21 {
            for j in 0..21 {
                positions.push([i as f32 * 0.002 - 0.02, j as f32 * 0.002 - 0.02, 0.0]);
            }
        }
        let field = NormalField::new(&positions, FIELD_CELL_M);
        assert_eq!(field.estimate([0.0, 0.0, 0.0]), None);
    }
}
