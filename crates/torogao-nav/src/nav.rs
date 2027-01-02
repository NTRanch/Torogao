//! Runtime: the built navigation mesh and its queries.
//!
//! Adjacency between polygons is built geometrically in
//! the XZ plane only: two polygons are linked when an edge
//! of one is collinear with and overlaps an edge of the
//! other. Matching ignores Y, because two regions sharing
//! a border sample different heights at the same XZ corner
//! (the diagnosed cause of missing links in the lost
//! build); the portal stored on each link is the overlap
//! segment in the owner's own heights.
//!
//! Queries: nearest-polygon lookup, A* over the polygon
//! graph (shared by the one-shot path and the budget
//! sliced search, so both return the same corridor), the
//! funnel straight path, portal-walking raycast, and
//! move-along-surface.

use crate::generate::{self, AreaMark, BuildStats, Generated};
use crate::{Config, MAX_OFFMESH, MAX_PATH_POLYS, MAX_SEARCH_NODES, Mesh, NavError};
use std::collections::BTreeMap;

/// One polygon of the mesh.
#[derive(Debug, Clone)]
pub struct Poly {
    /// Vertex indices into the mesh vertex list.
    pub verts: Vec<u32>,
    /// Area id.
    pub area: u8,
    /// Source region id (0 for off-mesh pseudo-polygons).
    pub region: u16,
    /// Index into the off-mesh connection list when this
    /// polygon is an off-mesh connection.
    pub offmesh: Option<u32>,
    /// Mean of the polygon's vertices.
    pub centroid: [f32; 3],
}

/// A directed adjacency link between two polygons.
#[derive(Debug, Clone)]
pub struct Link {
    /// The polygon this link leads to.
    pub to: u32,
    /// The shared portal segment endpoints, in the owner
    /// polygon's edge direction (start, end), with the
    /// owner's heights. For off-mesh links both endpoints
    /// are the attachment point.
    pub portal: [[f32; 3]; 2],
    /// Whether the two polygons live in different tiles.
    pub cross_tile: bool,
}

/// An off-mesh connection: a jump, climb, or teleport
/// between two points that polygon adjacency cannot
/// express.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffMeshConn {
    /// Entry point (on or near the mesh).
    pub start: [f32; 3],
    /// Exit point (on or near the mesh).
    pub end: [f32; 3],
    /// How far from each point a polygon may be for the
    /// connection to attach.
    pub radius: f32,
    /// Whether the connection may be traversed end ->
    /// start as well as start -> end.
    pub bidirectional: bool,
    /// Area id of the connection.
    pub area: u8,
}

/// One tile of the runtime partition.
#[derive(Debug, Clone)]
pub struct TileInfo {
    /// Tile index in X.
    pub tx: u32,
    /// Tile index in Z.
    pub tz: u32,
    /// Polygons whose centroid falls in this tile.
    pub polys: Vec<u32>,
}

/// A found path.
#[derive(Debug, Clone)]
pub struct Path {
    /// Straight-path points on the mesh, start to end.
    pub points: Vec<[f32; 3]>,
    /// The polygon corridor the path crosses.
    pub polys: Vec<u32>,
    /// Total length of the straight path.
    pub cost: f32,
}

/// The result of a raycast.
#[derive(Debug, Clone)]
pub struct RaycastHit {
    /// Whether a wall was hit before the end point.
    pub hit: bool,
    /// Fraction along the ray where the hit occurred
    /// (1.0 when the ray reached the end unobstructed).
    pub t: f32,
    /// The hit point, or the end point when unobstructed.
    pub point: [f32; 3],
    /// The XZ normal of the hit edge (Y = 0); zero when
    /// unobstructed.
    pub normal: [f32; 3],
    /// Polygons the ray crossed, in order.
    pub visited: Vec<u32>,
}

/// Status of a sliced search step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlicedStatus {
    /// More expansions are needed.
    Working,
    /// The target was reached.
    Success,
    /// The search space was exhausted or the node cap hit.
    Failed,
}

/// 2D cross product in the XZ plane:
/// `(b - a) x (c - a)`. Positive when `c` lies to the
/// left of the directed line a -> b in the (x, z) plane.
fn cross2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])
}

/// Euclidean distance between two points.
fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// A built navigation mesh.
#[derive(Debug, Clone)]
pub struct NavMesh {
    verts: Vec<[f32; 3]>,
    polys: Vec<Poly>,
    links: Vec<Vec<Link>>,
    offmesh: Vec<OffMeshConn>,
    tiles: Vec<TileInfo>,
    poly_tiles: Vec<(u32, u32)>,
    bmin: [f32; 3],
    bmax: [f32; 3],
    stats: Option<BuildStats>,
    region_grid: Vec<u16>,
    grid_width: usize,
    grid_height: usize,
    cs: f32,
    ch: f32,
}

impl NavMesh {
    /// Builds a mesh with no area marks.
    pub fn build(mesh: &Mesh, config: &Config) -> Result<NavMesh, NavError> {
        NavMesh::build_with_marks(mesh, config, &[])
    }

    /// Builds a mesh, applying area marks to the compact
    /// field before segmentation.
    pub fn build_with_marks(
        mesh: &Mesh,
        config: &Config,
        marks: &[AreaMark],
    ) -> Result<NavMesh, NavError> {
        let generated = generate::generate(mesh, config, marks)?;
        Ok(NavMesh::from_generated(generated, config))
    }

    fn from_generated(generated: Generated, config: &Config) -> NavMesh {
        let Generated {
            verts,
            polys: raw_polys,
            bmin,
            bmax,
            stats,
            region_grid,
            width,
            height,
            cs,
            ch,
        } = generated;
        let mut polys: Vec<Poly> = raw_polys
            .iter()
            .map(|raw| {
                let mut centroid = [0.0f32; 3];
                for &vi in &raw.verts {
                    let v = verts[vi as usize];
                    centroid[0] += v[0];
                    centroid[1] += v[1];
                    centroid[2] += v[2];
                }
                let n = raw.verts.len() as f32;
                centroid = [centroid[0] / n, centroid[1] / n, centroid[2] / n];
                Poly {
                    verts: raw.verts.clone(),
                    area: raw.area,
                    region: raw.region,
                    offmesh: None,
                    centroid,
                }
            })
            .collect();
        let poly_tiles = compute_poly_tiles(&polys, bmin, cs, config.tile_size_cells);
        let links = build_links(&verts, &mut polys, &poly_tiles);
        let tiles = build_tiles(&poly_tiles);
        NavMesh {
            verts,
            polys,
            links,
            offmesh: Vec::new(),
            tiles,
            poly_tiles,
            bmin,
            bmax,
            stats: Some(stats),
            region_grid,
            grid_width: width,
            grid_height: height,
            cs,
            ch,
        }
    }

    /// All polygon vertices.
    pub fn verts(&self) -> &[[f32; 3]] {
        &self.verts
    }

    /// All polygons.
    pub fn polys(&self) -> &[Poly] {
        &self.polys
    }

    /// Adjacency links per polygon.
    pub fn links(&self) -> &[Vec<Link>] {
        &self.links
    }

    /// Off-mesh connections.
    pub fn offmesh(&self) -> &[OffMeshConn] {
        &self.offmesh
    }

    /// The tile partition.
    pub fn tiles(&self) -> &[TileInfo] {
        &self.tiles
    }

    /// World-space bounds of the source field.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.bmin, self.bmax)
    }

    /// Build statistics, when built in this process.
    pub fn stats(&self) -> Option<BuildStats> {
        self.stats
    }

    /// Attaches an off-mesh connection between the
    /// polygons nearest its endpoints.
    pub fn add_off_mesh_connection(&mut self, conn: OffMeshConn) -> Result<(), NavError> {
        if self.offmesh.len() >= MAX_OFFMESH {
            return Err(NavError::limit("off-mesh connection limit exceeded"));
        }
        let reach = conn.radius.max(1.0) + 1.0;
        let extents = [reach, 4.0, reach];
        let (start_poly, _) = self
            .find_nearest_poly(conn.start, extents)
            .ok_or_else(|| NavError::query("off-mesh start has no nearby polygon"))?;
        let (end_poly, _) = self
            .find_nearest_poly(conn.end, extents)
            .ok_or_else(|| NavError::query("off-mesh end has no nearby polygon"))?;
        let conn_index = self.offmesh.len() as u32;
        let start_vert = self.verts.len() as u32;
        self.verts.push(conn.start);
        let end_vert = self.verts.len() as u32;
        self.verts.push(conn.end);
        let pseudo = self.polys.len() as u32;
        let centroid = [
            (conn.start[0] + conn.end[0]) / 2.0,
            (conn.start[1] + conn.end[1]) / 2.0,
            (conn.start[2] + conn.end[2]) / 2.0,
        ];
        self.polys.push(Poly {
            verts: vec![start_vert, end_vert],
            area: conn.area,
            region: 0,
            offmesh: Some(conn_index),
            centroid,
        });
        self.links.push(Vec::new());
        let tile = self.poly_tiles[start_poly as usize];
        self.poly_tiles.push(tile);
        let end_tile = self.poly_tiles[end_poly as usize];
        // start_poly <-> pseudo (attachment at start point)
        self.links[start_poly as usize].push(Link {
            to: pseudo,
            portal: [conn.start, conn.start],
            cross_tile: false,
        });
        self.links[pseudo as usize].push(Link {
            to: start_poly,
            portal: [conn.start, conn.start],
            cross_tile: false,
        });
        // pseudo -> end_poly (attachment at end point)
        self.links[pseudo as usize].push(Link {
            to: end_poly,
            portal: [conn.end, conn.end],
            cross_tile: tile != end_tile,
        });
        if conn.bidirectional {
            self.links[end_poly as usize].push(Link {
                to: pseudo,
                portal: [conn.end, conn.end],
                cross_tile: tile != end_tile,
            });
        }
        self.offmesh.push(conn);
        self.tiles = build_tiles(&self.poly_tiles);
        Ok(())
    }

    /// Finds the polygon nearest to a point within the
    /// given half extents, and the closest point on it.
    pub fn find_nearest_poly(
        &self,
        point: [f32; 3],
        half_extents: [f32; 3],
    ) -> Option<(u32, [f32; 3])> {
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        for (i, poly) in self.polys.iter().enumerate() {
            if poly.offmesh.is_some() {
                continue;
            }
            // Quick reject on the polygon's XZ bounds.
            let (mut min_x, mut max_x, mut min_z, mut max_z) =
                (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for &vi in &poly.verts {
                let v = self.verts[vi as usize];
                min_x = min_x.min(v[0]);
                max_x = max_x.max(v[0]);
                min_z = min_z.min(v[2]);
                max_z = max_z.max(v[2]);
            }
            if point[0] + half_extents[0] < min_x
                || point[0] - half_extents[0] > max_x
                || point[2] + half_extents[2] < min_z
                || point[2] - half_extents[2] > max_z
            {
                continue;
            }
            let closest = self.closest_point_on_poly(i as u32, point);
            let d = dist(point, closest);
            let dxz = dist_xz(point, closest);
            if dxz > half_extents[0].max(half_extents[2]) {
                continue;
            }
            if (closest[1] - point[1]).abs() > half_extents[1] {
                continue;
            }
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, i as u32, closest));
            }
        }
        best.map(|(_, i, closest)| (i, closest))
    }

    /// Whether a point's XZ lies inside a polygon.
    pub fn point_in_poly(&self, poly: u32, x: f32, z: f32) -> bool {
        let p = &self.polys[poly as usize];
        if p.offmesh.is_some() {
            return false;
        }
        let probe = [x, 0.0, z];
        let n = p.verts.len();
        for i in 0..n {
            let a = self.verts[p.verts[i] as usize];
            let b = self.verts[p.verts[(i + 1) % n] as usize];
            if cross2(a, b, probe) < -1e-6 {
                return false;
            }
        }
        true
    }

    /// The mesh height at a point inside a polygon, from
    /// the detail-refined vertex heights (fan barycentric).
    pub fn height_at(&self, poly: u32, x: f32, z: f32) -> Option<f32> {
        let p = &self.polys[poly as usize];
        if p.offmesh.is_some() || p.verts.len() < 3 {
            return None;
        }
        let v0 = self.verts[p.verts[0] as usize];
        for i in 1..p.verts.len() - 1 {
            let a = v0;
            let b = self.verts[p.verts[i] as usize];
            let c = self.verts[p.verts[i + 1] as usize];
            let denom = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
            if denom.abs() < 1e-12 {
                continue;
            }
            let w0 = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / denom;
            let w1 = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -1e-5 && w1 >= -1e-5 && w2 >= -1e-5 {
                return Some(w0 * a[1] + w1 * b[1] + w2 * c[1]);
            }
        }
        None
    }

    /// The closest point on a polygon to a query point
    /// (3D). Inside points project to the surface height;
    /// outside points clamp to the boundary.
    pub fn closest_point_on_poly(&self, poly: u32, point: [f32; 3]) -> [f32; 3] {
        let p = &self.polys[poly as usize];
        if p.offmesh.is_some() {
            let a = self.verts[p.verts[0] as usize];
            let b = self.verts[p.verts[1] as usize];
            return if dist(point, a) <= dist(point, b) {
                a
            } else {
                b
            };
        }
        if self.point_in_poly(poly, point[0], point[2]) {
            if let Some(y) = self.height_at(poly, point[0], point[2]) {
                return [point[0], y, point[2]];
            }
        }
        // Boundary clamp.
        let mut best: Option<(f32, [f32; 3])> = None;
        let n = p.verts.len();
        for i in 0..n {
            let a = self.verts[p.verts[i] as usize];
            let b = self.verts[p.verts[(i + 1) % n] as usize];
            let candidate = closest_on_segment_xz(point, a, b);
            let d = dist(point, candidate);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, candidate));
            }
        }
        best.map(|(_, c)| c).unwrap_or(p.centroid)
    }

    /// Creates a sliced (budget-bounded) A* search between
    /// two world points.
    pub fn sliced_search(&self, start: [f32; 3], end: [f32; 3]) -> Result<SlicedSearch, NavError> {
        let extents = [2.0, 4.0, 2.0];
        let (start_poly, start_point) = self
            .find_nearest_poly(start, extents)
            .ok_or_else(|| NavError::query("start point has no nearby polygon"))?;
        let (end_poly, end_point) = self
            .find_nearest_poly(end, extents)
            .ok_or_else(|| NavError::query("end point has no nearby polygon"))?;
        Ok(SlicedSearch::new(
            self,
            start_poly,
            start_point,
            end_poly,
            end_point,
        ))
    }

    /// Finds a path between two world points.
    pub fn find_path(&self, start: [f32; 3], end: [f32; 3]) -> Result<Path, NavError> {
        let mut search = self.sliced_search(start, end)?;
        match search.step(usize::MAX) {
            SlicedStatus::Success => {}
            SlicedStatus::Failed => {
                return Err(if search.hit_node_cap() {
                    NavError::limit("path search exceeded the expansion cap")
                } else {
                    NavError::query("no path between the two points")
                });
            }
            SlicedStatus::Working => {
                return Err(NavError::limit("path search did not terminate"));
            }
        }
        let corridor = search.corridor().to_vec();
        let points = self.straight_path(&corridor, search.start_point(), search.end_point());
        let mut cost = 0.0f32;
        for pair in points.windows(2) {
            cost += dist(pair[0], pair[1]);
        }
        Ok(Path {
            points,
            polys: corridor,
            cost,
        })
    }

    /// Runs the funnel over a corridor, producing the
    /// straight path points between the (snapped) start
    /// and end points.
    pub fn straight_path(&self, corridor: &[u32], start: [f32; 3], end: [f32; 3]) -> Vec<[f32; 3]> {
        if corridor.is_empty() {
            return Vec::new();
        }
        // Portal sequence: (left, right) per crossing.
        // Off-mesh transitions split the sequence: the
        // attachment points are hard waypoints, flushed
        // through the funnel as segment ends, so the
        // straight path enters and leaves a connection at
        // its exact endpoints even when the whole route is
        // collinear (a plain funnel would collapse them).
        let mut result: Vec<[f32; 3]> = Vec::new();
        let mut portals: Vec<([f32; 3], [f32; 3])> = Vec::with_capacity(corridor.len() + 1);
        portals.push((start, start));
        for pair in corridor.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let off_mesh = self.polys[from as usize].offmesh.is_some()
                || self.polys[to as usize].offmesh.is_some();
            match self.best_link(from, to) {
                Some(link) if off_mesh => {
                    let waypoint = link.portal[0];
                    portals.push((waypoint, waypoint));
                    for point in string_pull(&portals) {
                        if result
                            .last()
                            .map(|last| dist(*last, point) >= 1e-6)
                            .unwrap_or(true)
                        {
                            result.push(point);
                        }
                    }
                    portals.clear();
                    portals.push((waypoint, waypoint));
                }
                Some(link) => {
                    // Owner winding is CCW in XZ: the edge
                    // end is the left point, the start is
                    // the right point.
                    portals.push((link.portal[1], link.portal[0]));
                }
                None => {
                    // Should not happen for a searched
                    // corridor; fall back to centroids.
                    let mid = self.polys[to as usize].centroid;
                    portals.push((mid, mid));
                }
            }
        }
        portals.push((end, end));
        for point in string_pull(&portals) {
            if result
                .last()
                .map(|last| dist(*last, point) >= 1e-6)
                .unwrap_or(true)
            {
                result.push(point);
            }
        }
        result
    }

    /// The best (longest-portal) link from one polygon to
    /// another, when one exists.
    fn best_link(&self, from: u32, to: u32) -> Option<&Link> {
        self.links[from as usize]
            .iter()
            .filter(|link| link.to == to)
            .max_by(|a, b| {
                let la = dist(a.portal[0], a.portal[1]);
                let lb = dist(b.portal[0], b.portal[1]);
                la.total_cmp(&lb)
            })
    }

    /// Casts a ray across the mesh from start to end,
    /// walking portals polygon by polygon. The start
    /// point may sit outside its nearest polygon (the
    /// nearest-poly search accepts points within the
    /// extents): then the ray must cross that polygon
    /// in an entry/exit pair, and with fewer than two
    /// crossings the ray never reaches the mesh and
    /// reports no hit.
    pub fn raycast(&self, start: [f32; 3], end: [f32; 3]) -> Result<RaycastHit, NavError> {
        let extents = [2.0, 4.0, 2.0];
        let (start_poly, _) = self
            .find_nearest_poly(start, extents)
            .ok_or_else(|| NavError::query("raycast start has no nearby polygon"))?;
        let mut visited = vec![start_poly];
        let mut current = start_poly;
        let mut entry: Option<([f32; 3], [f32; 3])> = None;
        let mut t_cur = 0.0f32;
        let mut start_outside = !self.point_in_poly(start_poly, start[0], start[2]);
        for _ in 0..MAX_PATH_POLYS {
            if self.point_in_poly(current, end[0], end[2])
                || self
                    .find_nearest_poly(end, extents)
                    .is_some_and(|(p, _)| p == current)
            {
                return Ok(RaycastHit {
                    hit: false,
                    t: 1.0,
                    point: end,
                    normal: [0.0; 3],
                    visited,
                });
            }
            // Find the exit edge of the current polygon.
            let poly = &self.polys[current as usize];
            let n = poly.verts.len();
            let mut crossings: Vec<(f32, usize)> = Vec::new();
            for i in 0..n {
                let a = self.verts[poly.verts[i] as usize];
                let b = self.verts[poly.verts[(i + 1) % n] as usize];
                if let Some((ea, eb)) = entry {
                    if segments_match_xz(a, b, ea, eb) {
                        continue;
                    }
                }
                if let Some(t) = ray_segment_t(start, end, a, b) {
                    if t > t_cur + 1e-9 && t <= 1.0 {
                        crossings.push((t, i));
                    }
                }
            }
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
            let exit = if start_outside {
                start_outside = false;
                // The first crossing is the entry; the
                // exit is the next crossing at a distinct
                // parameter (a vertex graze can report
                // one crossing on two edges).
                let mut first_t: Option<f32> = None;
                let mut second: Option<(f32, usize)> = None;
                for &(t, i) in &crossings {
                    match first_t {
                        None => first_t = Some(t),
                        Some(prev) if (t - prev).abs() > 1e-9 && second.is_none() => {
                            second = Some((t, i));
                        }
                        _ => {}
                    }
                }
                match second {
                    Some(exit) => Some(exit),
                    None => {
                        // The ray never reaches the mesh.
                        return Ok(RaycastHit {
                            hit: false,
                            t: 1.0,
                            point: end,
                            normal: [0.0; 3],
                            visited,
                        });
                    }
                }
            } else {
                crossings.first().copied()
            };
            let Some((t, edge_index)) = exit else {
                // Nowhere to go: report a hit at the
                // current position.
                let point = lerp3(start, end, t_cur);
                return Ok(RaycastHit {
                    hit: true,
                    t: t_cur,
                    point,
                    normal: [0.0; 3],
                    visited,
                });
            };
            let a = self.verts[poly.verts[edge_index] as usize];
            let b = self.verts[poly.verts[(edge_index + 1) % n] as usize];
            match self.best_link(current, neighbour_of(self, current, a, b)) {
                Some(link) if link.to != current => {
                    let next = link.to;
                    entry = Some((a, b));
                    t_cur = t;
                    current = next;
                    visited.push(current);
                }
                _ => {
                    // Wall: the exit edge has no link.
                    let point = lerp3(start, end, t);
                    let edge = [b[0] - a[0], 0.0, b[2] - a[2]];
                    let mut normal = [edge[2], 0.0, -edge[0]];
                    let len = (normal[0] * normal[0] + normal[2] * normal[2]).sqrt();
                    if len > 0.0 {
                        normal = [normal[0] / len, 0.0, normal[2] / len];
                    }
                    // The normal of a CCW polygon's edge
                    // (a -> b) rotated -90 degrees in XZ
                    // points outward; flip it against the
                    // ray so it faces the shooter.
                    let ray = [end[0] - start[0], 0.0, end[2] - start[2]];
                    if normal[0] * ray[0] + normal[2] * ray[2] > 0.0 {
                        normal = [-normal[0], 0.0, -normal[2]];
                    }
                    return Ok(RaycastHit {
                        hit: true,
                        t,
                        point,
                        normal,
                        visited,
                    });
                }
            }
        }
        Err(NavError::limit("raycast exceeded the polygon cap"))
    }

    /// Moves a point across the surface toward a target,
    /// Detour-style: cross linked edges while possible,
    /// clamp at the first unlinked edge. Returns the
    /// resting point and the visited polygons.
    pub fn move_along_surface(
        &self,
        start: [f32; 3],
        target: [f32; 3],
    ) -> Result<([f32; 3], Vec<u32>), NavError> {
        let extents = [2.0, 4.0, 2.0];
        let (start_poly, start_point) = self
            .find_nearest_poly(start, extents)
            .ok_or_else(|| NavError::query("move start has no nearby polygon"))?;
        let mut current = start_poly;
        let mut pos = start_point;
        let mut visited = vec![current];
        for _ in 0..MAX_PATH_POLYS {
            if self.point_in_poly(current, target[0], target[2]) {
                let y = self
                    .height_at(current, target[0], target[2])
                    .unwrap_or(pos[1]);
                return Ok(([target[0], y, target[2]], visited));
            }
            // Exit edge of the segment pos -> target.
            let poly = &self.polys[current as usize];
            let n = poly.verts.len();
            let mut exit: Option<(f32, usize, [f32; 3])> = None;
            for i in 0..n {
                let a = self.verts[poly.verts[i] as usize];
                let b = self.verts[poly.verts[(i + 1) % n] as usize];
                if let Some(t) = segment_segment_t(pos, target, a, b) {
                    if t > 1e-9 && t < 1.0 && exit.is_none_or(|(et, _, _)| t < et) {
                        exit = Some((t, i, lerp3(pos, target, t)));
                    }
                }
            }
            let Some((_, edge_index, crossing)) = exit else {
                // Target outside but no exit edge found
                // (numeric): clamp to the polygon.
                let clamped = self.closest_point_on_poly(current, target);
                return Ok((clamped, visited));
            };
            let a = self.verts[poly.verts[edge_index] as usize];
            let b = self.verts[poly.verts[(edge_index + 1) % n] as usize];
            let neighbour = neighbour_of(self, current, a, b);
            if neighbour != current && self.best_link(current, neighbour).is_some() {
                pos = crossing;
                current = neighbour;
                visited.push(current);
            } else {
                let clamped = self.closest_point_on_poly(current, target);
                return Ok((clamped, visited));
            }
        }
        Err(NavError::limit("move exceeded the polygon cap"))
    }

    /// Deterministic serialisation. Two builds of the
    /// same mesh and config produce identical bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"TGNAV001");
        let put_u32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        let put_f32 = |out: &mut Vec<u8>, v: f32| out.extend_from_slice(&v.to_le_bytes());
        let put_point = |out: &mut Vec<u8>, p: [f32; 3]| {
            for axis in p {
                put_f32(out, axis);
            }
        };
        put_point(&mut out, self.bmin);
        put_point(&mut out, self.bmax);
        put_u32(&mut out, self.verts.len() as u32);
        for vert in &self.verts {
            put_point(&mut out, *vert);
        }
        put_u32(&mut out, self.polys.len() as u32);
        for poly in &self.polys {
            put_u32(&mut out, poly.verts.len() as u32);
            out.push(poly.area);
            out.extend_from_slice(&poly.region.to_le_bytes());
            match poly.offmesh {
                Some(index) => {
                    out.push(1);
                    put_u32(&mut out, index);
                }
                None => out.push(0),
            }
            for &vi in &poly.verts {
                put_u32(&mut out, vi);
            }
        }
        for links in &self.links {
            put_u32(&mut out, links.len() as u32);
            for link in links {
                put_u32(&mut out, link.to);
                put_point(&mut out, link.portal[0]);
                put_point(&mut out, link.portal[1]);
                out.push(link.cross_tile as u8);
            }
        }
        put_u32(&mut out, self.offmesh.len() as u32);
        for conn in &self.offmesh {
            put_point(&mut out, conn.start);
            put_point(&mut out, conn.end);
            put_f32(&mut out, conn.radius);
            out.push(conn.bidirectional as u8);
            out.push(conn.area);
        }
        out
    }

    /// A deterministic text summary of the mesh.
    pub fn dump(&self) -> String {
        let link_count: usize = self.links.iter().map(|l| l.len()).sum();
        let region_count = self
            .polys
            .iter()
            .map(|p| p.region)
            .filter(|&r| r != 0)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let mut out = String::new();
        out.push_str("torogao-nav/1\n");
        out.push_str(&format!("verts {}\n", self.verts.len()));
        out.push_str(&format!("polys {}\n", self.polys.len()));
        out.push_str(&format!("links {}\n", link_count));
        out.push_str(&format!("offmesh {}\n", self.offmesh.len()));
        out.push_str(&format!("regions {region_count}\n"));
        out.push_str(&format!("tiles {}\n", self.tiles.len()));
        out.push_str(&format!(
            "bounds ({:.3},{:.3},{:.3})..({:.3},{:.3},{:.3})\n",
            self.bmin[0], self.bmin[1], self.bmin[2], self.bmax[0], self.bmax[1], self.bmax[2]
        ));
        if let Some(stats) = self.stats {
            out.push_str(&format!(
                "heightfield_spans {}\ncompact_spans {}\ncontours {}\n",
                stats.heightfield_spans, stats.compact_spans, stats.contours
            ));
        }
        out
    }

    /// A stage-by-stage probe report (the diagnostic
    /// subcommand's output): build statistics plus an
    /// ASCII region map of the compact field.
    pub fn probe_report(&self) -> String {
        let mut out = self.dump();
        if let Some(stats) = self.stats {
            out.push_str(&format!("probe regions {}\n", stats.regions));
        }
        if self.grid_width > 0 {
            out.push_str("region map (one char per cell, '.' = none):\n");
            let digits = "0123456789abcdefghijklmnopqrstuvwxyz";
            for z in 0..self.grid_height {
                let mut line = String::with_capacity(self.grid_width);
                for x in 0..self.grid_width {
                    let region = self.region_grid[x + z * self.grid_width];
                    if region == 0 {
                        line.push('.');
                    } else {
                        let idx = (region as usize - 1) % digits.len();
                        line.push(digits.as_bytes()[idx] as char);
                    }
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
        let _ = (self.cs, self.ch);
        out
    }
}

/// XZ-only distance.
fn dist_xz(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
}

/// Linear interpolation between two points.
fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Whether two segments are the same segment in XZ
/// (either direction), within tolerance.
fn segments_match_xz(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> bool {
    let close = |p: [f32; 3], q: [f32; 3]| dist_xz(p, q) < 1e-4;
    (close(a, c) && close(b, d)) || (close(a, d) && close(b, c))
}

/// The closest point on segment (a, b) to a point, in XZ;
/// Y interpolates along the segment.
fn closest_on_segment_xz(point: [f32; 3], a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let ab = [b[0] - a[0], b[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 > 0.0 {
        (((point[0] - a[0]) * ab[0] + (point[2] - a[2]) * ab[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    lerp3(a, b, t)
}

/// Intersection parameter t along the ray start -> end
/// where it crosses the segment (a, b), in XZ.
fn ray_segment_t(start: [f32; 3], end: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    segment_segment_t(start, end, a, b)
}

/// Intersection parameter t along segment p -> q where it
/// crosses segment (a, b), in XZ.
fn segment_segment_t(p: [f32; 3], q: [f32; 3], a: [f32; 3], b: [f32; 3]) -> Option<f32> {
    let d = [q[0] - p[0], q[2] - p[2]];
    let e = [b[0] - a[0], b[2] - a[2]];
    let denom = d[0] * e[1] - d[1] * e[0];
    if denom.abs() < 1e-12 {
        return None;
    }
    let s = [a[0] - p[0], a[2] - p[2]];
    let t = (s[0] * e[1] - s[1] * e[0]) / denom;
    let u = (s[0] * d[1] - s[1] * d[0]) / denom;
    if (0.0..=1.0).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
        Some(t)
    } else {
        None
    }
}

/// Finds the polygon on the other side of an edge of
/// `poly`: the polygon (other than `poly`) that has a
/// link from `poly` whose portal lies on the edge (a, b).
/// Returns `poly` itself when no neighbour matches.
fn neighbour_of(mesh: &NavMesh, poly: u32, a: [f32; 3], b: [f32; 3]) -> u32 {
    let mut best: Option<u32> = None;
    for link in &mesh.links[poly as usize] {
        let mid = lerp3(link.portal[0], link.portal[1], 0.5);
        // The portal midpoint must lie on the edge (a, b).
        let closest = closest_on_segment_xz(mid, a, b);
        if dist_xz(mid, closest) < 1e-3 {
            best = Some(link.to);
            break;
        }
    }
    best.unwrap_or(poly)
}

/// Tile index per polygon, from centroids.
fn compute_poly_tiles(
    polys: &[Poly],
    bmin: [f32; 3],
    cs: f32,
    tile_size_cells: u32,
) -> Vec<(u32, u32)> {
    polys
        .iter()
        .map(|poly| {
            if tile_size_cells == 0 || cs <= 0.0 {
                (0, 0)
            } else {
                let tile_world = tile_size_cells as f32 * cs;
                let tx = (((poly.centroid[0] - bmin[0]) / tile_world).floor() as i32).max(0) as u32;
                let tz = (((poly.centroid[2] - bmin[2]) / tile_world).floor() as i32).max(0) as u32;
                (tx, tz)
            }
        })
        .collect()
}

/// Groups polygon indices into the tile partition.
fn build_tiles(poly_tiles: &[(u32, u32)]) -> Vec<TileInfo> {
    let mut map: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for (i, &(tx, tz)) in poly_tiles.iter().enumerate() {
        map.entry((tx, tz)).or_default().push(i as u32);
    }
    map.into_iter()
        .map(|((tx, tz), polys)| TileInfo { tx, tz, polys })
        .collect()
}

/// Builds adjacency links by XZ edge overlap (see the
/// module documentation for why Y is ignored).
fn build_links(
    verts: &[[f32; 3]],
    polys: &mut [Poly],
    poly_tiles: &[(u32, u32)],
) -> Vec<Vec<Link>> {
    // Edge records: (poly, a, b) in world points.
    struct EdgeRec {
        poly: u32,
        a: [f32; 3],
        b: [f32; 3],
        bucket: (i32, i32),
    }
    let mut edges: Vec<EdgeRec> = Vec::new();
    for (i, poly) in polys.iter().enumerate() {
        let n = poly.verts.len();
        if poly.offmesh.is_some() || n < 3 {
            continue;
        }
        for k in 0..n {
            let a = verts[poly.verts[k] as usize];
            let b = verts[poly.verts[(k + 1) % n] as usize];
            let mid = lerp3(a, b, 0.5);
            edges.push(EdgeRec {
                poly: i as u32,
                a,
                b,
                bucket: ((mid[0] / 2.0).floor() as i32, (mid[2] / 2.0).floor() as i32),
            });
        }
    }
    let mut buckets: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
    for (i, edge) in edges.iter().enumerate() {
        buckets.entry(edge.bucket).or_default().push(i);
    }
    let mut links: Vec<Vec<Link>> = vec![Vec::new(); polys.len()];
    let mut seen: Vec<(u32, u32, i64, i64)> = Vec::new(); // (from, to, portal key)
    for edge in &edges {
        for bx in edge.bucket.0 - 1..=edge.bucket.0 + 1 {
            for bz in edge.bucket.1 - 1..=edge.bucket.1 + 1 {
                let Some(candidates) = buckets.get(&(bx, bz)) else {
                    continue;
                };
                for &ci in candidates {
                    let other = &edges[ci];
                    if other.poly <= edge.poly {
                        continue;
                    }
                    // Collinearity in XZ: both endpoints of
                    // `other` within tolerance of edge's line.
                    let dir = [edge.b[0] - edge.a[0], edge.b[2] - edge.a[2]];
                    let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
                    if len < 1e-9 {
                        continue;
                    }
                    let unit = [dir[0] / len, dir[1] / len];
                    let off = |p: [f32; 3]| {
                        ((p[0] - edge.a[0]) * unit[1] - (p[2] - edge.a[2]) * unit[0]).abs()
                    };
                    if off(other.a) > 0.01 || off(other.b) > 0.01 {
                        continue;
                    }
                    // Overlap interval in edge parameters.
                    let param = |p: [f32; 3]| {
                        ((p[0] - edge.a[0]) * dir[0] + (p[2] - edge.a[2]) * dir[1]) / (len * len)
                    };
                    let (t0, t1) = (param(other.a), param(other.b));
                    let lo = t0.min(t1).max(0.0);
                    let hi = t0.max(t1).min(1.0);
                    if (hi - lo) * len < 0.01 {
                        continue;
                    }
                    let portal_fwd = [lerp3(edge.a, edge.b, lo), lerp3(edge.a, edge.b, hi)];
                    // Portal on the other edge: project the
                    // same world XZ points onto it.
                    let odir = [other.b[0] - other.a[0], other.b[2] - other.a[2]];
                    let olen = (odir[0] * odir[0] + odir[1] * odir[1]).sqrt();
                    if olen < 1e-9 {
                        continue;
                    }
                    let oparam = |p: [f32; 3]| {
                        ((p[0] - other.a[0]) * odir[0] + (p[2] - other.a[2]) * odir[1])
                            / (olen * olen)
                    };
                    let (s0, s1) = (
                        oparam(portal_fwd[0]).clamp(0.0, 1.0),
                        oparam(portal_fwd[1]).clamp(0.0, 1.0),
                    );
                    let portal_rev = [lerp3(other.a, other.b, s0), lerp3(other.a, other.b, s1)];
                    let (from, to) = (edge.poly, other.poly);
                    let key = (
                        (portal_fwd[0][0] as f64 * 100.0).round() as i64,
                        (portal_fwd[0][2] as f64 * 100.0).round() as i64,
                    );
                    let dedupe = (from, to, key.0, key.1);
                    if seen.contains(&dedupe) {
                        continue;
                    }
                    seen.push(dedupe);
                    links[from as usize].push(Link {
                        to,
                        portal: portal_fwd,
                        cross_tile: poly_tiles[from as usize] != poly_tiles[to as usize],
                    });
                    links[to as usize].push(Link {
                        to: from,
                        portal: portal_rev,
                        cross_tile: poly_tiles[from as usize] != poly_tiles[to as usize],
                    });
                }
            }
        }
    }
    if links.len() < polys.len() {
        links.resize_with(polys.len(), Vec::new);
    }
    links
}

/// The funnel (string-pulling) algorithm over a portal
/// sequence. Portals are (left, right) pairs; the first
/// and last are points (start and end).
fn string_pull(portals: &[([f32; 3], [f32; 3])]) -> Vec<[f32; 3]> {
    if portals.is_empty() {
        return Vec::new();
    }
    let mut points: Vec<[f32; 3]> = Vec::new();
    let start = portals[0].0;
    points.push(start);
    let mut apex = start;
    let mut left = start;
    let mut right = start;
    let mut apex_index = 0usize;
    let mut left_index = 0usize;
    let mut right_index = 0usize;
    let mut i = apex_index + 1;
    let same = |a: [f32; 3], b: [f32; 3]| dist(a, b) < 1e-6;
    while i < portals.len() {
        let (pl, pr) = portals[i];
        let mut restarted = false;
        // Tighten the right boundary.
        if !same(pr, right) && !same(pr, left) {
            if cross2(apex, right, pr) >= 0.0 && cross2(apex, left, pr) <= 0.0 {
                right = pr;
                right_index = i;
            } else if cross2(apex, left, pr) > 0.0 {
                // The right point crossed the left
                // boundary: the left point becomes the apex.
                points.push(left);
                apex = left;
                apex_index = left_index;
                left = apex;
                right = apex;
                left_index = apex_index;
                right_index = apex_index;
                i = apex_index + 1;
                restarted = true;
            }
        }
        if restarted {
            continue;
        }
        // Tighten the left boundary.
        if !same(pl, left) && !same(pl, right) {
            if cross2(apex, left, pl) <= 0.0 && cross2(apex, right, pl) >= 0.0 {
                left = pl;
                left_index = i;
            } else if cross2(apex, right, pl) < 0.0 {
                // The left point crossed the right
                // boundary: the right point becomes the
                // apex.
                points.push(right);
                apex = right;
                apex_index = right_index;
                left = apex;
                right = apex;
                left_index = apex_index;
                right_index = apex_index;
                i = apex_index + 1;
                continue;
            }
        }
        i += 1;
    }
    let end = portals[portals.len() - 1].0;
    if points.last() != Some(&end) {
        points.push(end);
    }
    points
}

/// A budget-bounded A* search over the polygon graph.
/// The one-shot path query runs the same state machine
/// with an unbounded budget, so sliced and whole searches
/// return identical corridors.
pub struct SlicedSearch {
    neighbours: Vec<Vec<(u32, f32)>>,
    centroids: Vec<[f32; 3]>,
    came_from: Vec<i32>,
    g_score: Vec<f32>,
    closed: Vec<bool>,
    open: std::collections::BinaryHeap<std::cmp::Reverse<HeapEntry>>,
    corridor: Vec<u32>,
    start_poly: u32,
    target: u32,
    target_point: [f32; 3],
    start_point: [f32; 3],
    end_point: [f32; 3],
    status: SlicedStatus,
    expansions: usize,
    hit_cap: bool,
}

#[derive(PartialEq)]
struct HeapEntry {
    f: f32,
    node: u32,
}

impl Eq for HeapEntry {}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.f.total_cmp(&other.f).then(self.node.cmp(&other.node))
    }
}

impl SlicedSearch {
    fn new(
        mesh: &NavMesh,
        start_poly: u32,
        start_point: [f32; 3],
        end_poly: u32,
        end_point: [f32; 3],
    ) -> SlicedSearch {
        let n = mesh.polys.len();
        // Precompute traversal costs through portal
        // midpoints.
        let mut neighbours: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
        for (i, links) in mesh.links.iter().enumerate() {
            let from = mesh.polys[i].centroid;
            for link in links {
                let mid = lerp3(link.portal[0], link.portal[1], 0.5);
                let to = mesh.polys[link.to as usize].centroid;
                let cost = dist(from, mid) + dist(mid, to);
                neighbours[i].push((link.to, cost));
            }
            neighbours[i].sort_by_key(|&(to, _)| to);
        }
        let mut g_score = vec![f32::INFINITY; n];
        let came_from = vec![-1i32; n];
        let mut open = std::collections::BinaryHeap::new();
        g_score[start_poly as usize] = 0.0;
        let h = dist(mesh.polys[start_poly as usize].centroid, end_point);
        open.push(std::cmp::Reverse(HeapEntry {
            f: h,
            node: start_poly,
        }));
        let centroids: Vec<[f32; 3]> = mesh.polys.iter().map(|p| p.centroid).collect();
        SlicedSearch {
            neighbours,
            centroids,
            came_from,
            g_score,
            closed: vec![false; n],
            open,
            corridor: if start_poly == end_poly {
                vec![start_poly]
            } else {
                Vec::new()
            },
            start_poly,
            target: end_poly,
            target_point: end_point,
            start_point,
            end_point,
            status: if start_poly == end_poly {
                SlicedStatus::Success
            } else {
                SlicedStatus::Working
            },
            expansions: 0,
            hit_cap: false,
        }
    }

    /// Expands at most `budget` nodes. Returns the status
    /// after this step.
    pub fn step(&mut self, budget: usize) -> SlicedStatus {
        if self.status != SlicedStatus::Working {
            return self.status;
        }
        let mut spent = 0usize;
        while spent < budget {
            let Some(std::cmp::Reverse(entry)) = self.open.pop() else {
                self.status = SlicedStatus::Failed;
                return self.status;
            };
            let node = entry.node as usize;
            if self.closed[node] {
                continue;
            }
            // Stale heap entry check: if a better g was
            // recorded after this entry was pushed, the f
            // no longer matches; skip when a cheaper entry
            // for the same node must exist. We approximate
            // by comparing against the recorded g + h.
            self.closed[node] = true;
            self.expansions += 1;
            spent += 1;
            if self.expansions > MAX_SEARCH_NODES {
                self.hit_cap = true;
                self.status = SlicedStatus::Failed;
                return self.status;
            }
            if entry.node == self.target {
                self.finish_corridor();
                self.status = SlicedStatus::Success;
                return self.status;
            }
            let g = self.g_score[node];
            for &(to, cost) in &self.neighbours[node] {
                let next_g = g + cost;
                if next_g < self.g_score[to as usize] - 1e-9 {
                    self.g_score[to as usize] = next_g;
                    self.came_from[to as usize] = node as i32;
                    let h = dist(self.centroids[to as usize], self.target_point);
                    self.open.push(std::cmp::Reverse(HeapEntry {
                        f: next_g + h,
                        node: to,
                    }));
                }
            }
        }
        self.status
    }

    /// Reconstructs the corridor from the parent table
    /// once the target has been reached.
    fn finish_corridor(&mut self) {
        let mut corridor = vec![self.target];
        let mut current = self.target;
        while current != self.start_poly {
            let parent = self.came_from[current as usize];
            if parent < 0 {
                break;
            }
            current = parent as u32;
            corridor.push(current);
        }
        corridor.reverse();
        self.corridor = corridor;
    }

    /// Whether the search failed by hitting the node cap
    /// (as opposed to exhausting the graph).
    pub fn hit_node_cap(&self) -> bool {
        self.hit_cap
    }

    /// The corridor, once the search has succeeded.
    pub fn corridor(&self) -> &[u32] {
        &self.corridor
    }

    /// The snapped start point.
    pub fn start_point(&self) -> [f32; 3] {
        self.start_point
    }

    /// The snapped end point.
    pub fn end_point(&self) -> [f32; 3] {
        self.end_point
    }
}
