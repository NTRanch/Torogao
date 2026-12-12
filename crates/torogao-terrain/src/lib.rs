//! # torogao-terrain — heightfield terrain for the shared core
//!
//! A clean-room adaptation of the Terrain3D heightfield design
//! (TokisanGames/Terrain3D, MIT) as a data-pure Rust crate:
//!
//! * **Data** — terrain is a grid of square regions, each holding a
//!   height sample and a packed control word per grid vertex, on one
//!   global vertex grid (no duplicated border samples). See
//!   [`data`] and the text format [`text`] (`torogao-terrain/1`).
//! * **Meshing** — [`mesh::mesh_region`] bakes one region at one
//!   LOD into a frozen mesh. It is a pure function of the terrain
//!   data: identical data produces byte-identical output. Borders
//!   carry a skirt so independently meshed regions cannot crack
//!   apart on screen; [`mesh::check_border_continuity`] verifies
//!   that two adjacent meshes share their border exactly.
//! * **Instancing** — [`scatter::scatter`] places foliage instances
//!   procedurally from a seed, under height/slope/control filters,
//!   and returns a frozen transform list
//!   (`terrain-instance-list/1`).
//!
//! Divergences from the studied design (GPU camera-centred clipmap
//! with shader displacement and geomorphing; editor-brush instance
//! placement) are named in the lane record's DESIGN.md §6. This
//! crate is an independent implementation of the mechanisms; no
//! studied code is reproduced.
//!
//! All work is bounded by the named limits below; violations are
//! typed errors ([`error::TerrainError`]), never panics, on any
//! input path.

#![forbid(unsafe_code)]

pub mod control;
pub mod data;
pub mod error;
pub mod mesh;
pub mod scatter;
pub mod text;

/// Data-format version written by [`text::to_text`] and required by
/// [`text::from_text`]: `torogao-terrain/1`.
pub const TERRAIN_FORMAT_VERSION: u32 = 1;

/// Instance-list format version: `terrain-instance-list/1`.
pub const INSTANCE_LIST_FORMAT_VERSION: u32 = 1;

/// Region edge lengths (in samples) the data model accepts. Carried
/// from the studied design's RegionSize enum.
pub const REGION_SIZES: [u32; 5] = [64, 128, 256, 512, 1024];

/// Maximum number of regions in one terrain.
pub const REGIONS_MAX: usize = 4096;

/// Highest LOD level; the vertex stride at level `l` is `1 << l`
/// samples, so levels 0..=4 give strides 1, 2, 4, 8, 16.
pub const LOD_MAX: u32 = 4;

/// Smallest accepted skirt depth in metres (must be positive).
pub const SKIRT_DEPTH_MIN_M: f32 = 0.001;
/// Largest accepted skirt depth in metres.
pub const SKIRT_DEPTH_MAX_M: f32 = 1024.0;

/// Vertex-spacing bounds in metres, carried from the studied
/// design's clamp.
pub const VERTEX_SPACING_MIN_M: f32 = 0.25;
/// See [`VERTEX_SPACING_MIN_M`].
pub const VERTEX_SPACING_MAX_M: f32 = 100.0;

/// Maximum instances one [`scatter::scatter`] call may emit.
pub const INSTANCES_MAX: usize = 1_000_000;

/// Maximum candidates generated per scatter cell.
pub const CANDIDATES_PER_CELL_MAX: u32 = 4096;

/// Scatter cell edge length in metres. Carried from the studied
/// design's instancer cell size.
pub const CELL_SIZE_M: f32 = 32.0;

/// Maximum byte length of a `torogao-terrain/1` text document.
pub const TEXT_BYTES_MAX: usize = 256 * 1024 * 1024;

/// FNV-1a 64-bit digest of `bytes`. Used as a stable summary of
/// serialized meshes and instance lists in gate records; byte
/// equality is the actual determinism check, this is its shorthand.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
