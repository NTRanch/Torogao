//! The terrain data model: regions of height/control samples on
//! one global vertex grid.
//!
//! Carried from the studied design (DESIGN.md §1): a region is a
//! square of `region_size × region_size` samples at an integer grid
//! location; locations may be negative. Addressing is global — a
//! grid vertex `(gx, gz)` lives in region
//! `(floor_div(gx, size), floor_div(gz, size))` at local sample
//! `(posmod(gx, size), posmod(gz, size))` — so border samples are
//! stored exactly once, by the region that owns them, and two
//! regions can never disagree about a shared border sample.
//!
//! Regions are held in a `BTreeMap`, so iteration order is the
//! canonical sorted order everywhere; no output path ever depends
//! on hash-map iteration order.

use std::collections::BTreeMap;

use crate::error::TerrainError;
use crate::{REGION_SIZES, REGIONS_MAX, VERTEX_SPACING_MAX_M, VERTEX_SPACING_MIN_M};

/// A region's integer location on the region grid. Ordering is
/// canonical: by `x`, then `z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionLoc {
    /// Region column (east positive).
    pub x: i32,
    /// Region row (south positive).
    pub z: i32,
}

impl RegionLoc {
    /// The global grid coordinate of this region's first sample
    /// along one axis: `loc_axis * region_size`, in `i64` so no
    /// location can overflow it.
    fn axis_origin(self, region_size: u32, z_axis: bool) -> i64 {
        let axis = if z_axis { self.z } else { self.x };
        i64::from(axis) * i64::from(region_size)
    }

    /// Global grid x of this region's first column.
    pub fn origin_gx(self, region_size: u32) -> i64 {
        self.axis_origin(region_size, false)
    }

    /// Global grid z of this region's first row.
    pub fn origin_gz(self, region_size: u32) -> i64 {
        self.axis_origin(region_size, true)
    }
}

/// One region: `size × size` height samples (metres) and control
/// words, row-major with `z` as the row axis, plus the cached
/// height range.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    size: u32,
    heights: Vec<f32>,
    control: Vec<u32>,
    height_min_m: f32,
    height_max_m: f32,
}

impl Region {
    /// Build a region from its sample vectors.
    ///
    /// # Errors
    /// [`TerrainError::InvalidRegionSize`] if `size` is not an
    /// accepted region size; [`TerrainError::RegionSampleCount`] if
    /// either vector's length is not `size * size`;
    /// [`TerrainError::NonFiniteHeight`] for the first non-finite
    /// height sample.
    pub fn new(size: u32, heights: Vec<f32>, control: Vec<u32>) -> Result<Region, TerrainError> {
        if !REGION_SIZES.contains(&size) {
            return Err(TerrainError::InvalidRegionSize { given: size });
        }
        let expected = (size as usize)
            .checked_mul(size as usize)
            .expect("region sizes are small constants; the product cannot overflow");
        if heights.len() != expected {
            return Err(TerrainError::RegionSampleCount {
                expected,
                given: heights.len(),
            });
        }
        if control.len() != expected {
            return Err(TerrainError::RegionSampleCount {
                expected,
                given: control.len(),
            });
        }
        let mut height_min_m = f32::INFINITY;
        let mut height_max_m = f32::NEG_INFINITY;
        for (index, &height) in heights.iter().enumerate() {
            if !height.is_finite() {
                return Err(TerrainError::NonFiniteHeight { index });
            }
            height_min_m = height_min_m.min(height);
            height_max_m = height_max_m.max(height);
        }
        Ok(Region {
            size,
            heights,
            control,
            height_min_m,
            height_max_m,
        })
    }

    /// The region's edge length in samples.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Height at local sample `(lx, lz)`. Callers guarantee
    /// `lx, lz < size` (meshing and sampling compute them from the
    /// grid mapping, which keeps them in range by construction).
    pub fn height(&self, lx: usize, lz: usize) -> f32 {
        debug_assert!(lx < self.size as usize && lz < self.size as usize);
        self.heights[lz * self.size as usize + lx]
    }

    /// Control word at local sample `(lx, lz)`; same contract as
    /// [`Region::height`].
    pub fn control_word(&self, lx: usize, lz: usize) -> u32 {
        debug_assert!(lx < self.size as usize && lz < self.size as usize);
        self.control[lz * self.size as usize + lx]
    }

    /// All height samples, row-major.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// All control words, row-major.
    pub fn control_words(&self) -> &[u32] {
        &self.control
    }

    /// Cached `(min, max)` height range in metres.
    pub fn height_range_m(&self) -> (f32, f32) {
        (self.height_min_m, self.height_max_m)
    }
}

/// A whole terrain: shared sampling parameters plus its regions.
#[derive(Debug, Clone, PartialEq)]
pub struct Terrain {
    vertex_spacing_m: f32,
    region_size: u32,
    regions: BTreeMap<RegionLoc, Region>,
}

impl Terrain {
    /// Create an empty terrain.
    ///
    /// # Errors
    /// [`TerrainError::InvalidVertexSpacing`] if the spacing is
    /// non-finite or outside
    /// [`VERTEX_SPACING_MIN_M`]..=[`VERTEX_SPACING_MAX_M`];
    /// [`TerrainError::InvalidRegionSize`] for an unaccepted size.
    pub fn new(vertex_spacing_m: f32, region_size: u32) -> Result<Terrain, TerrainError> {
        if !vertex_spacing_m.is_finite()
            || vertex_spacing_m < VERTEX_SPACING_MIN_M
            || vertex_spacing_m > VERTEX_SPACING_MAX_M
        {
            return Err(TerrainError::InvalidVertexSpacing {
                given: vertex_spacing_m,
            });
        }
        if !REGION_SIZES.contains(&region_size) {
            return Err(TerrainError::InvalidRegionSize { given: region_size });
        }
        Ok(Terrain {
            vertex_spacing_m,
            region_size,
            regions: BTreeMap::new(),
        })
    }

    /// Vertex spacing in metres.
    pub fn vertex_spacing_m(&self) -> f32 {
        self.vertex_spacing_m
    }

    /// The terrain's region size in samples.
    pub fn region_size(&self) -> u32 {
        self.region_size
    }

    /// Number of regions present.
    pub fn region_count(&self) -> usize {
        self.regions.len()
    }

    /// The region at `loc`, if present.
    pub fn region(&self, loc: RegionLoc) -> Option<&Region> {
        self.regions.get(&loc)
    }

    /// All regions in canonical (sorted location) order.
    pub fn regions(&self) -> impl Iterator<Item = (RegionLoc, &Region)> {
        self.regions.iter().map(|(&loc, region)| (loc, region))
    }

    /// Add a region. Validation happens before any mutation, so a
    /// rejected add leaves the terrain unchanged.
    ///
    /// # Errors
    /// [`TerrainError::RegionSizeMismatch`],
    /// [`TerrainError::DuplicateRegion`], or
    /// [`TerrainError::TooManyRegions`].
    pub fn add_region(&mut self, loc: RegionLoc, region: Region) -> Result<(), TerrainError> {
        if region.size() != self.region_size {
            return Err(TerrainError::RegionSizeMismatch {
                expected: self.region_size,
                given: region.size(),
            });
        }
        if self.regions.contains_key(&loc) {
            return Err(TerrainError::DuplicateRegion { loc });
        }
        if self.regions.len() >= REGIONS_MAX {
            return Err(TerrainError::TooManyRegions { max: REGIONS_MAX });
        }
        self.regions.insert(loc, region);
        Ok(())
    }

    /// The region location and local sample owning global grid
    /// vertex `(gx, gz)`.
    fn locate(&self, gx: i64, gz: i64) -> (RegionLoc, usize, usize) {
        let size = i64::from(self.region_size);
        let loc = RegionLoc {
            x: i32::try_from(gx.div_euclid(size)).unwrap_or(i32::MAX),
            z: i32::try_from(gz.div_euclid(size)).unwrap_or(i32::MAX),
        };
        let lx = gx.rem_euclid(size) as usize;
        let lz = gz.rem_euclid(size) as usize;
        (loc, lx, lz)
    }

    /// Height at an exact global grid vertex, or `None` if its
    /// owning region is absent.
    pub fn height_at_grid(&self, gx: i64, gz: i64) -> Option<f32> {
        let (loc, lx, lz) = self.locate(gx, gz);
        self.regions.get(&loc).map(|region| region.height(lx, lz))
    }

    /// Control word at an exact global grid vertex, or `None` if
    /// its owning region is absent.
    pub fn control_at_grid(&self, gx: i64, gz: i64) -> Option<u32> {
        let (loc, lx, lz) = self.locate(gx, gz);
        self.regions
            .get(&loc)
            .map(|region| region.control_word(lx, lz))
    }

    /// Bilinearly interpolated height at a world position, or
    /// `None` if any of the four surrounding grid vertices is
    /// absent (or the position is non-finite / out of range).
    /// Interpolation is the studied design's sampling rule
    /// (DESIGN.md §1).
    pub fn height_at_world(&self, x_m: f32, z_m: f32) -> Option<f32> {
        if !x_m.is_finite() || !z_m.is_finite() {
            return None;
        }
        let gx_f = f64::from(x_m) / f64::from(self.vertex_spacing_m);
        let gz_f = f64::from(z_m) / f64::from(self.vertex_spacing_m);
        if gx_f.abs() > 9.0e18 || gz_f.abs() > 9.0e18 {
            return None;
        }
        let gx0 = gx_f.floor() as i64;
        let gz0 = gz_f.floor() as i64;
        let fx = (gx_f - gx0 as f64) as f32;
        let fz = (gz_f - gz0 as f64) as f32;
        let h00 = self.height_at_grid(gx0, gz0)?;
        let h10 = self.height_at_grid(gx0 + 1, gz0)?;
        let h01 = self.height_at_grid(gx0, gz0 + 1)?;
        let h11 = self.height_at_grid(gx0 + 1, gz0 + 1)?;
        let top = h00 + (h10 - h00) * fx;
        let bottom = h01 + (h11 - h01) * fx;
        Some(top + (bottom - top) * fz)
    }

    /// The terrain's world-space extent `(min_x, min_z, max_x,
    /// max_z)` in metres over the regions present — the far edge is
    /// the last region's far sample line — or `None` if empty.
    pub fn world_extent_m(&self) -> Option<(f32, f32, f32, f32)> {
        if self.regions.is_empty() {
            return None;
        }
        let size = self.region_size;
        let min_gx = self.regions.keys().map(|loc| loc.origin_gx(size)).min()?;
        let max_gx = self.regions.keys().map(|loc| loc.origin_gx(size)).max()? + i64::from(size);
        let min_gz = self.regions.keys().map(|loc| loc.origin_gz(size)).min()?;
        let max_gz = self.regions.keys().map(|loc| loc.origin_gz(size)).max()? + i64::from(size);
        let spacing = self.vertex_spacing_m;
        Some((
            min_gx as f32 * spacing,
            min_gz as f32 * spacing,
            max_gx as f32 * spacing,
            max_gz as f32 * spacing,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Region, RegionLoc, Terrain};
    use crate::error::TerrainError;

    fn flat_region(size: u32, height: f32) -> Region {
        let count = (size * size) as usize;
        Region::new(size, vec![height; count], vec![0; count]).expect("flat region is valid")
    }

    #[test]
    fn grid_addressing_uses_floor_division_for_negative_coordinates() {
        let mut terrain = Terrain::new(1.0, 64).expect("valid terrain");
        terrain
            .add_region(RegionLoc { x: -1, z: -1 }, flat_region(64, 3.0))
            .expect("region fits");
        // Vertex (-1, -1) is the last sample of region (-1, -1),
        // not the first of region (0, 0).
        assert_eq!(terrain.height_at_grid(-1, -1), Some(3.0));
        assert_eq!(terrain.height_at_grid(-64, -64), Some(3.0));
        assert_eq!(terrain.height_at_grid(0, 0), None);
    }

    #[test]
    fn bilinear_sampling_interpolates_between_vertices() {
        let size = 64u32;
        let count = (size * size) as usize;
        let mut heights = vec![0.0f32; count];
        heights[1] = 4.0; // sample (1, 0)
        let region = Region::new(size, heights, vec![0; count]).expect("valid region");
        let mut terrain = Terrain::new(1.0, size).expect("valid terrain");
        terrain
            .add_region(RegionLoc { x: 0, z: 0 }, region)
            .expect("region fits");
        assert_eq!(terrain.height_at_world(0.5, 0.0), Some(2.0));
        assert_eq!(terrain.height_at_world(0.25, 0.0), Some(1.0));
    }

    #[test]
    fn rejected_region_add_leaves_the_terrain_unchanged() {
        let mut terrain = Terrain::new(1.0, 64).expect("valid terrain");
        let loc = RegionLoc { x: 0, z: 0 };
        terrain
            .add_region(loc, flat_region(64, 0.0))
            .expect("region fits");
        let err = terrain.add_region(loc, flat_region(64, 1.0)).unwrap_err();
        assert_eq!(err, TerrainError::DuplicateRegion { loc });
        assert_eq!(terrain.height_at_grid(0, 0), Some(0.0));
    }
}
