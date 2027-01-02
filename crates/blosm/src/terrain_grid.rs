//! `terrain-grid` — SRTM heightfield import (BLOSM-READ §5): tile
//! naming, whole-degree interval split, decimation, the seam-shared
//! indexed grid (the stitching is index bookkeeping — shared edge
//! vertices are *the same vertices*, watertight by construction),
//! void clamping, and min-height normalisation.
//!
//! Tile bytes arrive through the [`TileSource`] trait — the port's
//! contract is the grid construction, not the download (§7.2 names
//! session/network as adapter surface).

use crate::math::V3;
use crate::osm_model::TransverseMercator;

/// The SRTM void value (§5.2): clamped to 0, no interpolation.
pub const SRTM_VOID: i16 = -32768;

/// Name the tile by its south-west corner (§5.1): `N31E006` style —
/// `N/S` + 2-digit |floor(lat)|, `E/W` + 3-digit |floor(lon)|.
pub fn hgt_file_name(sw_lat: f64, sw_lon: f64) -> String {
    let lat = sw_lat.floor();
    let lon = sw_lon.floor();
    let lat_part = if lat >= 0.0 {
        format!("N{:02}", lat as i64)
    } else {
        format!("S{:02}", (-lat) as i64)
    };
    let lon_part = if lon >= 0.0 {
        format!("E{:03}", lon as i64)
    } else {
        format!("W{:03}", (-lon) as i64)
    };
    format!("{lat_part}{lon_part}")
}

/// Split an extent axis into whole-degree intervals (§5.2 step 1):
/// 31.2 → 32.7 yields `[(31.2, 32.0), (32.0, 32.7)]`.
pub fn hgt_intervals(min: f64, max: f64) -> Vec<(f64, f64)> {
    assert!(max > min, "hgt_intervals: empty extent");
    let mut out = Vec::new();
    let mut start = min;
    loop {
        let next_whole = start.floor() + 1.0;
        if next_whole >= max {
            out.push((start, max));
            break;
        }
        out.push((start, next_whole));
        start = next_whole;
    }
    out
}

/// A source of SRTM tile posts. Posts are `(size + 1)^2` big-endian
/// int16 elevations, row-major from the tile's **north** edge
/// (§5.1). `size` is the tile's samples-per-side (3600 or 1200).
pub trait TileSource {
    /// The tile size (samples per side) this source serves.
    fn tile_size(&self) -> usize;
    /// The posts of the tile whose south-west corner is
    /// `(sw_lat, sw_lon)` (whole degrees), or `None` if absent —
    /// an absent needed tile aborts the import, naming the tile
    /// (§5.1).
    fn tile_posts(&self, sw_lat: i32, sw_lon: i32) -> Option<Vec<i16>>;
}

/// The face primitive of the emitted grid (§5.2 step 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    Quad,
    Triangle,
}

/// An emitted terrain grid: one indexed mesh, watertight across
/// tile seams by construction (§5.2 step 4).
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainGrid {
    pub vertices: Vec<V3>,
    /// Faces as index loops (quads, or triangle pairs with the
    /// fixed diagonal of §5.2 step 5).
    pub faces: Vec<Vec<u32>>,
    pub cols: usize,
    pub rows: usize,
    /// The normalisation shift: every emitted z was shifted by
    /// `-min_height`; this is the stored `height_offset` (§5.2
    /// step 7) — `height_offset == -(original minimum)`.
    pub height_offset: f64,
}

/// A typed terrain failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerrainError {
    /// A needed tile is absent; the import aborts naming it (§5.1).
    MissingTile(String),
    /// The decimation factor does not divide the tile size — the
    /// Python silently misaligns; the port refuses (§5.2's named
    /// unvalidated assumption, made a contract here).
    BadDecimation { size: usize, decimate: usize },
    /// A tile's post count is not `(size + 1)^2`.
    BadTileShape { expected: usize, found: usize },
}

impl std::fmt::Display for TerrainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TerrainError::MissingTile(name) => write!(f, "terrain: missing tile {name}"),
            TerrainError::BadDecimation { size, decimate } => write!(
                f,
                "terrain: decimation {decimate} does not divide tile size {size}"
            ),
            TerrainError::BadTileShape { expected, found } => {
                write!(f, "terrain: tile has {found} posts, expected {expected}")
            }
        }
    }
}

impl std::error::Error for TerrainError {}

/// Build the terrain grid for a lon/lat extent (§5.2).
///
/// - `extent`: `(lon_min, lat_min, lon_max, lat_max)` in degrees.
/// - `decimate`: the reduction factor (`terrainReductionRatio`);
///   must divide the tile size.
/// - Sample counts per interval follow the original: an interval of
///   length L degrees contributes `round(L * size / decimate)`
///   steps; the grid has `1 + Σ steps` vertices per axis, with seam
///   vertices shared between tiles (the first interval's extra
///   row/column seeds the shared edges).
pub fn build_terrain(
    source: &dyn TileSource,
    extent: (f64, f64, f64, f64),
    projection: &TransverseMercator,
    decimate: usize,
    primitive: Primitive,
) -> Result<TerrainGrid, TerrainError> {
    let (lon_min, lat_min, lon_max, lat_max) = extent;
    let size = source.tile_size();
    if decimate == 0 || !size.is_multiple_of(decimate) {
        return Err(TerrainError::BadDecimation { size, decimate });
    }
    let lon_intervals = hgt_intervals(lon_min, lon_max);
    let lat_intervals = hgt_intervals(lat_min, lat_max);

    // Steps per interval, and the cumulative grid index at each
    // interval's start (seams are shared grid lines).
    let steps_of = |intervals: &[(f64, f64)]| -> Vec<usize> {
        intervals
            .iter()
            .map(|&(a, b)| (((b - a) * size as f64) / decimate as f64).round() as usize)
            .collect()
    };
    let lon_steps = steps_of(&lon_intervals);
    let lat_steps = steps_of(&lat_intervals);
    let cols = 1 + lon_steps.iter().sum::<usize>();
    let rows = 1 + lat_steps.iter().sum::<usize>();

    // Projected corners: x from the southern edge's projection, y
    // from the western edge's (§5.2 step 2: the grid lives in TM
    // space; y runs from the projected north-west corner southward).
    let (x_west, _) = projection.project(lat_min, lon_min);
    let (x_east, _) = projection.project(lat_min, lon_max);
    let (_, y_north) = projection.project(lat_max, lon_min);
    let (_, y_south) = projection.project(lat_min, lon_min);
    let step_x = (x_east - x_west) / (cols - 1) as f64;
    let step_y = (y_north - y_south) / (rows - 1) as f64;

    // Resolve the post under a grid vertex: find its interval and
    // local sample. Seam vertices take the post from the tile west
    // / north of the seam first — by construction the same post the
    // neighbouring tile would give (T-2 checks both).
    let post_at = |grid_col: usize, grid_row: usize| -> Result<i16, TerrainError> {
        // grid_row 0 is the NORTH edge (rows are visited top-down).
        // Convert to a south-origin row for interval lookup.
        let south_row = rows - 1 - grid_row;
        let (lon_interval, local_col) = locate(&lon_intervals, &lon_steps, grid_col);
        let (lat_interval, local_row_south) = locate(&lat_intervals, &lat_steps, south_row);
        let tile_lon = lon_intervals[lon_interval].0.floor() as i32;
        let tile_lat = lat_intervals[lat_interval].0.floor() as i32;
        let posts = source.tile_posts(tile_lat, tile_lon).ok_or_else(|| {
            TerrainError::MissingTile(hgt_file_name(tile_lat as f64, tile_lon as f64))
        })?;
        let expected = (size + 1) * (size + 1);
        if posts.len() != expected {
            return Err(TerrainError::BadTileShape {
                expected,
                found: posts.len(),
            });
        }
        // Sample indices within the tile (§5.2 step 3): the local
        // step index times the decimation, measured from the tile's
        // south-west sample grid; posts are stored north-first, so
        // the stored row is `size - row_from_south`.
        let sample_col = local_col * decimate;
        let sample_row_from_south = local_row_south * decimate;
        let stored_row = size - sample_row_from_south;
        Ok(posts[stored_row * (size + 1) + sample_col])
    };

    let mut vertices = Vec::with_capacity(cols * rows);
    let mut min_z = f64::INFINITY;
    let mut raw_z: Vec<f64> = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let post = post_at(col, row)?;
            let z = if post == SRTM_VOID {
                0.0 // void clamp (§5.2 step 6)
            } else {
                post as f64
            };
            if z < min_z {
                min_z = z;
            }
            raw_z.push(z);
            let x = x_west + col as f64 * step_x;
            let y = y_north - row as f64 * step_y;
            vertices.push(V3::new(x, y, z));
        }
    }
    // Height normalisation (§5.2 step 7).
    let height_offset = -min_z;
    for (vertex, z) in vertices.iter_mut().zip(raw_z.iter()) {
        vertex.z = z + height_offset;
    }

    let mut faces = Vec::new();
    for row in 0..rows - 1 {
        for col in 0..cols - 1 {
            let v = (row * cols + col) as u32;
            let cols_u = cols as u32;
            match primitive {
                Primitive::Quad => {
                    faces.push(vec![v, v + 1, v + 1 + cols_u, v + cols_u]);
                }
                Primitive::Triangle => {
                    // The fixed diagonal of §5.2 step 5:
                    // (v, v+1, v+row) and (v+1, v+row+1, v+row).
                    faces.push(vec![v, v + 1, v + cols_u]);
                    faces.push(vec![v + 1, v + 1 + cols_u, v + cols_u]);
                }
            }
        }
    }

    Ok(TerrainGrid {
        vertices,
        faces,
        cols,
        rows,
        height_offset,
    })
}

/// Find `(interval_index, local_step)` for a cumulative grid index;
/// a seam index belongs to the interval it *ends* (local step =
/// that interval's step count), which is the shared-edge rule.
fn locate(intervals: &[(f64, f64)], steps: &[usize], grid_index: usize) -> (usize, usize) {
    let mut cumulative = 0usize;
    for (i, &count) in steps.iter().enumerate() {
        if grid_index <= cumulative + count {
            return (i, grid_index - cumulative);
        }
        cumulative += count;
        let _ = intervals;
    }
    let last = steps.len() - 1;
    (last, steps[last])
}
