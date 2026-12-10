//! `osm-geometry` — geometry *facts* emission (BLOSM-READ §4.7
//! facts, §4.8 buildings): polygon ring sets with the fill contract,
//! linestring point sets, footprint normalisation, the full
//! height-resolution chain, roof-shape dispatch, and building solid
//! generation for the flat roof (the tranche-1 generated shape; the
//! remaining profile generators are residual (b) of the read — one
//! short per-shape read each — and dispatch recognises them while
//! generation refuses them by name).
//!
//! The estate-native shape wins over host shapes: facts are emitted
//! in the projected TM frame (x east, y north, z up, metres), as
//! indexed geometry. Fill of a multipolygon's holes is specified as
//! "rings together, fill delegated" (§7.1) — a sink contract, not
//! hidden behaviour: the estate sink keeps the ring set; the
//! Blender adapter performs the fill triangulation (§ adapter).

use crate::math::V3;
use crate::osm_model::Tags;

/// A 2D point in the projected frame, metres.
pub type Point2 = (f64, f64);

/// Signed area of a ring (positive = counter-clockwise).
pub fn signed_area(ring: &[Point2]) -> f64 {
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let (x1, y1) = ring[i];
        let (x2, y2) = ring[(i + 1) % ring.len()];
        sum += x1 * y2 - x2 * y1;
    }
    sum / 2.0
}

/// Force a ring counter-clockwise (§4.8: the footprint polygon is
/// forced CCW before wall/roof generation).
pub fn force_ccw(ring: &[Point2]) -> Vec<Point2> {
    if signed_area(ring) < 0.0 {
        ring.iter().rev().copied().collect()
    } else {
        ring.to_vec()
    }
}

/// Remove straight-angle (collinear) vertices (§4.8, via the
/// original's `util/polygon` contract): a vertex whose incoming and
/// outgoing edges are collinear (cross product ~ 0) and heading the
/// same way is dropped.
pub fn remove_straight_angles(ring: &[Point2]) -> Vec<Point2> {
    if ring.len() < 3 {
        return ring.to_vec();
    }
    let n = ring.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = ring[(i + n - 1) % n];
        let cur = ring[i];
        let next = ring[(i + 1) % n];
        let d1 = (cur.0 - prev.0, cur.1 - prev.1);
        let d2 = (next.0 - cur.0, next.1 - cur.1);
        let cross = d1.0 * d2.1 - d1.1 * d2.0;
        let dot = d1.0 * d2.0 + d1.1 * d2.1;
        if cross.abs() <= 1e-9 && dot > 0.0 {
            continue; // straight angle: drop the vertex
        }
        out.push(cur);
    }
    out
}

/// Parse an OSM numeric tag (`parseNumber` of record): a leading
/// float, an optional unit suffix ignored. `None` if no leading
/// number parses.
pub fn parse_number(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    let mut end = 0;
    for (i, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() || ch == '.' || ch == '-' || ch == '+' {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    trimmed[..end].parse::<f64>().ok()
}

fn tag_number(tags: &Tags, key: &str) -> Option<f64> {
    tags.get(key).and_then(|v| parse_number(v))
}

/// Roof shapes recognised by dispatch (§4.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoofShape {
    Flat,
    Gabled,
    Pyramidal,
    Skillion,
    Hipped,
    HalfHipped,
    Mansard,
    Gambrel,
    Saltbox,
    Round,
    Dome,
    Onion,
}

impl RoofShape {
    /// Parse the `roof:shape` value; absent means flat. Unknown
    /// values are `None` (the caller names the refusal).
    pub fn parse(tags: &Tags) -> Option<RoofShape> {
        match tags.get("roof:shape").map(String::as_str) {
            None | Some("flat") => Some(RoofShape::Flat),
            Some("gabled") => Some(RoofShape::Gabled),
            Some("pyramidal") => Some(RoofShape::Pyramidal),
            Some("skillion") => Some(RoofShape::Skillion),
            Some("hipped") => Some(RoofShape::Hipped),
            Some("half-hipped") => Some(RoofShape::HalfHipped),
            Some("mansard") => Some(RoofShape::Mansard),
            Some("gambrel") => Some(RoofShape::Gambrel),
            Some("saltbox") => Some(RoofShape::Saltbox),
            Some("round") => Some(RoofShape::Round),
            Some("dome") => Some(RoofShape::Dome),
            Some("onion") => Some(RoofShape::Onion),
            Some(_) => None,
        }
    }

    /// The per-shape default roof height class (§4.8): profile
    /// roofs 3 m, flat 0 m, mesh roofs (dome/onion, loaded from an
    /// asset in the original) 5 m.
    pub fn default_roof_height(self) -> f64 {
        match self {
            RoofShape::Flat => 0.0,
            RoofShape::Dome | RoofShape::Onion => 5.0,
            _ => 3.0,
        }
    }

    /// Whether this tranche generates the roof's geometry. Only the
    /// flat roof is generated; the profile/mesh generators are the
    /// read's residual (b) — a per-shape read each — and refuse by
    /// name until then.
    pub fn generated_in_this_tranche(self) -> bool {
        matches!(self, RoofShape::Flat)
    }
}

/// Resolve the effective roof shape (§4.8): a multipolygon
/// footprint **with holes is always forced to a flat roof**.
pub fn resolve_roof_shape(tags: &Tags, has_holes: bool) -> Option<RoofShape> {
    if has_holes {
        return Some(RoofShape::Flat);
    }
    RoofShape::parse(tags)
}

/// The height chain's outcome (§4.8).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeightResolution {
    /// Base elevation of the walls.
    pub z1: f64,
    /// Total height (top of roof).
    pub z2: f64,
    pub roof_height: f64,
    /// `(z2 - roof_height) - z1`.
    pub wall_height: f64,
    /// wall_height ≈ 0: a roof-only building (no walls).
    pub roof_only: bool,
}

/// Why a building was dropped (§4.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildingRefusal {
    /// `height == 0` ⇒ building invalid (dropped).
    ZeroHeight,
    /// wall_height < 0 ⇒ invalid.
    NegativeWallHeight,
    /// A default the chain needed was not supplied (the Python
    /// draws it at random; the port takes defaults as inputs so
    /// behaviour is deterministic and fixtures can pin them).
    MissingDefault(&'static str),
    /// Unknown `roof:shape` value.
    UnknownRoofShape(String),
}

impl std::fmt::Display for BuildingRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildingRefusal::ZeroHeight => write!(f, "building: height is zero, dropped"),
            BuildingRefusal::NegativeWallHeight => {
                write!(f, "building: negative wall height, dropped")
            }
            BuildingRefusal::MissingDefault(what) => {
                write!(f, "building: default not supplied: {what}")
            }
            BuildingRefusal::UnknownRoofShape(value) => {
                write!(f, "building: unknown roof:shape {value:?}")
            }
        }
    }
}

impl std::error::Error for BuildingRefusal {}

/// Defaults the height chain consults when tags are absent. The
/// Python draws these at random per building (§4.8); the port takes
/// them as explicit inputs — the deterministic estate shape — and
/// parity fixtures pin every tag so no default is reachable there.
#[derive(Debug, Clone, Copy)]
pub struct HeightDefaults {
    /// The level height in metres (the Python's per-building
    /// random-normal draw around the configured value, pinned here).
    pub level_height: f64,
    /// Levels when neither tag nor the type/area rules pin them:
    /// supplied by the caller's own rule table (type/area rules of
    /// §4.8 live with the caller; the chain only needs the number).
    pub levels: Option<f64>,
}

/// Resolve the full height chain (§4.8), in the order of record:
///
/// - `roofHeight`: `roof:height` → `roof:levels × levelHeight` →
///   per-shape default.
/// - total `z2`: `height` → `building:height` → derived
///   `levelHeight × (levels − 1 + 1.5) + roofHeight`. A `height`
///   tag of 0 drops the building.
/// - base `z1`: `min_height` → `building:min_level` via
///   `levelHeight × (minLevel − 1 + 1.5)` → 0.
/// - `levels`: `building:levels` (ceiling; < 1 ⇒ fallback to the
///   supplied default).
pub fn resolve_heights(
    tags: &Tags,
    shape: RoofShape,
    defaults: &HeightDefaults,
) -> Result<HeightResolution, BuildingRefusal> {
    let level_height = defaults.level_height;

    let roof_height = if let Some(h) = tag_number(tags, "roof:height") {
        h
    } else if let Some(roof_levels) = tag_number(tags, "roof:levels") {
        roof_levels * level_height
    } else {
        shape.default_roof_height()
    };

    let levels: Option<f64> = match tag_number(tags, "building:levels") {
        Some(raw) if raw.ceil() >= 1.0 => Some(raw.ceil()),
        _ => defaults.levels,
    };

    let z2 = if let Some(h) = tag_number(tags, "height") {
        if h == 0.0 {
            return Err(BuildingRefusal::ZeroHeight);
        }
        h
    } else if let Some(h) = tag_number(tags, "building:height") {
        if h == 0.0 {
            return Err(BuildingRefusal::ZeroHeight);
        }
        h
    } else {
        let levels = levels.ok_or(BuildingRefusal::MissingDefault("levels"))?;
        level_height * (levels - 1.0 + 1.5) + roof_height
    };

    let z1 = if let Some(h) = tag_number(tags, "min_height") {
        h
    } else if let Some(min_level) = tag_number(tags, "building:min_level") {
        level_height * (min_level - 1.0 + 1.5)
    } else {
        0.0
    };

    let wall_height = (z2 - roof_height) - z1;
    if wall_height < 0.0 {
        return Err(BuildingRefusal::NegativeWallHeight);
    }
    Ok(HeightResolution {
        z1,
        z2,
        roof_height,
        wall_height,
        roof_only: wall_height.abs() <= 1e-9,
    })
}

/// An emitted building solid: indexed vertices and faces (walls +
/// roof), in the projected frame.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingSolid {
    /// The normalised footprint (CCW, straight angles removed).
    pub footprint: Vec<Point2>,
    pub heights: HeightResolution,
    pub shape: RoofShape,
    pub vertices: Vec<V3>,
    /// Faces as index loops (walls are quads; the flat roof is one
    /// loop over the footprint).
    pub faces: Vec<Vec<u32>>,
}

/// Build a building solid from a footprint ring and tags (§4.8).
/// Only the flat roof is generated in this tranche; a non-flat
/// shape without holes resolves heights but refuses generation by
/// name (residual (b) of the read).
pub fn build_building(
    footprint_xy: &[Point2],
    tags: &Tags,
    has_holes: bool,
    defaults: &HeightDefaults,
) -> Result<BuildingSolid, BuildingRefusal> {
    let shape = resolve_roof_shape(tags, has_holes)
        .ok_or_else(|| BuildingRefusal::UnknownRoofShape(tags["roof:shape"].clone()))?;
    let heights = resolve_heights(tags, shape, defaults)?;
    if !shape.generated_in_this_tranche() {
        return Err(BuildingRefusal::UnknownRoofShape(format!(
            "{shape:?} roof generation is residual (b): per-shape read not yet taken"
        )));
    }
    let footprint = remove_straight_angles(&force_ccw(footprint_xy));
    let n = footprint.len();
    assert!(n >= 3, "a building footprint has at least 3 vertices");
    let mut vertices = Vec::with_capacity(2 * n);
    for &(x, y) in &footprint {
        vertices.push(V3::new(x, y, heights.z1));
    }
    let wall_top = heights.z1 + heights.wall_height;
    for &(x, y) in &footprint {
        vertices.push(V3::new(x, y, wall_top));
    }
    let mut faces: Vec<Vec<u32>> = Vec::new();
    if !heights.roof_only {
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push(vec![i as u32, j as u32, (n + j) as u32, (n + i) as u32]);
        }
    }
    // The flat roof: one loop over the top ring at z2 (which equals
    // wall_top when roof_height is 0, the flat case).
    if heights.roof_height == 0.0 {
        faces.push((0..n as u32).map(|i| n as u32 + i).collect());
    } else {
        // Flat shape with an explicit roof:height: the roof plane
        // sits at z2 as its own ring.
        let mut roof_vertices: Vec<V3> = footprint
            .iter()
            .map(|&(x, y)| V3::new(x, y, heights.z2))
            .collect();
        let base = vertices.len() as u32;
        vertices.append(&mut roof_vertices);
        faces.push((0..n as u32).map(|i| base + i).collect());
    }
    Ok(BuildingSolid {
        footprint,
        heights,
        shape,
        vertices,
        faces,
    })
}

/// Polygon geometry facts (§4.7): the ring set, with the fill
/// contract stated, not hidden (§7.1).
#[derive(Debug, Clone, PartialEq)]
pub struct PolygonFact {
    pub outer_rings: Vec<Vec<Point2>>,
    pub inner_rings: Vec<Vec<Point2>>,
    /// Fill is delegated: rings are emitted together and the sink
    /// performs (or defers) the fill — the estate sink keeps the
    /// ring set; the Blender adapter triangulates (§ adapter).
    pub fill_delegated: bool,
}

/// Linestring geometry facts (§4.7): vertices + edges only.
#[derive(Debug, Clone, PartialEq)]
pub struct LinestringFact {
    pub points: Vec<Point2>,
}
