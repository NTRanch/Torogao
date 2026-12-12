//! The mesher: one region at one LOD, baked into a frozen mesh.
//!
//! A pure function of the terrain data — identical data produces
//! byte-identical output ([`Mesh::to_bytes`]). This diverges from
//! the studied GPU clipmap by design (DESIGN.md §6): heights are
//! baked into vertices on the CPU at discrete LOD strides, and
//! each mesh carries a **skirt** (its border ring dropped straight
//! down) so independently produced meshes cannot show cracks
//! along their borders. Border equality between neighbours holds
//! wherever the region owning each border sample is present; at a
//! corner whose diagonal region is absent, each mesh extends from
//! its own edge sample, and the skirt covers the difference.
//!
//! A region mesh spans the closed sample range
//! `[origin, origin + region_size]` on both axes: the far border
//! line is read from the neighbouring region, so at equal LOD two
//! adjacent meshes share their border vertices **bitwise**. Where
//! the neighbour is absent the edge policy is **extend**: the
//! region's own edge line stands in for the missing samples.

use crate::data::{Region, RegionLoc, Terrain};
use crate::error::TerrainError;
use crate::{LOD_MAX, SKIRT_DEPTH_MAX_M, SKIRT_DEPTH_MIN_M};

/// One baked region mesh.
///
/// Vertex order is canonical: grid vertices row-major (`z` rows,
/// `x` within a row), then the skirt ring in perimeter order
/// (north row, east column, south row, west column).
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Cells per side at this mesh's LOD (`region_size / stride`).
    pub cells_per_side: u32,
    /// World-space vertex positions `[x, y, z]` in metres.
    pub positions: Vec<[f32; 3]>,
    /// Per-vertex normals, unit length.
    pub normals: Vec<[f32; 3]>,
    /// Per-vertex control words, sampled at the vertex's grid point.
    pub control: Vec<u32>,
    /// Triangle indices, three per triangle.
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Grid (non-skirt) vertex count for `cells_per_side` cells.
    pub fn grid_vertex_count(cells_per_side: u32) -> usize {
        let side = cells_per_side as usize + 1;
        side * side
    }

    /// Skirt vertex count: the perimeter of the grid has exactly
    /// `4 * cells_per_side` vertices.
    pub fn skirt_vertex_count(cells_per_side: u32) -> usize {
        4 * cells_per_side as usize
    }

    /// Total index count: `6 * cells^2` grid + `24 * cells` skirt.
    pub fn index_count(cells_per_side: u32) -> usize {
        let cells = cells_per_side as usize;
        6 * cells * cells + 24 * cells
    }

    /// Canonical byte serialization: counts, then positions,
    /// normals, control words, and indices, little-endian, floats
    /// as their bit patterns. Two meshes are identical iff their
    /// serializations are byte-equal.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            8 + (self.positions.len() * 12)
                + (self.normals.len() * 12)
                + (self.control.len() * 4)
                + (self.indices.len() * 4),
        );
        out.extend_from_slice(&self.cells_per_side.to_le_bytes());
        out.extend_from_slice(&(self.positions.len() as u32).to_le_bytes());
        for position in &self.positions {
            for component in position {
                out.extend_from_slice(&component.to_bits().to_le_bytes());
            }
        }
        for normal in &self.normals {
            for component in normal {
                out.extend_from_slice(&component.to_bits().to_le_bytes());
            }
        }
        for word in &self.control {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for index in &self.indices {
            out.extend_from_slice(&index.to_le_bytes());
        }
        out
    }
}

/// Which shared border [`check_border_continuity`] compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedEdge {
    /// `a`'s east border against `b`'s west border (`b` is east of `a`).
    EastWest,
    /// `a`'s south border against `b`'s north border (`b` is south of `a`).
    NorthSouth,
}

/// A seam defect found by [`check_border_continuity`].
#[derive(Debug, Clone, PartialEq)]
pub enum SeamFault {
    /// The two borders have different vertex counts (e.g. the
    /// meshes were baked at different LODs).
    CountMismatch {
        /// Vertices on `a`'s border.
        a_count: usize,
        /// Vertices on `b`'s border.
        b_count: usize,
    },
    /// The first border vertex whose position differs bitwise.
    PositionMismatch {
        /// Index along the border, from its start corner.
        index: usize,
        /// `a`'s vertex position.
        a_position: [f32; 3],
        /// `b`'s vertex position.
        b_position: [f32; 3],
    },
}

/// Sample the height at a global grid vertex for meshing region
/// `home_loc`: the exact global sample when its owner exists,
/// otherwise the home region's own edge sample (edge policy
/// **extend**, DESIGN.md §6).
fn sample_height_extend(
    terrain: &Terrain,
    home: &Region,
    home_loc: RegionLoc,
    gx: i64,
    gz: i64,
) -> f32 {
    if let Some(height) = terrain.height_at_grid(gx, gz) {
        return height;
    }
    let size = i64::from(terrain.region_size());
    let lx = (gx - home_loc.origin_gx(terrain.region_size())).clamp(0, size - 1) as usize;
    let lz = (gz - home_loc.origin_gz(terrain.region_size())).clamp(0, size - 1) as usize;
    home.height(lx, lz)
}

/// [`sample_height_extend`] for control words.
fn sample_control_extend(
    terrain: &Terrain,
    home: &Region,
    home_loc: RegionLoc,
    gx: i64,
    gz: i64,
) -> u32 {
    if let Some(word) = terrain.control_at_grid(gx, gz) {
        return word;
    }
    let size = i64::from(terrain.region_size());
    let lx = (gx - home_loc.origin_gx(terrain.region_size())).clamp(0, size - 1) as usize;
    let lz = (gz - home_loc.origin_gz(terrain.region_size())).clamp(0, size - 1) as usize;
    home.control_word(lx, lz)
}

/// Heightfield gradient (dh/dx, dh/dz) in metres per metre at a
/// grid vertex, by central differences over `step` grid units
/// through [`sample_height_extend`].
fn gradient(
    terrain: &Terrain,
    home: &Region,
    home_loc: RegionLoc,
    gx: i64,
    gz: i64,
    step: i64,
    spacing_m: f32,
) -> (f32, f32) {
    let east = sample_height_extend(terrain, home, home_loc, gx + step, gz);
    let west = sample_height_extend(terrain, home, home_loc, gx - step, gz);
    let south = sample_height_extend(terrain, home, home_loc, gx, gz + step);
    let north = sample_height_extend(terrain, home, home_loc, gx, gz - step);
    let run_m = 2.0 * step as f32 * spacing_m;
    ((east - west) / run_m, (south - north) / run_m)
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    debug_assert!(
        length > 0.0,
        "a normal candidate always has a +1 y component"
    );
    [v[0] / length, v[1] / length, v[2] / length]
}

/// Bake the mesh for one region at one LOD.
///
/// Grid vertices cover the region's closed sample range at
/// `stride = 1 << lod` sample steps; the grid is triangulated
/// with alternating diagonals (the studied grid pattern,
/// DESIGN.md §3); a skirt of `skirt_depth_m` hangs from the
/// border ring.
///
/// # Errors
/// [`TerrainError::MissingRegion`] if the region is absent;
/// [`TerrainError::InvalidLod`] above [`LOD_MAX`];
/// [`TerrainError::InvalidSkirtDepth`] outside its bounds.
pub fn mesh_region(
    terrain: &Terrain,
    loc: RegionLoc,
    lod: u32,
    skirt_depth_m: f32,
) -> Result<Mesh, TerrainError> {
    if lod > LOD_MAX {
        return Err(TerrainError::InvalidLod {
            given: lod,
            max: LOD_MAX,
        });
    }
    if !skirt_depth_m.is_finite()
        || skirt_depth_m < SKIRT_DEPTH_MIN_M
        || skirt_depth_m > SKIRT_DEPTH_MAX_M
    {
        return Err(TerrainError::InvalidSkirtDepth {
            given: skirt_depth_m,
        });
    }
    let home = terrain
        .region(loc)
        .ok_or(TerrainError::MissingRegion { loc })?;
    let size = terrain.region_size();
    let stride = 1i64 << lod;
    let cells = size / (stride as u32);
    let side = cells as usize + 1;
    let spacing_m = terrain.vertex_spacing_m();
    let origin_gx = loc.origin_gx(size);
    let origin_gz = loc.origin_gz(size);

    let grid_count = Mesh::grid_vertex_count(cells);
    let skirt_count = Mesh::skirt_vertex_count(cells);
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(grid_count + skirt_count);
    let mut normals: Vec<[f32; 3]> = Vec::with_capacity(grid_count + skirt_count);
    let mut control: Vec<u32> = Vec::with_capacity(grid_count + skirt_count);

    for j in 0..side {
        for i in 0..side {
            let gx = origin_gx + (i as i64) * stride;
            let gz = origin_gz + (j as i64) * stride;
            let height = sample_height_extend(terrain, home, loc, gx, gz);
            positions.push([gx as f32 * spacing_m, height, gz as f32 * spacing_m]);
            let (dhdx, dhdz) = gradient(terrain, home, loc, gx, gz, stride, spacing_m);
            normals.push(normalize3([-dhdx, 1.0, -dhdz]));
            control.push(sample_control_extend(terrain, home, loc, gx, gz));
        }
    }

    let mut indices: Vec<u32> = Vec::with_capacity(Mesh::index_count(cells));
    for j in 0..cells as usize {
        for i in 0..cells as usize {
            let bl = (j * side + i) as u32;
            let br = bl + 1;
            let tl = ((j + 1) * side + i) as u32;
            let tr = tl + 1;
            if (i + j) % 2 == 0 {
                indices.extend_from_slice(&[bl, tl, tr, bl, tr, br]);
            } else {
                indices.extend_from_slice(&[bl, tl, br, tl, tr, br]);
            }
        }
    }

    // The skirt: the border ring duplicated, dropped straight down.
    let perimeter = perimeter_indices(cells);
    debug_assert_eq!(perimeter.len(), skirt_count);
    for &top in &perimeter {
        let mut position = positions[top as usize];
        position[1] -= skirt_depth_m;
        positions.push(position);
        normals.push(normals[top as usize]);
        control.push(control[top as usize]);
    }
    let skirt_start = grid_count as u32;
    for k in 0..perimeter.len() {
        let k_next = (k + 1) % perimeter.len();
        let top_a = perimeter[k];
        let top_b = perimeter[k_next];
        let bot_a = skirt_start + k as u32;
        let bot_b = skirt_start + k_next as u32;
        indices.extend_from_slice(&[top_a, bot_a, top_b, top_b, bot_a, bot_b]);
    }

    debug_assert_eq!(positions.len(), grid_count + skirt_count);
    debug_assert_eq!(indices.len(), Mesh::index_count(cells));
    Ok(Mesh {
        cells_per_side: cells,
        positions,
        normals,
        control,
        indices,
    })
}

/// Border grid-vertex indices in perimeter order: north row west
/// to east, east column, south row east to west, west column.
fn perimeter_indices(cells: u32) -> Vec<u32> {
    let n = cells as usize;
    let side = n + 1;
    let mut out = Vec::with_capacity(4 * n);
    for i in 0..=n {
        out.push(i as u32);
    }
    for j in 1..=n {
        out.push((j * side + n) as u32);
    }
    for i in (0..n).rev() {
        out.push((n * side + i) as u32);
    }
    for j in (1..n).rev() {
        out.push((j * side) as u32);
    }
    out
}

/// Extract one border of a mesh in along-border order.
fn border_positions(mesh: &Mesh, edge: SharedEdge, own_side: bool) -> Vec<[f32; 3]> {
    let n = mesh.cells_per_side as usize;
    let side = n + 1;
    let mut out = Vec::with_capacity(side);
    match (edge, own_side) {
        (SharedEdge::EastWest, true) => {
            for j in 0..=n {
                out.push(mesh.positions[j * side + n]);
            }
        }
        (SharedEdge::EastWest, false) => {
            for j in 0..=n {
                out.push(mesh.positions[j * side]);
            }
        }
        (SharedEdge::NorthSouth, true) => {
            for i in 0..=n {
                out.push(mesh.positions[n * side + i]);
            }
        }
        (SharedEdge::NorthSouth, false) => {
            out.extend_from_slice(&mesh.positions[..=n]);
        }
    }
    out
}

/// Verify that two adjacent region meshes share their border
/// exactly: same vertex count, and every border vertex position
/// bitwise identical, in order.
///
/// `edge` names the adjacency: for [`SharedEdge::EastWest`], `a`
/// is the western mesh and `b` the eastern; for
/// [`SharedEdge::NorthSouth`], `a` is the northern and `b` the
/// southern. A mismatch is a crack in the baked terrain and is
/// reported as a [`SeamFault`], never silently passed.
pub fn check_border_continuity(a: &Mesh, b: &Mesh, edge: SharedEdge) -> Result<(), SeamFault> {
    let a_border = border_positions(a, edge, true);
    let b_border = border_positions(b, edge, false);
    if a_border.len() != b_border.len() {
        return Err(SeamFault::CountMismatch {
            a_count: a_border.len(),
            b_count: b_border.len(),
        });
    }
    for (index, (a_position, b_position)) in a_border.iter().zip(b_border.iter()).enumerate() {
        let differs = a_position
            .iter()
            .zip(b_position.iter())
            .any(|(x, y)| x.to_bits() != y.to_bits());
        if differs {
            return Err(SeamFault::PositionMismatch {
                index,
                a_position: *a_position,
                b_position: *b_position,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Mesh, mesh_region};
    use crate::data::{Region, RegionLoc, Terrain};

    fn terrain_with(heights: Vec<f32>, size: u32) -> Terrain {
        let count = (size * size) as usize;
        let region = Region::new(size, heights, vec![0; count]).expect("valid region");
        let mut terrain = Terrain::new(1.0, size).expect("valid terrain");
        terrain
            .add_region(RegionLoc { x: 0, z: 0 }, region)
            .expect("region fits");
        terrain
    }

    #[test]
    fn flat_region_meshes_to_the_closed_form_counts() {
        let size = 64u32;
        let terrain = terrain_with(vec![0.0; (size * size) as usize], size);
        let mesh = mesh_region(&terrain, RegionLoc { x: 0, z: 0 }, 0, 1.0).expect("mesh bakes");
        assert_eq!(
            mesh.positions.len(),
            Mesh::grid_vertex_count(64) + Mesh::skirt_vertex_count(64)
        );
        assert_eq!(mesh.indices.len(), Mesh::index_count(64));
        assert!(mesh.positions.iter().all(|p| p[1] == 0.0 || p[1] == -1.0));
    }

    #[test]
    fn meshing_is_deterministic() {
        let size = 64u32;
        let heights: Vec<f32> = (0..(size * size)).map(|i| (i % 97) as f32 * 0.25).collect();
        let terrain = terrain_with(heights, size);
        let a = mesh_region(&terrain, RegionLoc { x: 0, z: 0 }, 1, 2.0).expect("mesh bakes");
        let b = mesh_region(&terrain, RegionLoc { x: 0, z: 0 }, 1, 2.0).expect("mesh bakes");
        assert_eq!(a.to_bytes(), b.to_bytes());
    }

    #[test]
    fn single_region_far_border_extends_the_edge_line() {
        // With no eastern neighbour, the east border line repeats
        // the region's own last column (edge policy: extend).
        let size = 64u32;
        let mut heights = vec![0.0f32; (size * size) as usize];
        for z in 0..size as usize {
            heights[z * size as usize + (size as usize - 1)] = 7.0;
        }
        let terrain = terrain_with(heights, size);
        let mesh = mesh_region(&terrain, RegionLoc { x: 0, z: 0 }, 0, 1.0).expect("mesh bakes");
        let side = size as usize + 1;
        for j in 0..side {
            assert_eq!(mesh.positions[j * side + size as usize][1], 7.0);
        }
    }
}
