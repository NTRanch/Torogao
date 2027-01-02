//! Generation: the voxel pipeline from source mesh to
//! polygon mesh.
//!
//! Stages: span heightfield (rasterisation, span filters),
//! compact heightfield (connections, agent-radius erosion,
//! distance field), region segmentation, contour tracing,
//! polygon building (edge splitting, ear-clipping
//! triangulation, greedy convex merging), and a detail pass
//! that re-samples polygon vertex heights from the source
//! mesh.
//!
//! The three span filters reproduce the semantics pinned by
//! the upstream Catch2 fixtures (read as text from the
//! oracle clone): the low-hanging rule compares span tops
//! against the climb with the previous span's *original*
//! walkability, so a staircase of low obstacles is only
//! promoted one step; the ledge rule is the traversability
//! form that takes both walkable height and climb.

use crate::{AREA_NULL, Config, MAX_GRID_CELLS, MAX_POLYS, MAX_SPANS, Mesh, NavError, SegMode};
use std::collections::BTreeMap;

/// Direction offsets in cell space: +x, +z, -x, -z.
pub const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Sentinel "no ceiling" height in cells.
const INF_CELLS: i32 = 1 << 29;

/// One solid span in a heightfield column: the interval
/// `[smin, smax)` in cell-height units, with an area id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Bottom of the span (cells above the field base).
    pub smin: u32,
    /// Top of the span.
    pub smax: u32,
    /// Area id (`AREA_NULL` is unwalkable).
    pub area: u8,
}

/// A voxel heightfield: per XZ cell, a sorted list of
/// disjoint spans.
#[derive(Debug, Clone)]
pub struct Heightfield {
    /// Width in cells (X).
    pub width: usize,
    /// Height in cells (Z).
    pub height: usize,
    /// World-space minimum corner.
    pub bmin: [f32; 3],
    /// World-space maximum corner.
    pub bmax: [f32; 3],
    /// Cell size in XZ.
    pub cs: f32,
    /// Cell size in Y.
    pub ch: f32,
    /// Span columns, indexed `x + z * width`, each sorted
    /// by `smin` and non-overlapping.
    pub spans: Vec<Vec<Span>>,
}

impl Heightfield {
    /// An empty heightfield over the given bounds.
    pub fn new(
        width: usize,
        height: usize,
        bmin: [f32; 3],
        bmax: [f32; 3],
        cs: f32,
        ch: f32,
    ) -> Heightfield {
        Heightfield {
            width,
            height,
            bmin,
            bmax,
            cs,
            ch,
            spans: vec![Vec::new(); width * height],
        }
    }

    /// The maximum span height in cells implied by the
    /// field's Y bounds.
    pub fn max_cells_y(&self) -> u32 {
        ((self.bmax[1] - self.bmin[1]) / self.ch).ceil().max(1.0) as u32
    }

    /// The span column at (x, z).
    pub fn column(&self, x: usize, z: usize) -> &[Span] {
        &self.spans[x + z * self.width]
    }
}

/// Adds a span to a column, merging it with every span it
/// overlaps or touches. When merged spans' tops are within
/// `flag_merge_thr` cells, the higher area id wins;
/// otherwise the incoming span's area wins. Zero-size or
/// inverted spans do nothing.
pub fn add_span(
    hf: &mut Heightfield,
    x: usize,
    z: usize,
    smin: u32,
    smax: u32,
    area: u8,
    flag_merge_thr: i32,
) {
    if smin >= smax || x >= hf.width || z >= hf.height {
        return;
    }
    let idx = x + z * hf.width;
    let mut merged = Span { smin, smax, area };
    let mut out: Vec<Span> = Vec::with_capacity(hf.spans[idx].len() + 1);
    for span in hf.spans[idx].drain(..) {
        if span.smax < merged.smin || span.smin > merged.smax {
            out.push(span);
        } else {
            if (span.smax as i32 - merged.smax as i32).abs() <= flag_merge_thr {
                merged.area = merged.area.max(span.area);
            }
            merged.smin = merged.smin.min(span.smin);
            merged.smax = merged.smax.max(span.smax);
        }
    }
    out.push(merged);
    out.sort_by_key(|span| span.smin);
    hf.spans[idx] = out;
}

/// Marks unwalkable spans that sit just above a walkable
/// span as walkable: a low obstacle whose top is within
/// `walkable_climb` cells (top-to-top) of the floor below
/// can be stepped onto. The comparison uses each span's
/// original walkability, so the promotion does not chain.
pub fn filter_low_hanging(hf: &mut Heightfield, walkable_climb: i32) {
    for idx in 0..hf.spans.len() {
        let column = &mut hf.spans[idx];
        let mut previous: Option<(u32, bool, u8)> = None;
        for span in column.iter_mut() {
            let walkable = span.area != AREA_NULL;
            if let Some((prev_smax, prev_walkable, prev_area)) = previous {
                if !walkable
                    && prev_walkable
                    && span.smax as i32 - prev_smax as i32 <= walkable_climb
                {
                    span.area = prev_area;
                }
            }
            previous = Some((span.smax, walkable, span.area));
        }
    }
}

/// Marks walkable spans adjacent to a ledge as unwalkable.
/// A span is a ledge span when some neighbour direction has
/// no traversable floor, or the drop to a traversable
/// neighbour floor exceeds `walkable_climb`, or the range
/// of traversable neighbour floors around it exceeds
/// `walkable_climb` (a steep slope). `walkable_height` is
/// the headroom a traversal between floors requires.
pub fn filter_ledge(hf: &mut Heightfield, walkable_height: i32, walkable_climb: i32) {
    let (w, h) = (hf.width, hf.height);
    // Work on a snapshot of the geometry: the filter reads
    // neighbour smin/smax while writing areas in place,
    // which is safe because areas are never read back as
    // geometry, but a span marked early must still be
    // considered as a source later only if it was walkable
    // when reached; the snapshot of areas gives exactly the
    // upstream in-place order semantics.
    let areas: Vec<Vec<u8>> = hf
        .spans
        .iter()
        .map(|col| col.iter().map(|s| s.area).collect())
        .collect();
    for z in 0..h {
        for x in 0..w {
            let idx = x + z * w;
            for si in 0..hf.spans[idx].len() {
                if areas[idx][si] == AREA_NULL {
                    continue;
                }
                let floor = hf.spans[idx][si].smax as i32;
                let ceiling = match hf.spans[idx].get(si + 1) {
                    Some(next) => next.smin as i32,
                    None => INF_CELLS,
                };
                let mut lowest_diff = INF_CELLS;
                let mut lowest_trav = floor;
                let mut highest_trav = floor;
                'dirs: for &(dx, dz) in &DIRS {
                    let nx = x as i32 + dx;
                    let nz = z as i32 + dz;
                    if nx < 0 || nz < 0 || nx >= w as i32 || nz >= h as i32 {
                        lowest_diff = -walkable_climb - 1;
                        break 'dirs;
                    }
                    let nidx = nx as usize + nz as usize * w;
                    let ncol = &hf.spans[nidx];
                    let first_ceiling = match ncol.first() {
                        Some(first) => first.smin as i32,
                        None => INF_CELLS,
                    };
                    if ceiling.min(first_ceiling) - floor >= walkable_height {
                        lowest_diff = -walkable_climb - 1;
                        break 'dirs;
                    }
                    for (ni, ns) in ncol.iter().enumerate() {
                        let nfloor = ns.smax as i32;
                        let nceil = match ncol.get(ni + 1) {
                            Some(next) => next.smin as i32,
                            None => INF_CELLS,
                        };
                        if ceiling.min(nceil) - floor.max(nfloor) < walkable_height {
                            continue;
                        }
                        let diff = nfloor - floor;
                        lowest_diff = lowest_diff.min(diff);
                        if diff.abs() <= walkable_climb {
                            lowest_trav = lowest_trav.min(nfloor);
                            highest_trav = highest_trav.max(nfloor);
                        } else if diff < -walkable_climb {
                            break;
                        }
                    }
                }
                if lowest_diff < -walkable_climb || highest_trav - lowest_trav > walkable_climb {
                    hf.spans[idx][si].area = AREA_NULL;
                }
            }
        }
    }
}

/// Marks every span whose headroom (ceiling minus floor)
/// is below `walkable_height` cells as unwalkable.
pub fn filter_low_height(hf: &mut Heightfield, walkable_height: i32) {
    for idx in 0..hf.spans.len() {
        let column = &mut hf.spans[idx];
        for si in 0..column.len() {
            let floor = column[si].smax as i32;
            let ceiling = match column.get(si + 1) {
                Some(next) => next.smin as i32,
                None => INF_CELLS,
            };
            if ceiling - floor < walkable_height {
                column[si].area = AREA_NULL;
            }
        }
    }
}

/// Clips a 3D polygon to one cell's XZ box, keeping Y
/// interpolated. Sutherland–Hodgman against the four
/// half-planes.
fn clip_to_cell(
    poly: &[[f32; 3]],
    min_x: f32,
    max_x: f32,
    min_z: f32,
    max_z: f32,
) -> Vec<[f32; 3]> {
    // (axis, bound, keep_greater)
    let planes: [(usize, f32, bool); 4] = [
        (0, min_x, true),
        (0, max_x, false),
        (2, min_z, true),
        (2, max_z, false),
    ];
    let mut current: Vec<[f32; 3]> = poly.to_vec();
    for (axis, bound, keep_greater) in planes {
        if current.is_empty() {
            break;
        }
        let mut next: Vec<[f32; 3]> = Vec::with_capacity(current.len() + 1);
        let mut prev = *current.last().unwrap();
        let mut prev_in = if keep_greater {
            prev[axis] >= bound
        } else {
            prev[axis] <= bound
        };
        for &point in &current {
            let in_now = if keep_greater {
                point[axis] >= bound
            } else {
                point[axis] <= bound
            };
            if in_now != prev_in {
                let denom = point[axis] - prev[axis];
                let t = if denom.abs() > 0.0 {
                    (bound - prev[axis]) / denom
                } else {
                    0.0
                };
                next.push([
                    prev[0] + (point[0] - prev[0]) * t,
                    prev[1] + (point[1] - prev[1]) * t,
                    prev[2] + (point[2] - prev[2]) * t,
                ]);
            }
            if in_now {
                next.push(point);
            }
            prev = point;
            prev_in = in_now;
        }
        current = next;
    }
    current
}

/// Rasterises every mesh triangle into the heightfield.
/// A triangle's spans are walkable when its face normal
/// (from winding) is within the configured slope of
/// vertical; otherwise they are unwalkable.
pub fn rasterize(hf: &mut Heightfield, mesh: &Mesh, slope_cos: f32, flag_merge_thr: i32) {
    let (w, h) = (hf.width, hf.height);
    let (cs, ch) = (hf.cs, hf.ch);
    let bmin = hf.bmin;
    for tri in &mesh.tris {
        let a = mesh.verts[tri[0] as usize];
        let b = mesh.verts[tri[1] as usize];
        let c = mesh.verts[tri[2] as usize];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let normal = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if len.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        let area = if normal[1] / len > slope_cos {
            crate::AREA_WALKABLE
        } else {
            AREA_NULL
        };
        let min_x = a[0].min(b[0]).min(c[0]);
        let max_x = a[0].max(b[0]).max(c[0]);
        let min_z = a[2].min(b[2]).min(c[2]);
        let max_z = a[2].max(b[2]).max(c[2]);
        let x0 = (((min_x - bmin[0]) / cs).floor() as i32).clamp(0, w as i32 - 1);
        let x1 = (((max_x - bmin[0]) / cs).floor() as i32).clamp(0, w as i32 - 1);
        let z0 = (((min_z - bmin[2]) / cs).floor() as i32).clamp(0, h as i32 - 1);
        let z1 = (((max_z - bmin[2]) / cs).floor() as i32).clamp(0, h as i32 - 1);
        let poly = [a, b, c];
        for z in z0..=z1 {
            for x in x0..=x1 {
                let cell_min_x = bmin[0] + x as f32 * cs;
                let cell_min_z = bmin[2] + z as f32 * cs;
                let clipped = clip_to_cell(
                    &poly,
                    cell_min_x,
                    cell_min_x + cs,
                    cell_min_z,
                    cell_min_z + cs,
                );
                if clipped.is_empty() {
                    continue;
                }
                let mut min_y = f32::MAX;
                let mut max_y = f32::MIN;
                for point in &clipped {
                    min_y = min_y.min(point[1]);
                    max_y = max_y.max(point[1]);
                }
                let smin = (((min_y - bmin[1]) / ch).floor() as i32).max(0);
                // Upstream snapping (rcRasterizeTriangle): the
                // span top is clamped to at least one cell
                // above its base, so a surface lying exactly
                // on a cell boundary still rasterises.
                let smax = (((max_y - bmin[1]) / ch).ceil() as i32).max(smin + 1);
                add_span(
                    hf,
                    x as usize,
                    z as usize,
                    smin as u32,
                    smax as u32,
                    area,
                    flag_merge_thr,
                );
            }
        }
    }
}

/// One walkable surface cell in the compact heightfield:
/// a heightfield span with enough headroom above it.
#[derive(Debug, Clone)]
pub struct CompactSpan {
    /// Cell X.
    pub x: usize,
    /// Cell Z.
    pub z: usize,
    /// Floor height (top of the source span), in cells.
    pub y: u32,
    /// Headroom above the floor, capped at walkable
    /// height, in cells.
    pub h: u32,
    /// Ceiling above the floor (bottom of the next span,
    /// or a large sentinel), in cells.
    pub bot: u32,
    /// Area id.
    pub area: u8,
    /// Region id (0 = unassigned); filled by segmentation.
    pub region: u16,
    /// Distance-field value in cells; filled before
    /// watershed segmentation.
    pub dist: u32,
    /// Connected neighbour span index per direction, or
    /// -1 when the direction is not traversable.
    pub con: [i32; 4],
}

/// The compact heightfield: only walkable surface cells,
/// with connections, erosion, and segmentation applied.
#[derive(Debug, Clone)]
pub struct CompactField {
    /// Width in cells (X).
    pub width: usize,
    /// Height in cells (Z).
    pub height: usize,
    /// World-space minimum corner.
    pub bmin: [f32; 3],
    /// Cell size in XZ.
    pub cs: f32,
    /// Cell size in Y.
    pub ch: f32,
    /// All compact spans.
    pub spans: Vec<CompactSpan>,
    /// Per-cell span index ranges: `(start, count)` into
    /// `spans`, indexed `x + z * width`.
    pub cells: Vec<(u32, u32)>,
}

impl CompactField {
    /// The compact spans in one cell.
    pub fn cell_spans(&self, x: usize, z: usize) -> &[CompactSpan] {
        let (start, count) = self.cells[x + z * self.width];
        &self.spans[start as usize..(start + count) as usize]
    }

    /// Indices of the compact spans in one cell.
    pub fn cell_span_indices(&self, x: usize, z: usize) -> std::ops::Range<usize> {
        let (start, count) = self.cells[x + z * self.width];
        start as usize..(start + count) as usize
    }
}

/// Builds the compact heightfield from the filtered span
/// field: a span becomes a compact span when the headroom
/// above it reaches the walkable height.
pub fn build_compact(hf: &Heightfield, config: &Config) -> Result<CompactField, NavError> {
    let height_cells = config.walkable_height_cells();
    let mut spans: Vec<CompactSpan> = Vec::new();
    let mut cells: Vec<(u32, u32)> = Vec::with_capacity(hf.width * hf.height);
    for z in 0..hf.height {
        for x in 0..hf.width {
            let start = spans.len() as u32;
            let column = hf.column(x, z);
            for (i, span) in column.iter().enumerate() {
                if span.area == AREA_NULL {
                    continue;
                }
                let ceiling = match column.get(i + 1) {
                    Some(next) => next.smin,
                    None => INF_CELLS as u32,
                };
                if ceiling as i32 - span.smax as i32 >= height_cells {
                    if spans.len() >= MAX_SPANS {
                        return Err(NavError::limit("compact span limit exceeded"));
                    }
                    spans.push(CompactSpan {
                        x,
                        z,
                        y: span.smax,
                        h: (ceiling - span.smax).min(height_cells as u32),
                        bot: ceiling,
                        area: span.area,
                        region: 0,
                        dist: 0,
                        con: [-1; 4],
                    });
                }
            }
            cells.push((start, spans.len() as u32 - start));
        }
    }
    Ok(CompactField {
        width: hf.width,
        height: hf.height,
        bmin: hf.bmin,
        cs: hf.cs,
        ch: hf.ch,
        spans,
        cells,
    })
}

/// Computes the four-direction connections between compact
/// spans. A direction is traversable when a neighbour span
/// steps by at most the climb and the shared headroom at
/// the higher floor reaches the walkable height.
pub fn build_connections(cf: &mut CompactField, config: &Config) {
    let climb = config.walkable_climb_cells();
    let height_cells = config.walkable_height_cells();
    let (w, h) = (cf.width, cf.height);
    for i in 0..cf.spans.len() {
        let (x, z, y, bot) = (
            cf.spans[i].x,
            cf.spans[i].z,
            cf.spans[i].y as i32,
            cf.spans[i].bot as i32,
        );
        for dir in 0..4 {
            let nx = x as i32 + DIRS[dir].0;
            let nz = z as i32 + DIRS[dir].1;
            if nx < 0 || nz < 0 || nx >= w as i32 || nz >= h as i32 {
                continue;
            }
            let mut best: Option<(i32, i32, usize)> = None; // (|dy|, y, index)
            for j in cf.cell_span_indices(nx as usize, nz as usize) {
                let ns = &cf.spans[j];
                let dy = (ns.y as i32 - y).abs();
                if dy > climb {
                    continue;
                }
                let shared = bot.min(ns.bot as i32) - y.max(ns.y as i32);
                if shared < height_cells {
                    continue;
                }
                let candidate = (dy, ns.y as i32, j);
                if best.is_none_or(|current| candidate < current) {
                    best = Some(candidate);
                }
            }
            if let Some((_, _, j)) = best {
                cf.spans[i].con[dir] = j as i32;
            }
        }
    }
}

/// Undirected adjacency over the connection graph:
/// `adj[i]` is the sorted, deduplicated list of spans
/// connected to span `i` in either direction.
pub fn build_adjacency(cf: &CompactField) -> Vec<Vec<u32>> {
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); cf.spans.len()];
    for (i, span) in cf.spans.iter().enumerate() {
        for &target in &span.con {
            if target >= 0 {
                let j = target as usize;
                adj[i].push(j as u32);
                adj[j].push(i as u32);
            }
        }
    }
    for list in &mut adj {
        list.sort_unstable();
        list.dedup();
    }
    adj
}

/// Erodes walkable area by the agent radius: spans whose
/// BFS distance (in cells, over connections) to a boundary
/// span — one with an untraversable direction — is below
/// the radius in cells lose their walkable area.
pub fn erode(cf: &mut CompactField, config: &Config, adj: &[Vec<u32>]) {
    let radius = config.radius_cells();
    if radius <= 0 {
        return;
    }
    let n = cf.spans.len();
    let mut dist = vec![u32::MAX; n];
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for (i, span) in cf.spans.iter().enumerate() {
        if span.area != AREA_NULL && span.con.iter().any(|&c| c < 0) {
            dist[i] = 0;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for &j in &adj[i] {
            let j = j as usize;
            if dist[j] == u32::MAX && cf.spans[j].area != AREA_NULL {
                dist[j] = dist[i] + 1;
                queue.push_back(j);
            }
        }
    }
    for (i, span) in cf.spans.iter_mut().enumerate() {
        if span.area != AREA_NULL && dist[i] < radius as u32 {
            span.area = AREA_NULL;
        }
    }
}

/// An area-marking volume applied to the compact field
/// before segmentation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AreaMark {
    /// Axis-aligned box in world space.
    Box {
        /// Minimum corner.
        min: [f32; 3],
        /// Maximum corner.
        max: [f32; 3],
        /// Area id to assign.
        area: u8,
    },
    /// Vertical cylinder in world space.
    Cylinder {
        /// Centre of the cylinder base axis.
        center: [f32; 3],
        /// Radius in XZ.
        radius: f32,
        /// Lowest floor height marked.
        y_min: f32,
        /// Highest floor height marked.
        y_max: f32,
        /// Area id to assign.
        area: u8,
    },
}

/// Applies area marks to walkable compact spans by their
/// cell-centre position and floor height.
pub fn apply_area_marks(cf: &mut CompactField, marks: &[AreaMark]) {
    if marks.is_empty() {
        return;
    }
    for span in cf.spans.iter_mut() {
        if span.area == AREA_NULL {
            continue;
        }
        let px = cf.bmin[0] + (span.x as f32 + 0.5) * cf.cs;
        let pz = cf.bmin[2] + (span.z as f32 + 0.5) * cf.cs;
        let py = cf.bmin[1] + span.y as f32 * cf.ch;
        for mark in marks {
            let hit = match *mark {
                AreaMark::Box { min, max, .. } => {
                    px >= min[0]
                        && px <= max[0]
                        && py >= min[1]
                        && py <= max[1]
                        && pz >= min[2]
                        && pz <= max[2]
                }
                AreaMark::Cylinder {
                    center,
                    radius,
                    y_min,
                    y_max,
                    ..
                } => {
                    let dx = px - center[0];
                    let dz = pz - center[2];
                    dx * dx + dz * dz <= radius * radius && py >= y_min && py <= y_max
                }
            };
            if hit {
                span.area = match *mark {
                    AreaMark::Box { area, .. } => area,
                    AreaMark::Cylinder { area, .. } => area,
                };
            }
        }
    }
}

/// Computes the watershed distance field: BFS distance in
/// cells from the nearest boundary span (a span with an
/// untraversable direction, or a connection to a span of a
/// different area), travelling only between spans of equal
/// area.
pub fn build_distance_field(cf: &mut CompactField, adj: &[Vec<u32>]) {
    for span in cf.spans.iter_mut() {
        span.dist = u32::MAX;
    }
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for i in 0..cf.spans.len() {
        if cf.spans[i].area == AREA_NULL {
            continue;
        }
        let area = cf.spans[i].area;
        let boundary = cf.spans[i].con.iter().any(|&c| c < 0)
            || cf.spans[i]
                .con
                .iter()
                .filter(|&&c| c >= 0)
                .any(|&c| cf.spans[c as usize].area != area);
        if boundary {
            cf.spans[i].dist = 0;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        let (area, dist) = (cf.spans[i].area, cf.spans[i].dist);
        for &j in &adj[i] {
            let j = j as usize;
            if cf.spans[j].area == area && cf.spans[j].dist == u32::MAX {
                cf.spans[j].dist = dist + 1;
                queue.push_back(j);
            }
        }
    }
    for span in cf.spans.iter_mut() {
        if span.dist == u32::MAX {
            span.dist = 0;
        }
    }
}

/// Segments the compact field into regions. Region ids
/// start at 1; 0 means unassigned. Regions never span two
/// area ids. Returns the number of regions.
pub fn segment(cf: &mut CompactField, config: &Config, adj: &[Vec<u32>]) -> Result<u16, NavError> {
    let count = match config.segmentation {
        SegMode::Watershed => segment_watershed(cf, adj)?,
        SegMode::Monotone => segment_monotone(cf, adj)?,
        SegMode::Layers => segment_layers(cf, adj)?,
    };
    merge_small_regions(cf, config, adj, count)
}

/// The cured watershed: a level flood over the distance
/// field. Spans are processed by descending distance; each
/// adopts the region of its highest-distance assigned
/// neighbour (smallest region id on ties), propagating
/// across same-level neighbours; whatever remains
/// unassigned at a level seeds one new region per
/// connected component.
fn segment_watershed(cf: &mut CompactField, adj: &[Vec<u32>]) -> Result<u16, NavError> {
    let n = cf.spans.len();
    let mut order: Vec<usize> = (0..n).filter(|&i| cf.spans[i].area != AREA_NULL).collect();
    order.sort_by(|&a, &b| cf.spans[b].dist.cmp(&cf.spans[a].dist).then(a.cmp(&b)));
    let mut next_region: u32 = 1;
    let mut pos = 0;
    while pos < order.len() {
        let level = cf.spans[order[pos]].dist;
        let mut end = pos;
        while end < order.len() && cf.spans[order[end]].dist == level {
            end += 1;
        }
        let group = &order[pos..end];
        // Adoption with same-level propagation.
        loop {
            let mut progress = false;
            for &i in group {
                if cf.spans[i].region != 0 {
                    continue;
                }
                let area = cf.spans[i].area;
                let mut best: Option<(u32, u16)> = None; // (neighbour dist, region)
                for &j in &adj[i] {
                    let j = j as usize;
                    let region = cf.spans[j].region;
                    if region == 0 || cf.spans[j].area != area {
                        continue;
                    }
                    let candidate = (cf.spans[j].dist, region);
                    let better = match best {
                        None => true,
                        Some((bd, br)) => {
                            candidate.0 > bd || (candidate.0 == bd && candidate.1 < br)
                        }
                    };
                    if better {
                        best = Some(candidate);
                    }
                }
                if let Some((_, region)) = best {
                    cf.spans[i].region = region;
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        // Seed new regions from the remaining components.
        for &i in group {
            if cf.spans[i].region != 0 {
                continue;
            }
            if next_region > u16::MAX as u32 - 1 {
                return Err(NavError::limit("region count exceeds u16 range"));
            }
            let region = next_region as u16;
            next_region += 1;
            let area = cf.spans[i].area;
            let mut stack = vec![i];
            cf.spans[i].region = region;
            while let Some(current) = stack.pop() {
                for &j in &adj[current] {
                    let j = j as usize;
                    if cf.spans[j].region == 0
                        && cf.spans[j].area == area
                        && cf.spans[j].dist == level
                    {
                        cf.spans[j].region = region;
                        stack.push(j);
                    }
                }
            }
        }
        pos = end;
    }
    Ok((next_region - 1) as u16)
}

/// Sweep-line monotone segmentation: each span joins the
/// region of its already-processed -z neighbour, else its
/// -x neighbour, else seeds a new region.
fn segment_monotone(cf: &mut CompactField, adj: &[Vec<u32>]) -> Result<u16, NavError> {
    let _ = adj;
    let mut order: Vec<usize> = (0..cf.spans.len())
        .filter(|&i| cf.spans[i].area != AREA_NULL)
        .collect();
    order.sort_by(|&a, &b| {
        (cf.spans[a].z, cf.spans[a].x, a).cmp(&(cf.spans[b].z, cf.spans[b].x, b))
    });
    let mut next_region: u32 = 1;
    for i in order {
        let area = cf.spans[i].area;
        let mut chosen = 0u16;
        for dir in [3usize, 2usize] {
            let target = cf.spans[i].con[dir];
            if target >= 0 {
                let region = cf.spans[target as usize].region;
                if region != 0 && cf.spans[target as usize].area == area {
                    chosen = region;
                    break;
                }
            }
        }
        if chosen == 0 {
            if next_region > u16::MAX as u32 - 1 {
                return Err(NavError::limit("region count exceeds u16 range"));
            }
            chosen = next_region as u16;
            next_region += 1;
        }
        cf.spans[i].region = chosen;
    }
    Ok((next_region - 1) as u16)
}

/// Height-layer segmentation: connected components over
/// connections whose headroom intervals overlap by at
/// least one cell.
fn segment_layers(cf: &mut CompactField, adj: &[Vec<u32>]) -> Result<u16, NavError> {
    let n = cf.spans.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..n {
        if cf.spans[i].area == AREA_NULL {
            continue;
        }
        for &j in &adj[i] {
            let j = j as usize;
            if cf.spans[j].area != cf.spans[i].area {
                continue;
            }
            let overlap = (cf.spans[i].bot as i32).min(cf.spans[j].bot as i32)
                - (cf.spans[i].y as i32).max(cf.spans[j].y as i32);
            if overlap >= 1 {
                let (ra, rb) = (find(&mut parent, i), find(&mut parent, j));
                if ra != rb {
                    parent[rb.max(ra)] = ra.min(rb);
                }
            }
        }
    }
    let mut next_region: u32 = 1;
    let mut roots: BTreeMap<usize, u16> = BTreeMap::new();
    for (i, span) in cf.spans.iter_mut().enumerate().take(n) {
        if span.area == AREA_NULL {
            continue;
        }
        let root = find(&mut parent, i);
        let region = match roots.get(&root) {
            Some(&region) => region,
            None => {
                if next_region > u16::MAX as u32 - 1 {
                    return Err(NavError::limit("region count exceeds u16 range"));
                }
                let region = next_region as u16;
                next_region += 1;
                roots.insert(root, region);
                region
            }
        };
        span.region = region;
    }
    Ok((next_region - 1) as u16)
}

/// Merges regions at or below the merge size into the
/// neighbour they share the longest border with, and
/// removes regions below the minimum size that have no
/// same-area neighbour. Returns the surviving region
/// count (ids are not compacted).
fn merge_small_regions(
    cf: &mut CompactField,
    config: &Config,
    adj: &[Vec<u32>],
    region_count: u16,
) -> Result<u16, NavError> {
    let merge_size = config.region_merge_size as usize;
    let min_size = config.region_min_size as usize;
    loop {
        let mut sizes: BTreeMap<u16, usize> = BTreeMap::new();
        let mut areas: BTreeMap<u16, u8> = BTreeMap::new();
        for span in cf.spans.iter() {
            if span.region != 0 {
                *sizes.entry(span.region).or_insert(0) += 1;
                areas.entry(span.region).or_insert(span.area);
            }
        }
        let mut changed = false;
        let regions: Vec<u16> = sizes.keys().copied().collect();
        for region in regions {
            let size = sizes[&region];
            if size > merge_size {
                continue;
            }
            // Border length to each same-area neighbour.
            let mut border: BTreeMap<u16, usize> = BTreeMap::new();
            for (i, span) in cf.spans.iter().enumerate() {
                if span.region != region {
                    continue;
                }
                for &j in &adj[i] {
                    let other = &cf.spans[j as usize];
                    if other.region != 0 && other.region != region && other.area == span.area {
                        *border.entry(other.region).or_insert(0) += 1;
                    }
                }
            }
            let best = border
                .iter()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                .map(|(&region, _)| region);
            match best {
                Some(target) => {
                    for span in cf.spans.iter_mut() {
                        if span.region == region {
                            span.region = target;
                        }
                    }
                    changed = true;
                }
                None => {
                    if size < min_size {
                        for span in cf.spans.iter_mut() {
                            if span.region == region {
                                span.region = 0;
                                span.area = AREA_NULL;
                            }
                        }
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    let _ = region_count;
    let surviving: std::collections::BTreeSet<u16> = cf
        .spans
        .iter()
        .map(|s| s.region)
        .filter(|&r| r != 0)
        .collect();
    Ok(surviving.len() as u16)
}

/// One traced contour vertex in grid space (before edge
/// splitting), with its world Y.
#[derive(Debug, Clone, Copy)]
struct GridVert {
    gx: i32,
    gz: i32,
    y: f32,
}

/// A region contour: a single closed loop in grid space.
#[derive(Debug, Clone)]
pub struct Contour {
    /// Region the contour belongs to.
    pub region: u16,
    /// Area id of the region.
    pub area: u8,
    /// Loop vertices in grid coordinates (fractional
    /// after edge splitting is applied downstream), with
    /// world Y. Counter-clockwise in the XZ plane.
    pub verts: Vec<[f32; 3]>, // [grid_x, y, grid_z]
}

/// Traces the border loops of every region and returns
/// the largest loop per region, collinear-reduced and
/// simplified with shared-border corners pinned.
pub fn build_contours(cf: &CompactField, config: &Config) -> Vec<Contour> {
    // Group span indices by region.
    let mut by_region: BTreeMap<u16, Vec<usize>> = BTreeMap::new();
    for (i, span) in cf.spans.iter().enumerate() {
        if span.region != 0 {
            by_region.entry(span.region).or_default().push(i);
        }
    }
    let mut contours = Vec::new();
    for (region, spans) in &by_region {
        let area = cf.spans[spans[0]].area;
        // Border edges: (from, to, y).
        let mut edges: Vec<BorderEdge> = Vec::new();
        for &i in spans {
            let span = &cf.spans[i];
            let (x, z) = (span.x as i32, span.z as i32);
            let y = cf.bmin[1] + span.y as f32 * cf.ch;
            for (dir, &target) in span.con.iter().enumerate() {
                let border = target < 0 || cf.spans[target as usize].region != *region;
                if !border {
                    continue;
                }
                let (from, to) = match dir {
                    0 => ((x + 1, z), (x + 1, z + 1)),
                    1 => ((x + 1, z + 1), (x, z + 1)),
                    2 => ((x, z + 1), (x, z)),
                    _ => ((x, z), (x + 1, z)),
                };
                edges.push((from, to, y));
            }
        }
        if edges.is_empty() {
            continue;
        }
        let loops = chain_loops(&edges);
        // Largest loop by absolute signed area wins.
        let mut best: Option<(f64, Vec<GridVert>)> = None;
        for verts in loops {
            if verts.len() < 3 {
                continue;
            }
            let signed = signed_area(&verts);
            let better = match &best {
                None => true,
                Some((area, _)) => signed.abs() > *area,
            };
            if better {
                best = Some((signed, verts));
            }
        }
        let Some((signed, mut verts)) = best else {
            continue;
        };
        if signed < 0.0 {
            verts.reverse();
        }
        remove_collinear(&mut verts);
        if verts.len() < 3 {
            continue;
        }
        let pinned = compute_pinned(cf, config, &verts);
        let kept = simplify_loop(cf, config, &verts, &pinned);
        if kept.len() < 3 {
            continue;
        }
        contours.push(Contour {
            region: *region,
            area,
            verts: kept
                .iter()
                .map(|v| [v.gx as f32, v.y, v.gz as f32])
                .collect(),
        });
    }
    contours
}

/// Signed area of a grid loop (shoelace, in the XZ plane).
fn signed_area(verts: &[GridVert]) -> f64 {
    let mut sum = 0.0f64;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        sum += a.gx as f64 * b.gz as f64 - b.gx as f64 * a.gz as f64;
    }
    sum / 2.0
}

/// One directed border edge: `(from, to, y)` — grid
/// corners plus the sampled surface height.
type BorderEdge = ((i32, i32), (i32, i32), f32);

/// Chains directed border edges into closed loops by the
/// face-walk rule: at each vertex, take the outgoing edge
/// with the sharpest right turn relative to the reversed
/// incoming direction, which keeps loops on pinch points
/// separate.
fn chain_loops(edges: &[BorderEdge]) -> Vec<Vec<GridVert>> {
    let mut outgoing: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (i, edge) in edges.iter().enumerate() {
        outgoing.entry(edge.0).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let dir_of = |edge: &BorderEdge| -> usize {
        let dx = edge.1.0 - edge.0.0;
        let dz = edge.1.1 - edge.0.1;
        match (dx, dz) {
            (1, 0) => 0,
            (0, 1) => 1,
            (-1, 0) => 2,
            _ => 3,
        }
    };
    let mut loops = Vec::new();
    for start in 0..edges.len() {
        if used[start] {
            continue;
        }
        let mut verts: Vec<GridVert> = Vec::new();
        let mut current = start;
        loop {
            used[current] = true;
            let edge = &edges[current];
            verts.push(GridVert {
                gx: edge.0.0,
                gz: edge.0.1,
                y: edge.2,
            });
            let vertex = edge.1;
            let arrived = dir_of(edge);
            if vertex == edges[start].0 {
                break;
            }
            // Sharpest right turn from the reversed heading:
            // candidate directions in order.
            let reversed = (arrived + 2) % 4;
            let mut next: Option<usize> = None;
            for step in [3usize, 2, 1, 0] {
                let want = (reversed + step) % 4;
                if let Some(candidates) = outgoing.get(&vertex) {
                    for &candidate in candidates {
                        if !used[candidate] && dir_of(&edges[candidate]) == want {
                            next = Some(candidate);
                            break;
                        }
                    }
                }
                if next.is_some() {
                    break;
                }
            }
            match next {
                Some(candidate) => current = candidate,
                None => break, // open chain; discard by len check
            }
            if verts.len() > edges.len() {
                break;
            }
        }
        if verts.len() >= 3 {
            loops.push(verts);
        }
    }
    loops
}

/// Removes points that lie exactly on the segment between
/// their neighbours (grid-exact test), repeating until
/// stable.
fn remove_collinear(verts: &mut Vec<GridVert>) {
    loop {
        if verts.len() < 3 {
            return;
        }
        let n = verts.len();
        let mut removed = false;
        for i in 0..n {
            let prev = verts[(i + n - 1) % n];
            let cur = verts[i];
            let next = verts[(i + 1) % n];
            let cross = (cur.gx - prev.gx) as i64 * (next.gz - cur.gz) as i64
                - (cur.gz - prev.gz) as i64 * (next.gx - cur.gx) as i64;
            let dot = (cur.gx - prev.gx) as i64 * (next.gx - cur.gx) as i64
                + (cur.gz - prev.gz) as i64 * (next.gz - cur.gz) as i64;
            if cross == 0 && dot > 0 {
                verts.remove(i);
                removed = true;
                break;
            }
        }
        if !removed {
            return;
        }
    }
}

/// A contour corner is pinned when the cells around it
/// hold spans of at least two distinct regions at a
/// comparable height: both sides of a shared border then
/// keep the corner, so simplified borders cannot desync.
fn compute_pinned(cf: &CompactField, config: &Config, verts: &[GridVert]) -> Vec<bool> {
    let climb = config.walkable_climb_cells();
    verts
        .iter()
        .map(|v| {
            let y_cells = ((v.y - cf.bmin[1]) / cf.ch).round() as i32;
            let mut regions: Vec<u16> = Vec::new();
            for (cx, cz) in [
                (v.gx - 1, v.gz - 1),
                (v.gx, v.gz - 1),
                (v.gx - 1, v.gz),
                (v.gx, v.gz),
            ] {
                if cx < 0 || cz < 0 || cx >= cf.width as i32 || cz >= cf.height as i32 {
                    continue;
                }
                for span in cf.cell_spans(cx as usize, cz as usize) {
                    if span.area != AREA_NULL
                        && (span.y as i32 - y_cells).abs() <= climb
                        && span.region != 0
                        && !regions.contains(&span.region)
                    {
                        regions.push(span.region);
                    }
                }
            }
            regions.len() >= 2
        })
        .collect()
}

/// Douglas–Peucker simplification of the loop in world XZ,
/// run per chain between pinned anchor points so chains
/// shared with a neighbouring region simplify identically
/// from both sides.
fn simplify_loop(
    cf: &CompactField,
    config: &Config,
    verts: &[GridVert],
    pinned: &[bool],
) -> Vec<GridVert> {
    let n = verts.len();
    let world = |v: &GridVert| {
        (
            cf.bmin[0] + v.gx as f32 * cf.cs,
            cf.bmin[2] + v.gz as f32 * cf.cs,
        )
    };
    let mut anchors: Vec<usize> = (0..n).filter(|&i| pinned[i]).collect();
    if anchors.len() < 2 {
        // Anchor on the point with the smallest (gz, gx)
        // and the point farthest from it.
        let start = (0..n)
            .min_by_key(|&i| (verts[i].gz, verts[i].gx))
            .unwrap_or(0);
        let (sx, sz) = world(&verts[start]);
        let far = (0..n)
            .max_by(|&a, &b| {
                let (ax, az) = world(&verts[a]);
                let (bx, bz) = world(&verts[b]);
                let da = (ax - sx) * (ax - sx) + (az - sz) * (az - sz);
                let db = (bx - sx) * (bx - sx) + (bz - sz) * (bz - sz);
                da.total_cmp(&db).then(b.cmp(&a))
            })
            .unwrap_or(start);
        anchors = vec![start, far];
        anchors.sort_unstable();
    }
    let mut keep = vec![false; n];
    for (k, &anchor) in anchors.iter().enumerate() {
        keep[anchor] = true;
        let next_anchor = anchors[(k + 1) % anchors.len()];
        // Chain from anchor to next_anchor in loop order.
        let mut chain: Vec<usize> = Vec::new();
        let mut i = anchor;
        loop {
            chain.push(i);
            if i == next_anchor {
                break;
            }
            i = (i + 1) % n;
        }
        // Iterative Douglas–Peucker over the chain.
        let mut stack: Vec<(usize, usize)> = vec![(0, chain.len() - 1)];
        while let Some((lo, hi)) = stack.pop() {
            if hi <= lo + 1 {
                continue;
            }
            let (ax, az) = world(&verts[chain[lo]]);
            let (bx, bz) = world(&verts[chain[hi]]);
            let (dx, dz) = (bx - ax, bz - az);
            let len2 = dx * dx + dz * dz;
            let mut worst: Option<(f32, usize)> = None;
            for mid in lo + 1..hi {
                let (px, pz) = world(&verts[chain[mid]]);
                let dist = if len2 > 0.0 {
                    ((px - ax) * dz - (pz - az) * dx).abs() / len2.sqrt()
                } else {
                    ((px - ax) * (px - ax) + (pz - az) * (pz - az)).sqrt()
                };
                if worst.is_none_or(|(d, _)| dist > d) {
                    worst = Some((dist, mid));
                }
            }
            if let Some((dist, mid)) = worst {
                if dist > config.max_simplification_error {
                    keep[chain[mid]] = true;
                    stack.push((lo, mid));
                    stack.push((mid, hi));
                }
            }
        }
    }
    (0..n).filter(|&i| keep[i]).map(|i| verts[i]).collect()
}

/// A polygon of the built mesh before linking.
#[derive(Debug, Clone)]
pub struct RawPoly {
    /// Vertex indices into the generated vertex list.
    pub verts: Vec<u32>,
    /// Area id.
    pub area: u8,
    /// Source region id.
    pub region: u16,
}

/// Splits contour edges longer than the configured
/// maximum into near-equal segments (Y interpolated), as
/// the cure for single-quad regions whose centroid rule
/// could never be satisfied.
fn split_edges(verts: &[[f32; 3]], bmin: [f32; 3], cs: f32, max_edge: f32) -> Vec<[f32; 3]> {
    let mut out: Vec<[f32; 3]> = Vec::new();
    let n = verts.len();
    for i in 0..n {
        let a = verts[i];
        let b = verts[(i + 1) % n];
        out.push(a);
        if max_edge > 0.0 {
            let ax = bmin[0] + a[0] * cs;
            let az = bmin[2] + a[2] * cs;
            let bx = bmin[0] + b[0] * cs;
            let bz = bmin[2] + b[2] * cs;
            let len = ((bx - ax) * (bx - ax) + (bz - az) * (bz - az)).sqrt();
            if len > max_edge {
                let segments = (len / max_edge).ceil() as usize;
                for s in 1..segments {
                    let t = s as f32 / segments as f32;
                    out.push([
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        a[2] + (b[2] - a[2]) * t,
                    ]);
                }
            }
        }
    }
    out
}

/// 2D cross product in the XZ plane.
fn cross2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[2] - b[2]) - (b[2] - a[2]) * (c[0] - b[0])
}

/// Ear-clipping triangulation of a CCW ring (grid XZ
/// coordinates in `[0]`/`[2]`, Y in `[1]`). Deterministic
/// scan order; a best-effort fallback clip guarantees
/// termination on numerically degenerate rings.
fn triangulate(ring: &[[f32; 3]]) -> Vec<[usize; 3]> {
    let mut work: Vec<usize> = (0..ring.len()).collect();
    let mut tris = Vec::new();
    while work.len() > 3 {
        let m = work.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = work[(i + m - 1) % m];
            let cur = work[i];
            let next = work[(i + 1) % m];
            let (a, b, c) = (ring[prev], ring[cur], ring[next]);
            if cross2(a, b, c) <= 1e-9 {
                continue;
            }
            let mut inside = false;
            for &other in &work {
                if other == prev || other == cur || other == next {
                    continue;
                }
                let p = ring[other];
                let d1 = cross2(a, b, p);
                let d2 = cross2(b, c, p);
                let d3 = cross2(c, a, p);
                if d1 > 1e-9 && d2 > 1e-9 && d3 > 1e-9 {
                    inside = true;
                    break;
                }
            }
            if inside {
                continue;
            }
            tris.push([prev, cur, next]);
            work.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate ring: clip the most convex vertex.
            let mut best: Option<(f32, usize)> = None;
            for i in 0..m {
                let prev = work[(i + m - 1) % m];
                let cur = work[i];
                let next = work[(i + 1) % m];
                let value = cross2(ring[prev], ring[cur], ring[next]);
                if best.is_none_or(|(v, _)| value > v) {
                    best = Some((value, i));
                }
            }
            let i = best.map(|(_, i)| i).unwrap_or(0);
            let prev = work[(i + m - 1) % m];
            let cur = work[i];
            let next = work[(i + 1) % m];
            tris.push([prev, cur, next]);
            work.remove(i);
        }
    }
    if work.len() == 3 {
        tris.push([work[0], work[1], work[2]]);
    }
    tris
}

/// Convexity of a CCW ring: every turn is non-negative
/// (collinear allowed) within tolerance.
fn ring_is_convex(ring: &[[f32; 3]], indices: &[usize]) -> bool {
    let m = indices.len();
    if m < 3 {
        return false;
    }
    for i in 0..m {
        let a = ring[indices[i]];
        let b = ring[indices[(i + 1) % m]];
        let c = ring[indices[(i + 2) % m]];
        if cross2(a, b, c) < -1e-6 {
            return false;
        }
    }
    true
}

/// Tries to merge two rings that share the edge (a, b)
/// traversed in opposite directions. Returns the merged
/// ring when it is convex and within the vertex limit.
fn try_merge(p: &[usize], q: &[usize], ring: &[[f32; 3]], max_verts: usize) -> Option<Vec<usize>> {
    // Find the shared edge: consecutive a -> b in p and
    // b -> a in q.
    let mut shared: Option<(usize, usize)> = None;
    for i in 0..p.len() {
        let a = p[i];
        let b = p[(i + 1) % p.len()];
        for j in 0..q.len() {
            if q[j] == b && q[(j + 1) % q.len()] == a {
                shared = Some((a, b));
                break;
            }
        }
        if shared.is_some() {
            break;
        }
    }
    let (a, b) = shared?;
    // p rotated to start at b and end at a.
    let p_start = p.iter().position(|&v| v == b)?;
    let mut merged: Vec<usize> = (0..p.len()).map(|k| p[(p_start + k) % p.len()]).collect();
    // q rotated to start at a and end at b; contribute its
    // interior vertices.
    let q_start = q.iter().position(|&v| v == a)?;
    let q_rot: Vec<usize> = (0..q.len()).map(|k| q[(q_start + k) % q.len()]).collect();
    if q_rot[q_rot.len() - 1] != b {
        return None;
    }
    merged.extend_from_slice(&q_rot[1..q_rot.len() - 1]);
    if merged.len() > max_verts || merged.len() < 3 {
        return None;
    }
    let mut seen: Vec<usize> = Vec::new();
    for &v in &merged {
        if seen.contains(&v) {
            return None;
        }
        seen.push(v);
    }
    if ring_is_convex(ring, &merged) {
        Some(merged)
    } else {
        None
    }
}

/// Builds polygons from contours: edge splitting,
/// triangulation, greedy convex merging, vertex
/// interning (millimetre-quantised keys), and the detail
/// pass that re-samples vertex heights from the source
/// mesh.
pub fn build_polys(
    contours: &[Contour],
    cf: &CompactField,
    config: &Config,
    mesh: &Mesh,
) -> (Vec<[f32; 3]>, Vec<RawPoly>) {
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut intern: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    let mut polys: Vec<RawPoly> = Vec::new();
    let key = |p: [f32; 3]| {
        (
            (p[0] as f64 * 1000.0).round() as i64,
            (p[1] as f64 * 1000.0).round() as i64,
            (p[2] as f64 * 1000.0).round() as i64,
        )
    };
    for contour in contours {
        // Split in grid space, then convert to world.
        let split = split_edges(&contour.verts, cf.bmin, cf.cs, config.max_edge_length);
        let split_world: Vec<[f32; 3]> = split
            .iter()
            .map(|v| [cf.bmin[0] + v[0] * cf.cs, v[1], cf.bmin[2] + v[2] * cf.cs])
            .collect();
        if split_world.len() < 3 {
            continue;
        }
        let tris = triangulate(&split_world);
        let mut rings: Vec<Vec<usize>> = tris.iter().map(|t| t.to_vec()).collect();
        // Greedy convex merging, restarting after each
        // successful merge for determinism.
        loop {
            let mut merged_any = false;
            'scan: for i in 0..rings.len() {
                for j in (i + 1)..rings.len() {
                    if let Some(merged) = try_merge(
                        &rings[i],
                        &rings[j],
                        &split_world,
                        config.max_verts_per_poly as usize,
                    ) {
                        rings[i] = merged;
                        rings.remove(j);
                        merged_any = true;
                        break 'scan;
                    }
                }
            }
            if !merged_any {
                break;
            }
        }
        for ring in rings {
            let mut indices = Vec::with_capacity(ring.len());
            for &local in &ring {
                let point = split_world[local];
                let k = key(point);
                let index = match intern.get(&k) {
                    Some(&index) => index,
                    None => {
                        let index = verts.len() as u32;
                        verts.push(point);
                        intern.insert(k, index);
                        index
                    }
                };
                indices.push(index);
            }
            polys.push(RawPoly {
                verts: indices,
                area: contour.area,
                region: contour.region,
            });
        }
    }
    refine_heights(&mut verts, mesh, config);
    (verts, polys)
}

/// Detail pass: replaces each polygon vertex's height
/// with the source-mesh height at its XZ, choosing the
/// surface closest to the quantised span height (and at
/// most one agent height away).
fn refine_heights(verts: &mut [[f32; 3]], mesh: &Mesh, config: &Config) {
    if mesh.tris.is_empty() || verts.is_empty() {
        return;
    }
    let (bmin, bmax) = mesh.bounds();
    let extent = (bmax[0] - bmin[0]).max(bmax[2] - bmin[2]).max(1.0);
    let cell = (extent / 64.0).max(0.5);
    let mut buckets: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
    for (ti, tri) in mesh.tris.iter().enumerate() {
        let xs: Vec<f32> = tri.iter().map(|&vi| mesh.verts[vi as usize][0]).collect();
        let zs: Vec<f32> = tri.iter().map(|&vi| mesh.verts[vi as usize][2]).collect();
        let x0 = ((xs.iter().cloned().fold(f32::MAX, f32::min) - bmin[0]) / cell).floor() as i32;
        let x1 = ((xs.iter().cloned().fold(f32::MIN, f32::max) - bmin[0]) / cell).floor() as i32;
        let z0 = ((zs.iter().cloned().fold(f32::MAX, f32::min) - bmin[2]) / cell).floor() as i32;
        let z1 = ((zs.iter().cloned().fold(f32::MIN, f32::max) - bmin[2]) / cell).floor() as i32;
        for bx in x0..=x1 {
            for bz in z0..=z1 {
                buckets.entry((bx, bz)).or_default().push(ti as u32);
            }
        }
    }
    let max_delta = config.agent_height;
    for vert in verts.iter_mut() {
        let bx = ((vert[0] - bmin[0]) / cell).floor() as i32;
        let bz = ((vert[2] - bmin[2]) / cell).floor() as i32;
        let Some(candidates) = buckets.get(&(bx, bz)) else {
            continue;
        };
        let mut best: Option<f32> = None;
        for &ti in candidates {
            let tri = mesh.tris[ti as usize];
            let a = mesh.verts[tri[0] as usize];
            let b = mesh.verts[tri[1] as usize];
            let c = mesh.verts[tri[2] as usize];
            let denom = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
            if denom.abs() < 1e-12 {
                continue;
            }
            let w0 = ((b[2] - c[2]) * (vert[0] - c[0]) + (c[0] - b[0]) * (vert[2] - c[2])) / denom;
            let w1 = ((c[2] - a[2]) * (vert[0] - c[0]) + (a[0] - c[0]) * (vert[2] - c[2])) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let y = w0 * a[1] + w1 * b[1] + w2 * c[1];
            if (y - vert[1]).abs() <= max_delta
                && best.is_none_or(|current| (y - vert[1]).abs() < (current - vert[1]).abs())
            {
                best = Some(y);
            }
        }
        if let Some(y) = best {
            vert[1] = y;
        }
    }
}

/// Build statistics for the record and the probe.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildStats {
    /// Spans in the raw heightfield.
    pub heightfield_spans: usize,
    /// Spans in the compact heightfield (pre-erosion).
    pub compact_spans: usize,
    /// Surviving regions after merging.
    pub regions: u16,
    /// Contours traced.
    pub contours: usize,
}

/// The output of the generation pipeline.
#[derive(Debug, Clone)]
pub struct Generated {
    /// Polygon vertices (detail-refined heights).
    pub verts: Vec<[f32; 3]>,
    /// Polygons with region and area ids.
    pub polys: Vec<RawPoly>,
    /// World-space minimum corner of the field.
    pub bmin: [f32; 3],
    /// World-space maximum corner of the field.
    pub bmax: [f32; 3],
    /// Build statistics.
    pub stats: BuildStats,
    /// Per-cell region id of the cell's first segmented
    /// span (0 = none), for the probe map.
    pub region_grid: Vec<u16>,
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// Cell size in XZ.
    pub cs: f32,
    /// Cell size in Y.
    pub ch: f32,
}

/// Runs the full generation pipeline.
pub fn generate(mesh: &Mesh, config: &Config, marks: &[AreaMark]) -> Result<Generated, NavError> {
    config.validate()?;
    mesh.validate()?;
    let (bmin, bmax) = mesh.bounds();
    let width = (((bmax[0] - bmin[0]) / config.cell_size).ceil() as usize).max(1);
    let height = (((bmax[2] - bmin[2]) / config.cell_size).ceil() as usize).max(1);
    if width * height > MAX_GRID_CELLS {
        return Err(NavError::limit("heightfield grid exceeds cell limit"));
    }
    let mut hf = Heightfield::new(
        width,
        height,
        bmin,
        bmax,
        config.cell_size,
        config.cell_height,
    );
    let climb_cells = config.walkable_climb_cells();
    rasterize(&mut hf, mesh, config.walkable_slope_cos(), climb_cells);
    let heightfield_spans: usize = hf.spans.iter().map(|c| c.len()).sum();
    filter_low_hanging(&mut hf, climb_cells);
    filter_ledge(&mut hf, config.walkable_height_cells(), climb_cells);
    filter_low_height(&mut hf, config.walkable_height_cells());
    let mut cf = build_compact(&hf, config)?;
    let compact_spans = cf.spans.len();
    if compact_spans == 0 {
        return Err(NavError::empty("no walkable surface survives filtering"));
    }
    build_connections(&mut cf, config);
    let adj = build_adjacency(&cf);
    erode(&mut cf, config, &adj);
    apply_area_marks(&mut cf, marks);
    build_distance_field(&mut cf, &adj);
    let regions = segment(&mut cf, config, &adj)?;
    let mut region_grid = vec![0u16; width * height];
    for span in cf.spans.iter() {
        let cell = span.x + span.z * width;
        if region_grid[cell] == 0 && span.region != 0 {
            region_grid[cell] = span.region;
        }
    }
    let contours = build_contours(&cf, config);
    let contour_count = contours.len();
    let (verts, polys) = build_polys(&contours, &cf, config, mesh);
    if polys.is_empty() {
        return Err(NavError::empty("no polygons survive contour building"));
    }
    if polys.len() > MAX_POLYS {
        return Err(NavError::limit("polygon limit exceeded"));
    }
    Ok(Generated {
        verts,
        polys,
        bmin,
        bmax,
        stats: BuildStats {
            heightfield_spans,
            compact_spans,
            regions,
            contours: contour_count,
        },
        region_grid,
        width,
        height,
        cs: config.cell_size,
        ch: config.cell_height,
    })
}
