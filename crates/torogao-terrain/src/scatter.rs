//! Seeded foliage instancing: procedural placement in, frozen
//! transform list out (`terrain-instance-list/1`).
//!
//! The studied design stores editor-placed instances per region,
//! grouped by 32 m cells (DESIGN.md §4); this crate carries the
//! output model — per-cell frozen transform lists — and replaces
//! the brush with a deterministic generator (DESIGN.md §6):
//! candidates are produced per cell from an integer hash RNG keyed
//! by `(seed, cell, candidate, stream)`, so the result is
//! independent of iteration order and identical on every run.
//!
//! A candidate is accepted iff the terrain has a height at its
//! position, the height is within the parameter range, the slope
//! is within the parameter maximum, its control sample is not a
//! hole, and its base texture id is in the parameter mask.

use crate::control;
use crate::data::Terrain;
use crate::error::TerrainError;
use crate::{CANDIDATES_PER_CELL_MAX, CELL_SIZE_M, INSTANCES_MAX};

/// Placement parameters for one [`scatter`] call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScatterParams {
    /// Seed of record; identical seeds reproduce identical lists.
    pub seed: u64,
    /// Asset identifier stamped onto every emitted instance.
    pub asset_id: u32,
    /// Candidates generated per 32 m cell, 1..=[`CANDIDATES_PER_CELL_MAX`].
    pub candidates_per_cell: u32,
    /// Accepted height range in metres (inclusive).
    pub height_min_m: f32,
    /// See `height_min_m`.
    pub height_max_m: f32,
    /// Maximum accepted slope in radians from horizontal-up,
    /// within `[0, pi/2]`.
    pub slope_max_rad: f32,
    /// Bit `n` set accepts samples whose base texture id is `n`.
    pub base_texture_mask: u32,
    /// Scale range for emitted instances; `0 < min <= max`.
    pub scale_min: f32,
    /// See `scale_min`.
    pub scale_max: f32,
}

/// One placed instance: a frozen transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    /// The asset this transform places.
    pub asset_id: u32,
    /// World position in metres; `y` is the terrain height there.
    pub position: [f32; 3],
    /// Rotation about the vertical axis, radians.
    pub rotation_y_rad: f32,
    /// Uniform scale.
    pub scale: f32,
}

/// A frozen instance list: the output of [`scatter`], in canonical
/// order (cell row, cell column, candidate index).
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceList {
    /// The seed that produced this list.
    pub seed: u64,
    /// The placed instances.
    pub instances: Vec<Instance>,
}

impl InstanceList {
    /// Canonical byte serialization (seed, count, then per
    /// instance: asset id, position bits, rotation bits, scale
    /// bits; little-endian). Byte equality is list equality.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.instances.len() * 24);
        out.extend_from_slice(&self.seed.to_le_bytes());
        out.extend_from_slice(&(self.instances.len() as u64).to_le_bytes());
        for instance in &self.instances {
            out.extend_from_slice(&instance.asset_id.to_le_bytes());
            for component in instance.position {
                out.extend_from_slice(&component.to_bits().to_le_bytes());
            }
            out.extend_from_slice(&instance.rotation_y_rad.to_bits().to_le_bytes());
            out.extend_from_slice(&instance.scale.to_bits().to_le_bytes());
        }
        out
    }
}

/// SplitMix64 finalizer: the integer hash at the core of the
/// placement RNG. Integer-only, so it is identical on every
/// platform.
fn splitmix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// One RNG stream value in `[0, 1)` with 24 bits of granularity,
/// keyed by `(seed, cell, candidate, stream)`.
fn rng_unit(seed: u64, cell_x: i64, cell_z: i64, candidate: u32, stream: u64) -> f32 {
    let mut key = seed ^ stream.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    key = splitmix64(key ^ (cell_x as u64).wrapping_mul(0xd6e8_feb8_6659_fd93));
    key = splitmix64(key ^ (cell_z as u64).wrapping_mul(0xa5a3_59ac_2a34_7c31));
    key = splitmix64(key ^ u64::from(candidate).wrapping_mul(0x8cb9_2c2d_5e9f_6a17));
    let bits = (key >> 40) as u32; // top 24 bits
    bits as f32 * (1.0 / 16_777_216.0)
}

fn invalid(reason: &'static str) -> TerrainError {
    TerrainError::InvalidScatterParams { reason }
}

fn validate(params: &ScatterParams) -> Result<(), TerrainError> {
    if params.candidates_per_cell == 0 || params.candidates_per_cell > CANDIDATES_PER_CELL_MAX {
        return Err(invalid(
            "candidates_per_cell outside 1..=CANDIDATES_PER_CELL_MAX",
        ));
    }
    if !params.height_min_m.is_finite() || !params.height_max_m.is_finite() {
        return Err(invalid("height range must be finite"));
    }
    if params.height_min_m > params.height_max_m {
        return Err(invalid("height_min_m exceeds height_max_m"));
    }
    if !params.slope_max_rad.is_finite()
        || params.slope_max_rad < 0.0
        || params.slope_max_rad > core::f32::consts::FRAC_PI_2
    {
        return Err(invalid("slope_max_rad outside [0, pi/2]"));
    }
    if !params.scale_min.is_finite() || !params.scale_max.is_finite() {
        return Err(invalid("scale range must be finite"));
    }
    if params.scale_min <= 0.0 || params.scale_min > params.scale_max {
        return Err(invalid("scale range must satisfy 0 < min <= max"));
    }
    Ok(())
}

/// Terrain slope (radians) at a world position by central
/// differences of the bilinear height field; `None` where the
/// height field is not fully sampled around the position.
fn slope_at(terrain: &Terrain, x_m: f32, z_m: f32) -> Option<f32> {
    let step = terrain.vertex_spacing_m();
    let east = terrain.height_at_world(x_m + step, z_m)?;
    let west = terrain.height_at_world(x_m - step, z_m)?;
    let south = terrain.height_at_world(x_m, z_m + step)?;
    let north = terrain.height_at_world(x_m, z_m - step)?;
    let dhdx = (east - west) / (2.0 * step);
    let dhdz = (south - north) / (2.0 * step);
    Some((dhdx * dhdx + dhdz * dhdz).sqrt().atan())
}

/// Generate the frozen instance list for `params` over `terrain`.
///
/// Cells are visited in canonical order over the terrain's world
/// extent; within a cell, candidates in index order; accepted
/// candidates are emitted in visit order, which is the list's
/// canonical order. An empty terrain yields an empty list.
///
/// # Errors
/// [`TerrainError::InvalidScatterParams`] for inconsistent
/// parameters; [`TerrainError::TooManyInstances`] if acceptance
/// would exceed [`INSTANCES_MAX`] (no partial list is returned).
pub fn scatter(terrain: &Terrain, params: &ScatterParams) -> Result<InstanceList, TerrainError> {
    validate(params)?;
    let mut instances: Vec<Instance> = Vec::new();
    let Some((min_x, min_z, max_x, max_z)) = terrain.world_extent_m() else {
        return Ok(InstanceList {
            seed: params.seed,
            instances,
        });
    };
    let cell = CELL_SIZE_M;
    let cell_x_first = (min_x / cell).floor() as i64;
    let cell_x_last = (max_x / cell).floor() as i64;
    let cell_z_first = (min_z / cell).floor() as i64;
    let cell_z_last = (max_z / cell).floor() as i64;
    for cell_z in cell_z_first..=cell_z_last {
        for cell_x in cell_x_first..=cell_x_last {
            for candidate in 0..params.candidates_per_cell {
                let x_m =
                    (cell_x as f32 + rng_unit(params.seed, cell_x, cell_z, candidate, 0)) * cell;
                let z_m =
                    (cell_z as f32 + rng_unit(params.seed, cell_x, cell_z, candidate, 1)) * cell;
                if let Some(instance) =
                    place_candidate(terrain, params, cell_x, cell_z, candidate, x_m, z_m)
                {
                    if instances.len() >= INSTANCES_MAX {
                        return Err(TerrainError::TooManyInstances { max: INSTANCES_MAX });
                    }
                    instances.push(instance);
                }
            }
        }
    }
    Ok(InstanceList {
        seed: params.seed,
        instances,
    })
}

/// Evaluate one candidate; `None` rejects it (any filter).
fn place_candidate(
    terrain: &Terrain,
    params: &ScatterParams,
    cell_x: i64,
    cell_z: i64,
    candidate: u32,
    x_m: f32,
    z_m: f32,
) -> Option<Instance> {
    let height = terrain.height_at_world(x_m, z_m)?;
    if height < params.height_min_m || height > params.height_max_m {
        return None;
    }
    let slope = slope_at(terrain, x_m, z_m)?;
    if slope > params.slope_max_rad {
        return None;
    }
    // Nearest grid sample carries the control word for the filter.
    let spacing = terrain.vertex_spacing_m();
    let gx = (x_m / spacing).round() as i64;
    let gz = (z_m / spacing).round() as i64;
    let word = terrain.control_at_grid(gx, gz)?;
    if control::is_hole(word) {
        return None;
    }
    if params.base_texture_mask & (1u32 << control::base_texture(word)) == 0 {
        return None;
    }
    let rotation_y_rad =
        rng_unit(params.seed, cell_x, cell_z, candidate, 2) * core::f32::consts::TAU;
    let scale_unit = rng_unit(params.seed, cell_x, cell_z, candidate, 3);
    let scale = params.scale_min + scale_unit * (params.scale_max - params.scale_min);
    Some(Instance {
        asset_id: params.asset_id,
        position: [x_m, height, z_m],
        rotation_y_rad,
        scale,
    })
}

#[cfg(test)]
mod tests {
    use super::{ScatterParams, scatter};
    use crate::data::{Region, RegionLoc, Terrain};

    fn params() -> ScatterParams {
        ScatterParams {
            seed: 42,
            asset_id: 7,
            candidates_per_cell: 4,
            height_min_m: -1.0,
            height_max_m: 1.0,
            slope_max_rad: core::f32::consts::FRAC_PI_2,
            base_texture_mask: u32::MAX,
            scale_min: 0.5,
            scale_max: 1.5,
        }
    }

    fn flat_terrain(size: u32, height: f32) -> Terrain {
        let count = (size * size) as usize;
        let region = Region::new(size, vec![height; count], vec![0; count]).expect("valid region");
        let mut terrain = Terrain::new(1.0, size).expect("valid terrain");
        terrain
            .add_region(RegionLoc { x: 0, z: 0 }, region)
            .expect("region fits");
        terrain
    }

    #[test]
    fn flat_terrain_accepts_a_deterministic_count() {
        // Region 64x64 m at spacing 1: world extent 0..=64 on both
        // axes -> cells (0..=2)^2 = 9 cells, but candidates land in
        // [cell*32, cell*32+32) so only cells 0 and 1 hold terrain
        // on each axis; edge cells' candidates fall outside the
        // sampled height field except the exact border column,
        // which has no eastern neighbour and is rejected by the
        // slope stencil. The exact accepted count is whatever the
        // filters produce -- the contract under test is that two
        // runs agree byte for byte.
        let terrain = flat_terrain(64, 0.0);
        let a = scatter(&terrain, &params()).expect("scatter runs");
        let b = scatter(&terrain, &params()).expect("scatter runs");
        assert_eq!(a.to_bytes(), b.to_bytes());
        assert!(!a.instances.is_empty());
        assert!(a.instances.iter().all(|i| i.position[1] == 0.0));
        assert!(a.instances.iter().all(|i| (0.5..=1.5).contains(&i.scale)));
    }

    #[test]
    fn empty_terrain_scatters_to_an_empty_list() {
        let terrain = Terrain::new(1.0, 64).expect("valid terrain");
        let list = scatter(&terrain, &params()).expect("scatter runs");
        assert!(list.instances.is_empty());
    }

    #[test]
    fn invalid_parameters_are_refused() {
        let terrain = flat_terrain(64, 0.0);
        let mut bad = params();
        bad.candidates_per_cell = 0;
        assert!(scatter(&terrain, &bad).is_err());
        let mut bad = params();
        bad.height_min_m = 2.0;
        bad.height_max_m = 1.0;
        assert!(scatter(&terrain, &bad).is_err());
    }
}
