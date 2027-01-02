//! `tiles-core` — 3D Tiles traversal core (BLOSM-READ §6.2–6.4):
//! the ECEF area frame, bounding-volume overlap tests, the LOD
//! traversal rule, and column-major transform accumulation.
//!
//! There is no geometric stitching in this mechanism (§6.1): the
//! core decides *which* tiles to fetch; placement lives in
//! [`crate::tiles_place`]. Fetching itself is adapter surface — the
//! traversal consumes an abstract tileset tree and returns the
//! fetch set, so it is a pure function, testable end to end.
//!
//! The box/box test of record is **provably incomplete** (§6.3):
//! [`bbox_intersects_bbox_parity`] reproduces it, and
//! [`bbox_intersects_bbox_sat`] is the correct separating-axis
//! test, kept as the named better-than-parity allowance (§7.3 G-4).

use crate::math::{Mat4, V3};

/// WGS84 equatorial radius, metres (§6.2: a = b).
pub const WGS84_A: f64 = 6_378_137.0;
/// WGS84 polar radius, metres (§6.2: c) — the literal is the
/// value of record, at full stated precision.
#[allow(clippy::excessive_precision)]
pub const WGS84_C: f64 = 6_356_752.3142451793;

/// Geodetic → ECEF (§6.2).
pub fn ecef(lat_deg: f64, lon_deg: f64, height: f64) -> V3 {
    let lat = lat_deg.to_radians();
    let lon = lon_deg.to_radians();
    let e2 = 1.0 - (WGS84_C * WGS84_C) / (WGS84_A * WGS84_A);
    let n = WGS84_A / (1.0 - e2 * lat.sin() * lat.sin()).sqrt();
    V3::new(
        (n + height) * lat.cos() * lon.cos(),
        (n + height) * lat.cos() * lon.sin(),
        (n * (1.0 - e2) + height) * lat.sin(),
    )
}

/// Geocentric latitude (radians) for a geodetic latitude — the
/// re-base rotation of §6.5 is stated in geocentric latitude.
pub fn geocentric_lat(lat_deg: f64) -> f64 {
    let lat = lat_deg.to_radians();
    ((WGS84_C * WGS84_C) / (WGS84_A * WGS84_A) * lat.tan()).atan()
}

/// An oriented box: centre, unit axes, half extents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Obb {
    pub centre: V3,
    pub axes: [V3; 3],
    pub half: [f64; 3],
}

impl Obb {
    pub fn corners(&self) -> [V3; 8] {
        let mut out = [V3::ZERO; 8];
        for (i, corner) in out.iter_mut().enumerate() {
            let mut p = self.centre;
            for axis in 0..3 {
                let sign = if (i >> axis) & 1 == 1 { 1.0 } else { -1.0 };
                p = p.add(self.axes[axis].scale(sign * self.half[axis]));
            }
            *corner = p;
        }
        out
    }

    /// The 12 edges as corner-index pairs.
    pub fn edges() -> [(usize, usize); 12] {
        [
            (0, 1),
            (0, 2),
            (0, 4),
            (1, 3),
            (1, 5),
            (2, 3),
            (2, 6),
            (3, 7),
            (4, 5),
            (4, 6),
            (5, 7),
            (6, 7),
        ]
    }

    /// Is a point inside (boundary counts)?
    pub fn contains_point(&self, point: V3) -> bool {
        let d = point.sub(self.centre);
        (0..3).all(|axis| d.dot(self.axes[axis]).abs() <= self.half[axis] + 1e-9)
    }

    pub fn bounding_radius(&self) -> f64 {
        (self.half[0] * self.half[0] + self.half[1] * self.half[1] + self.half[2] * self.half[2])
            .sqrt()
    }

    /// Express a world point in this box's local frame.
    #[allow(clippy::wrong_self_convention)]
    fn to_local(&self, point: V3) -> V3 {
        let d = point.sub(self.centre);
        V3::new(
            d.dot(self.axes[0]),
            d.dot(self.axes[1]),
            d.dot(self.axes[2]),
        )
    }
}

/// Does segment `a -> b` cross box `obb` (touching counts)? Slab
/// test in the box's local frame.
fn segment_crosses_box(a: V3, b: V3, obb: &Obb) -> bool {
    let la = obb.to_local(a);
    let lb = obb.to_local(b);
    let origin = [la.x, la.y, la.z];
    let direction = [lb.x - la.x, lb.y - la.y, lb.z - la.z];
    let half = obb.half;
    let mut t_min = 0.0f64;
    let mut t_max = 1.0f64;
    for axis in 0..3 {
        if direction[axis].abs() < 1e-12 {
            if origin[axis] < -half[axis] || origin[axis] > half[axis] {
                return false;
            }
        } else {
            let mut t1 = (-half[axis] - origin[axis]) / direction[axis];
            let mut t2 = (half[axis] - origin[axis]) / direction[axis];
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return false;
            }
        }
    }
    true
}

/// The box/box overlap test **of record** (§6.3), reproduced for
/// parity: quick reject by bounding-sphere distance, then vertex
/// containment in either direction, plus edge/face crossing tests,
/// run in both frames. It is **not** a complete separating-axis
/// test: boxes interpenetrating edge-to-edge with no vertex inside
/// and no edge crossing a face are reported disjoint (G-4).
pub fn bbox_intersects_bbox_parity(a: &Obb, b: &Obb) -> bool {
    let centre_distance = a.centre.sub(b.centre).length();
    if centre_distance > a.bounding_radius() + b.bounding_radius() {
        return false;
    }
    let a_corners = a.corners();
    let b_corners = b.corners();
    if a_corners.iter().any(|&p| b.contains_point(p)) {
        return true;
    }
    if b_corners.iter().any(|&p| a.contains_point(p)) {
        return true;
    }
    for (i, j) in Obb::edges() {
        if segment_crosses_box(a_corners[i], a_corners[j], b) {
            return true;
        }
        if segment_crosses_box(b_corners[i], b_corners[j], a) {
            return true;
        }
    }
    false
}

/// The correct box/box test: full separating-axis (15 axes). This
/// is the named better-than-parity fix (§7.3 G-4) — used only where
/// a caller explicitly chooses it; parity callers keep the test of
/// record.
pub fn bbox_intersects_bbox_sat(a: &Obb, b: &Obb) -> bool {
    let d = b.centre.sub(a.centre);
    let mut axes: Vec<V3> = Vec::with_capacity(15);
    axes.extend_from_slice(&a.axes);
    axes.extend_from_slice(&b.axes);
    for axis_a in &a.axes {
        for axis_b in &b.axes {
            let cross = axis_a.cross(*axis_b);
            if cross.length() > 1e-9 {
                axes.push(cross);
            }
        }
    }
    for axis in axes {
        let axis = axis.scale(1.0 / axis.length());
        let dist = d.dot(axis).abs();
        let ra: f64 = (0..3).map(|i| a.half[i] * a.axes[i].dot(axis).abs()).sum();
        let rb: f64 = (0..3).map(|i| b.half[i] * b.axes[i].dot(axis).abs()).sum();
        if dist > ra + rb + 1e-9 {
            return false;
        }
    }
    true
}

/// Arvo's box–sphere test against a box (§6.3), in the box's frame.
pub fn sphere_intersects_box(sphere_centre: V3, radius: f64, obb: &Obb) -> bool {
    let local = obb.to_local(sphere_centre);
    let coords = [local.x, local.y, local.z];
    let mut dist2 = 0.0;
    for axis in 0..3 {
        if coords[axis] < -obb.half[axis] {
            let d = coords[axis] + obb.half[axis];
            dist2 += d * d;
        } else if coords[axis] > obb.half[axis] {
            let d = coords[axis] - obb.half[axis];
            dist2 += d * d;
        }
    }
    dist2 <= radius * radius
}

/// A tileset bounding volume (§6.3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BoundingVolume {
    Box(Obb),
    Sphere {
        centre: V3,
        radius: f64,
    },
    /// `(west, south, east, north, min_height, max_height)` in
    /// degrees/metres. The test is **2D only**: heights are ignored
    /// entirely (§6.3).
    Region {
        west: f64,
        south: f64,
        east: f64,
        north: f64,
        min_height: f64,
        max_height: f64,
    },
}

/// The area frame (§6.2): an ECEF box at the extent centre with
/// height band −5000…9000 m, axes from the ECEF→local rotation at
/// the centre. The lon/lat extent is kept for region tests.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaFrame {
    pub box_: Obb,
    pub centre_lon: f64,
    pub centre_lat: f64,
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl AreaFrame {
    /// Build the frame for a lon/lat extent (§6.2).
    pub fn from_extent(west: f64, south: f64, east: f64, north: f64) -> AreaFrame {
        let centre_lon = (west + east) / 2.0;
        let centre_lat = (south + north) / 2.0;
        let centre = ecef(centre_lat, centre_lon, 2000.0);
        let lat_rad = centre_lat.to_radians();
        let lon_rad = centre_lon.to_radians();
        let east_axis = V3::new(-lon_rad.sin(), lon_rad.cos(), 0.0);
        let north_axis = V3::new(
            -lat_rad.sin() * lon_rad.cos(),
            -lat_rad.sin() * lon_rad.sin(),
            lat_rad.cos(),
        );
        let up_axis = V3::new(
            lat_rad.cos() * lon_rad.cos(),
            lat_rad.cos() * lon_rad.sin(),
            lat_rad.sin(),
        );
        // Extent size in metres at the centre (spherical approx —
        // the frame is a test volume, not a measurement).
        let half_x = (east - west).to_radians() * WGS84_A * lat_rad.cos() / 2.0;
        let half_y = (north - south).to_radians() * WGS84_C / 2.0;
        let half_z = (9000.0 - (-5000.0)) / 2.0;
        AreaFrame {
            box_: Obb {
                centre,
                axes: [east_axis, north_axis, up_axis],
                half: [half_x.abs(), half_y.abs(), half_z],
            },
            centre_lon,
            centre_lat,
            west,
            south,
            east,
            north,
        }
    }

    /// Overlap of a bounding volume with this frame (§6.3). Box
    /// tests use the parity test of record.
    pub fn overlaps(&self, bv: &BoundingVolume) -> bool {
        match bv {
            BoundingVolume::Box(obb) => bbox_intersects_bbox_parity(obb, &self.box_),
            BoundingVolume::Sphere { centre, radius } => {
                sphere_intersects_box(*centre, *radius, &self.box_)
            }
            BoundingVolume::Region {
                west,
                south,
                east,
                north,
                ..
            } => {
                // 2D only: heights ignored entirely (§6.3).
                west <= &self.east
                    && east >= &self.west
                    && south <= &self.north
                    && north >= &self.south
            }
        }
    }
}

/// Per-LOD geometric-error thresholds in metres (§6.4):
/// lod1 200, lod2 60, lod3 30, lod4 15, lod5 7, lod6 3.
pub const LOD_THRESHOLDS_M: [f64; 6] = [200.0, 60.0, 30.0, 15.0, 7.0, 3.0];

/// Tileset content kinds the traversal consumes (§6.4). Anything
/// else is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentKind {
    Json,
    Glb,
    B3dm,
    /// Ignored by the traversal.
    Other,
}

/// One node of the abstract tileset tree the traversal walks.
#[derive(Debug, Clone, PartialEq)]
pub struct TileNode {
    pub bounding_volume: BoundingVolume,
    pub geometric_error: f64,
    pub content: Option<ContentKind>,
    /// The tile's local transform, column-major (§6.4).
    pub transform: Option<Mat4>,
    pub children: Vec<TileNode>,
    /// Simulates a per-tile fetch failure: collected as a warning,
    /// non-fatal (§6.4).
    pub content_unavailable: bool,
}

/// The traversal's fetch set: paths (child-index chains from the
/// root) with their content kinds, in visit order.
#[derive(Debug, Clone, PartialEq)]
pub struct Traversal {
    pub fetched: Vec<(Vec<usize>, ContentKind)>,
    /// Accumulated world transform per fetched tile, same order.
    pub transforms: Vec<Mat4>,
    /// Per-tile errors, collected and non-fatal (§6.4).
    pub warnings: Vec<String>,
}

/// Walk the tileset under the LOD rule of record (§6.4), exactly:
///
/// - bounding volume overlaps the area frame **and**
///   `geometricError ≤ threshold` ⇒ leaf for rendering: fetch its
///   content if it has any; if it has none, descend.
/// - `geometricError > threshold` ⇒ descend regardless of overlap;
///   a **childless** tile above threshold contributes only `.json`
///   content — its geometry is never fetched.
pub fn traverse(root: &TileNode, frame: &AreaFrame, lod: usize) -> Traversal {
    assert!((1..=6).contains(&lod), "lod must be in 1..=6");
    let threshold = LOD_THRESHOLDS_M[lod - 1];
    let mut out = Traversal {
        fetched: Vec::new(),
        transforms: Vec::new(),
        warnings: Vec::new(),
    };
    let mut path = Vec::new();
    traverse_node(root, frame, threshold, Mat4::IDENTITY, &mut path, &mut out);
    out
}

fn traverse_node(
    node: &TileNode,
    frame: &AreaFrame,
    threshold: f64,
    parent_transform: Mat4,
    path: &mut Vec<usize>,
    out: &mut Traversal,
) {
    // Transform accumulation (§6.4): the node's world transform is
    // the parent's accumulated transform times its local transform.
    let world = match node.transform {
        Some(local) => parent_transform.multiply(local),
        None => parent_transform,
    };
    let overlaps = frame.overlaps(&node.bounding_volume);
    let fetch = |node: &TileNode, path: &[usize], world: Mat4, out: &mut Traversal| {
        if let Some(kind) = node.content
            && kind != ContentKind::Other
        {
            if node.content_unavailable {
                out.warnings.push(format!(
                    "tile at {path:?}: content fetch failed (non-fatal)"
                ));
            } else {
                out.fetched.push((path.to_vec(), kind));
                out.transforms.push(world);
            }
        }
    };

    if node.geometric_error <= threshold {
        if overlaps {
            if node.content.is_some() {
                fetch(node, path, world, out);
                return;
            }
            // No content: descend (§6.4).
            descend(node, frame, threshold, world, path, out);
            return;
        }
        // Above-board leaf that does not overlap: pruned.
        return;
    }
    // geometricError > threshold: descend regardless of overlap.
    if node.children.is_empty() {
        // A childless tile above threshold contributes only .json
        // content (§6.4).
        if node.content == Some(ContentKind::Json) {
            fetch(node, path, world, out);
        }
        return;
    }
    descend(node, frame, threshold, world, path, out);
}

fn descend(
    node: &TileNode,
    frame: &AreaFrame,
    threshold: f64,
    world: Mat4,
    path: &mut Vec<usize>,
    out: &mut Traversal,
) {
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        traverse_node(child, frame, threshold, world, path, out);
        path.pop();
    }
}
