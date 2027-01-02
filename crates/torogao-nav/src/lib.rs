//! torogao-nav: deterministic navigation-mesh generation and
//! query for torogao.
//!
//! Generation follows the voxel pipeline the estate's Recast
//! grill settled on: rasterise the source mesh into a span
//! heightfield, filter spans (low-hanging obstacles, ledges,
//! low headroom), build the compact heightfield with agent
//! radius erosion and a distance field, segment into regions,
//! trace contours, and build a convex polygon mesh with a
//! detail height sampling pass. Query is A* over the polygon
//! graph with a funnel straight path, portal-walking raycast,
//! move-along-surface, and a budget-sliced A* variant.
//!
//! Everything is bounded by named limits and every failure is
//! a typed [`NavError`] with a stable `TG-NAV-*` code. The
//! build is deterministic: two builds of the same mesh and
//! config produce byte-identical serialisations.
//!
//! Clean-room note: upstream Recast was used as an oracle and
//! study source only (test sources and demo case files read
//! as text; the demo OBJ and case files are copied as data
//! fixtures). No upstream code was copied or translated.

#![forbid(unsafe_code)]

pub mod generate;
pub mod nav;
pub mod obj;

pub use nav::{NavMesh, OffMeshConn, Path, RaycastHit, SlicedSearch, SlicedStatus};

use serde::{Deserialize, Serialize};

/// Area id of a span or polygon that cannot be walked on.
pub const AREA_NULL: u8 = 0;
/// Area id of ordinary walkable surface.
pub const AREA_WALKABLE: u8 = 1;

/// Maximum source vertices accepted by one build.
pub const MAX_MESH_VERTS: usize = 4_194_304;
/// Maximum source triangles accepted by one build.
pub const MAX_MESH_TRIS: usize = 4_194_304;
/// Maximum heightfield cells (width * height) in one build.
pub const MAX_GRID_CELLS: usize = 16_777_216;
/// Maximum compact spans in one build.
pub const MAX_SPANS: usize = 33_554_432;
/// Maximum polygons in one built mesh.
pub const MAX_POLYS: usize = 1_048_576;
/// Maximum A* node expansions in one search.
pub const MAX_SEARCH_NODES: usize = 65_536;
/// Maximum polygons in one path corridor.
pub const MAX_PATH_POLYS: usize = 4_096;
/// Maximum off-mesh connections on one mesh.
pub const MAX_OFFMESH: usize = 1_024;

/// A source triangle mesh in world space (Y up).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// Vertex positions.
    pub verts: Vec<[f32; 3]>,
    /// Triangles as vertex indices.
    pub tris: Vec<[u32; 3]>,
}

impl Mesh {
    /// An empty mesh.
    pub fn new() -> Mesh {
        Mesh::default()
    }

    /// Structural validation: counts within limits, indices
    /// in range, coordinates finite. Content problems are
    /// `TG-NAV-MESH`; an entirely empty mesh is `TG-NAV-EMPTY`.
    pub fn validate(&self) -> Result<(), NavError> {
        if self.verts.is_empty() || self.tris.is_empty() {
            return Err(NavError::empty("mesh has no geometry"));
        }
        if self.verts.len() > MAX_MESH_VERTS || self.tris.len() > MAX_MESH_TRIS {
            return Err(NavError::limit("mesh exceeds vertex/triangle limits"));
        }
        let count = self.verts.len() as u32;
        for vert in &self.verts {
            if !vert[0].is_finite() || !vert[1].is_finite() || !vert[2].is_finite() {
                return Err(NavError::mesh("mesh vertex is not finite"));
            }
        }
        for tri in &self.tris {
            for &index in tri {
                if index >= count {
                    return Err(NavError::mesh("triangle index out of range"));
                }
            }
        }
        Ok(())
    }

    /// Axis-aligned bounds of the vertex set. The mesh must
    /// have been validated first.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::MAX; 3];
        let mut max = [f32::MIN; 3];
        for vert in &self.verts {
            for axis in 0..3 {
                min[axis] = min[axis].min(vert[axis]);
                max[axis] = max[axis].max(vert[axis]);
            }
        }
        (min, max)
    }
}

/// How the compact heightfield is segmented into regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegMode {
    /// Distance-field watershed (level-flood form).
    #[default]
    Watershed,
    /// Sweep-line monotone segmentation.
    Monotone,
    /// Height-layer connected components.
    Layers,
}

/// Build configuration. All values are validated before use;
/// hostile values are typed `TG-NAV-CONFIG` refusals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Voxel size in the XZ plane (world units).
    pub cell_size: f32,
    /// Voxel size in Y (world units).
    pub cell_height: f32,
    /// Agent height (world units).
    pub agent_height: f32,
    /// Agent radius (world units).
    pub agent_radius: f32,
    /// Maximum climbable step (world units).
    pub agent_max_climb: f32,
    /// Maximum walkable slope (degrees from horizontal).
    pub agent_max_slope_deg: f32,
    /// Regions smaller than this many spans are removed
    /// when they cannot be merged into a neighbour.
    pub region_min_size: u32,
    /// Regions of at most this many spans are merged into
    /// their best neighbour where one exists.
    pub region_merge_size: u32,
    /// Contour edges longer than this are split into
    /// near-equal segments before triangulation (world
    /// units, XZ length). Zero disables splitting.
    pub max_edge_length: f32,
    /// Maximum deviation allowed when simplifying contours
    /// (world units, XZ plane).
    pub max_simplification_error: f32,
    /// Maximum vertices per output polygon (3..=32).
    pub max_verts_per_poly: u32,
    /// Tile size in cells for the runtime tile partition.
    /// Zero means the whole mesh is a single tile.
    pub tile_size_cells: u32,
    /// Region segmentation mode.
    pub segmentation: SegMode,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            cell_size: 0.3,
            cell_height: 0.2,
            agent_height: 2.0,
            agent_radius: 0.6,
            agent_max_climb: 0.9,
            agent_max_slope_deg: 45.0,
            region_min_size: 8,
            region_merge_size: 20,
            max_edge_length: 2.0,
            max_simplification_error: 1.3,
            max_verts_per_poly: 6,
            tile_size_cells: 0,
            segmentation: SegMode::Watershed,
        }
    }
}

impl Config {
    /// Validates every field; the first problem found is a
    /// `TG-NAV-CONFIG` refusal.
    pub fn validate(&self) -> Result<(), NavError> {
        let bad = |what: &str| NavError::config(format!("invalid config: {what}"));
        if !self.cell_size.is_finite() || self.cell_size <= 0.0 {
            return Err(bad("cell_size must be positive and finite"));
        }
        if !self.cell_height.is_finite() || self.cell_height <= 0.0 {
            return Err(bad("cell_height must be positive and finite"));
        }
        if !self.agent_height.is_finite() || self.agent_height <= 0.0 {
            return Err(bad("agent_height must be positive and finite"));
        }
        if !self.agent_radius.is_finite() || self.agent_radius < 0.0 {
            return Err(bad("agent_radius must be non-negative and finite"));
        }
        if !self.agent_max_climb.is_finite() || self.agent_max_climb < 0.0 {
            return Err(bad("agent_max_climb must be non-negative and finite"));
        }
        if !self.agent_max_slope_deg.is_finite()
            || self.agent_max_slope_deg < 0.0
            || self.agent_max_slope_deg > 90.0
        {
            return Err(bad("agent_max_slope_deg must be within [0, 90]"));
        }
        if !self.max_edge_length.is_finite() || self.max_edge_length < 0.0 {
            return Err(bad("max_edge_length must be non-negative and finite"));
        }
        if !self.max_simplification_error.is_finite() || self.max_simplification_error < 0.0 {
            return Err(bad(
                "max_simplification_error must be non-negative and finite",
            ));
        }
        if !(3..=32).contains(&self.max_verts_per_poly) {
            return Err(bad("max_verts_per_poly must be within [3, 32]"));
        }
        Ok(())
    }

    /// Agent height in cells (rounded up).
    pub fn walkable_height_cells(&self) -> i32 {
        (self.agent_height / self.cell_height).ceil() as i32
    }

    /// Agent climb in cells (rounded down).
    pub fn walkable_climb_cells(&self) -> i32 {
        (self.agent_max_climb / self.cell_height).floor() as i32
    }

    /// Agent radius in cells (rounded up).
    pub fn radius_cells(&self) -> i32 {
        (self.agent_radius / self.cell_size).ceil() as i32
    }

    /// Cosine of the maximum walkable slope angle.
    pub fn walkable_slope_cos(&self) -> f32 {
        self.agent_max_slope_deg.to_radians().cos()
    }
}

/// A typed nav failure with a stable machine code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavError {
    /// Stable `TG-NAV-*` code.
    pub code: &'static str,
    /// Human-readable detail.
    pub message: String,
}

impl NavError {
    /// `TG-NAV-CONFIG`: a hostile or invalid configuration.
    pub fn config(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-CONFIG",
            message: message.into(),
        }
    }

    /// `TG-NAV-MESH`: structurally invalid source geometry.
    pub fn mesh(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-MESH",
            message: message.into(),
        }
    }

    /// `TG-NAV-EMPTY`: no walkable surface survives the build.
    pub fn empty(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-EMPTY",
            message: message.into(),
        }
    }

    /// `TG-NAV-LIMIT`: a named build or search limit was hit.
    pub fn limit(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-LIMIT",
            message: message.into(),
        }
    }

    /// `TG-NAV-QUERY`: a query cannot be served (no polygon
    /// near a point, no path between two polygons).
    pub fn query(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-QUERY",
            message: message.into(),
        }
    }

    /// `TG-NAV-IO`: a source file could not be read or parsed.
    pub fn io(message: impl Into<String>) -> NavError {
        NavError {
            code: "TG-NAV-IO",
            message: message.into(),
        }
    }
}

impl std::fmt::Display for NavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for NavError {}

/// Builds a navmesh from a source mesh. Convenience front
/// door over [`NavMesh::build`].
pub fn build(mesh: &Mesh, config: &Config) -> Result<NavMesh, NavError> {
    NavMesh::build(mesh, config)
}
