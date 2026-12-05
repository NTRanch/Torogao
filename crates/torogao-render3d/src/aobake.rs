//! Baked contact AO (Vulkan Video/RT review item B3,
//! GAP-BUILD verdict): the B1 estimator, baked inside
//! the estate's own tooling against the artefact's
//! actual geometry at its authored parameter state,
//! with the fixed direction table as the sample
//! pattern (deterministic — no seeds, no RNG), output
//! as a texture the unchanged raster runtime consumes.
//! Cycles stays the host for reference stills; this is
//! the per-derivation bake that must be automatic to
//! not become lock-step (the review's estate fit).
//!
//! Shape, following the crate's standing split: this
//! module is API-agnostic. It owns the UV rasterizer
//! (texel -> surface point + normal), the bake grid,
//! and the CPU bake (the B1 CPU reference over the
//! grid). The GPU bake is the same grid fed through
//! the backend's standalone ray-query pass
//! (`RenderBackend::ao_occlusion`), so bake and
//! runtime share one estimator and one direction
//! table — the table is data, not a second
//! implementation.
//!
//! What is baked is **occlusion** in 0..=1, exactly
//! the B1 quantity: the shade-time factor
//! `1 - strength * occlusion` stays a live uniform,
//! so a baked asset does not freeze strength. The PNG
//! the bin writes stores the ambient factor at
//! strength 1 (`1 - occlusion`) so it diffs directly
//! against a Cycles AO bake, which uses the same
//! convention (white = unoccluded).
//!
//! Determinism: triangles claim texels in index
//! order, last claim wins (a mirrored/overlapping UV
//! island is therefore deterministic, and the
//! multi-claim count is reported, never hidden). The
//! GPU pass is twin-bake hash-stable on one adapter
//! (gated by the bin); the CPU bake is exact by
//! construction.
//!
//! Named limits of this rung:
//! - One mesh per bake, against the whole model's
//!   triangle soup as occluders (cross-mesh occlusion
//!   included — hair and outfit ground the body).
//!   Baking every mesh of a model in one call is a
//!   follow-on loop over this surface, not a
//!   different mechanism.
//! - Bind pose, default morph weights: the artefact's
//!   authored parameter state, the same state the B1
//!   fixture gate renders.
//! - The bake space is a named UV-set choice
//!   (`texel_grid_set`; the bake bin's `--uv-set`):
//!   set 0 — the paint projection — is the default
//!   (the B1/B3 controls bake on it). Set 1 is the
//!   authored lightmap atlas only on B3-era
//!   artefacts, where `lightmapuv` authored it at
//!   its default target set; on finished artefacts
//!   and pins set 1 is the pin's toon data UV, not
//!   a lightmap. Set 2 is the finish lightmap set,
//!   authored append-only by `lightmapuv` at
//!   `--target-set 2` — the finish route's bake
//!   space (see the bake bin's header for the
//!   finish cross-check recipe).

use crate::contactao::{AoSettings, Triangle, occlusion_cpu_batch};
use crate::error::RenderError;
use crate::model::Mesh;

/// Bake texture sizes the rasterizer supports
/// (bounded work: the grid is at most 1024x1024
/// texels, under the standalone-pass point bound).
pub const BAKE_SIZE_CHOICES: [u32; 4] = [128, 256, 512, 1024];

/// One bake grid: per-texel surface samples in UV
/// space, row-major with row 0 at v = 1 (image
/// order, so the grid writes to a PNG directly).
#[derive(Debug, Clone)]
pub struct BakeGrid {
    /// Grid edge length in texels.
    pub size: u32,
    /// Per-texel sample: `Some((point, normal))` for
    /// texels a triangle claims, `None` for
    /// background.
    pub samples: Vec<Option<([f32; 3], [f32; 3])>>,
    /// Texels claimed by more than one triangle
    /// (overlapping UV islands): the count is part
    /// of the bake record.
    pub multi_claimed: usize,
}

/// Rasterize a mesh's UV set 0 into a bake grid:
/// for each triangle in index order, every texel
/// whose centre falls inside the UV triangle gets
/// the barycentric-interpolated position and
/// (renormalized) normal. Later triangles overwrite
/// earlier claims.
pub fn texel_grid(mesh: &Mesh, size: u32) -> Result<BakeGrid, RenderError> {
    texel_grid_set(mesh, size, 0)
}

/// Rasterize a mesh's named UV set into a bake
/// grid (the bake-space choice): set 0 is the paint
/// projection; set 1 is the authored lightmap atlas
/// on B3-era artefacts and the pin toon data UV on
/// finished artefacts; set 2 is the finish lightmap
/// set on finished artefacts (the GAP-4 planar
/// projection slot in the shader path). A set the
/// mesh does not carry refuses by name.
pub fn texel_grid_set(mesh: &Mesh, size: u32, uv_set: usize) -> Result<BakeGrid, RenderError> {
    if !BAKE_SIZE_CHOICES.contains(&size) {
        return Err(RenderError::Document(format!(
            "bake size {size} not one of {BAKE_SIZE_CHOICES:?}"
        )));
    }
    let uvs: &[[f32; 2]] = match uv_set {
        0 => &mesh.texcoord0,
        1 if mesh.has_texcoord1 => &mesh.texcoord1,
        2 if mesh.has_texcoord2 => &mesh.texcoord2,
        _ => {
            return Err(RenderError::Document(format!(
                "bake mesh {} carries no UV set {uv_set}",
                mesh.name
            )));
        }
    };
    if uvs.len() != mesh.positions.len() {
        return Err(RenderError::Document(format!(
            "bake mesh {} UV set {uv_set} has {} uvs for {} positions",
            mesh.name,
            uvs.len(),
            mesh.positions.len()
        )));
    }
    let n = (size * size) as usize;
    let mut samples: Vec<Option<([f32; 3], [f32; 3])>> = vec![None; n];
    let mut claims = vec![0_u32; n];
    let inv = 1.0 / f64::from(size);
    for tri in mesh.indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let uv = [uvs[i0], uvs[i1], uvs[i2]];
        let min_u = uv.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_u = uv.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_v = uv.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_v = uv.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        // Texel ranges whose centres can fall in the
        // bounding box. Row 0 is v = 1 (image order):
        // row r covers v in [1 - (r+1)/size, 1 - r/size].
        let x0 = ((min_u as f64 * f64::from(size)).floor() as i64).max(0);
        let x1 = ((max_u as f64 * f64::from(size)).ceil() as i64).min(i64::from(size) - 1);
        let y0 = (((1.0 - max_v as f64) * f64::from(size)).floor() as i64).max(0);
        let y1 = (((1.0 - min_v as f64) * f64::from(size)).ceil() as i64).min(i64::from(size) - 1);
        if x0 > x1 || y0 > y1 {
            continue;
        }
        let (a, b, c) = (
            [f64::from(uv[0][0]), f64::from(uv[0][1])],
            [f64::from(uv[1][0]), f64::from(uv[1][1])],
            [f64::from(uv[2][0]), f64::from(uv[2][1])],
        );
        let denom = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if denom.abs() < 1e-15 {
            continue; // Degenerate UV triangle claims nothing.
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let u = (f64::from(x as u32) + 0.5) * inv;
                let v = 1.0 - (f64::from(y as u32) + 0.5) * inv;
                let w0 = ((b[1] - c[1]) * (u - c[0]) + (c[0] - b[0]) * (v - c[1])) / denom;
                let w1 = ((c[1] - a[1]) * (u - c[0]) + (a[0] - c[0]) * (v - c[1])) / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                    continue;
                }
                let idx = (y as u32 * size + x as u32) as usize;
                let pos = mesh.positions[i0];
                let pos1 = mesh.positions[i1];
                let pos2 = mesh.positions[i2];
                let point = [
                    (w0 * f64::from(pos[0]) + w1 * f64::from(pos1[0]) + w2 * f64::from(pos2[0]))
                        as f32,
                    (w0 * f64::from(pos[1]) + w1 * f64::from(pos1[1]) + w2 * f64::from(pos2[1]))
                        as f32,
                    (w0 * f64::from(pos[2]) + w1 * f64::from(pos1[2]) + w2 * f64::from(pos2[2]))
                        as f32,
                ];
                let n0 = mesh.normals[i0];
                let n1 = mesh.normals[i1];
                let n2 = mesh.normals[i2];
                let mut normal = [
                    (w0 * f64::from(n0[0]) + w1 * f64::from(n1[0]) + w2 * f64::from(n2[0]))
                        as f32,
                    (w0 * f64::from(n0[1]) + w1 * f64::from(n1[1]) + w2 * f64::from(n2[1]))
                        as f32,
                    (w0 * f64::from(n0[2]) + w1 * f64::from(n1[2]) + w2 * f64::from(n2[2]))
                        as f32,
                ];
                let len = (normal[0] * normal[0]
                    + normal[1] * normal[1]
                    + normal[2] * normal[2])
                    .sqrt();
                if len < 1e-9 {
                    continue; // Opposing normals cancel: no surface here.
                }
                normal = [normal[0] / len, normal[1] / len, normal[2] / len];
                claims[idx] += 1;
                samples[idx] = Some((point, normal));
            }
        }
    }
    let multi_claimed = claims.iter().filter(|&&c| c > 1).count();
    Ok(BakeGrid {
        size,
        samples,
        multi_claimed,
    })
}

/// The covered samples of a grid as the flat
/// (point, normal) list the integrators consume,
/// plus the texel index of each (for scattering
/// results back into the grid).
pub fn covered_samples(grid: &BakeGrid) -> (Vec<([f32; 3], [f32; 3])>, Vec<usize>) {
    let mut points = Vec::new();
    let mut indices = Vec::new();
    for (i, s) in grid.samples.iter().enumerate() {
        if let Some(pn) = s {
            points.push(*pn);
            indices.push(i);
        }
    }
    (points, indices)
}

/// Scatter flat occlusion values back into a grid
/// (background texels stay 0.0).
pub fn scatter(grid: &BakeGrid, indices: &[usize], values: &[f32]) -> Vec<f32> {
    assert_eq!(indices.len(), values.len(), "scatter length mismatch");
    let mut out = vec![0.0_f32; grid.samples.len()];
    for (k, &texel) in indices.iter().enumerate() {
        out[texel] = values[k];
    }
    out
}

/// CPU bake: the B1 CPU reference over the grid.
/// Exact, and the cross-check for the GPU bake on
/// sampled texels (a full character grid at full
/// triangle count is minutes of f64 work; the bin
/// gates the GPU bake against this on a subset and
/// against the planted control in full).
pub fn bake_cpu(
    triangles: &[Triangle],
    grid: &BakeGrid,
    settings: &AoSettings,
) -> Result<Vec<f32>, RenderError> {
    let (points, indices) = covered_samples(grid);
    let values = occlusion_cpu_batch(triangles, &points, settings)?;
    Ok(scatter(grid, &indices, &values))
}

/// The bake's PNG form: grayscale ambient factor at
/// strength 1 (`1 - occlusion`), background texels
/// at full brightness (factor 1 — neutral where the
/// mesh has no surface). RGBA, matching the crate's
/// image type.
pub fn factor_rgba(grid: &BakeGrid, occlusion: &[f32]) -> Vec<u8> {
    assert_eq!(occlusion.len(), grid.samples.len(), "factor grid mismatch");
    let mut out = vec![0_u8; occlusion.len() * 4];
    for (i, &occ) in occlusion.iter().enumerate() {
        let factor = if grid.samples[i].is_some() {
            1.0 - occ
        } else {
            1.0
        };
        let byte = (factor.clamp(0.0, 1.0) * 255.0).round() as u8;
        out[i * 4] = byte;
        out[i * 4 + 1] = byte;
        out[i * 4 + 2] = byte;
        out[i * 4 + 3] = 255;
    }
    out
}

/// Hash of the raw occlusion grid (f32 bits, texel
/// order): the twin-bake determinism gate compares
/// this, not the quantized PNG.
pub fn grid_hash(occlusion: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(occlusion.len() * 4);
    for &o in occlusion {
        bytes.extend_from_slice(&o.to_bits().to_le_bytes());
    }
    crate::compare::sha256_hex(&bytes)
}

/// The planted bake control: the B1 control scene
/// as a UV-mapped mesh. Each scene triangle gets
/// its own cell of an 8-wide UV grid (inset so
/// cell-centre texels are unambiguous), so the bake
/// of this mesh must reproduce the scene's planted
/// expectations texel-for-texel: the grounded box's
/// underside cells saturate, the floating box's
/// underside cells stay exactly 0.
pub fn control_bake_mesh() -> (Mesh, Vec<Triangle>) {
    let (triangles, _points) = crate::contactao::control_scene();
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut texcoord0: Vec<[f32; 2]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for (k, tri) in triangles.iter().enumerate() {
        let e1 = [
            tri[1][0] - tri[0][0],
            tri[1][1] - tri[0][1],
            tri[1][2] - tri[0][2],
        ];
        let e2 = [
            tri[2][0] - tri[0][0],
            tri[2][1] - tri[0][1],
            tri[2][2] - tri[0][2],
        ];
        let mut n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(len > 1e-12, "control triangle {k} is degenerate");
        n = [n[0] / len, n[1] / len, n[2] / len];
        let cell_x = (k % 8) as f32;
        let cell_y = (k / 8) as f32;
        // Cell corners inset by 5% of the cell; the
        // triangle's own shape inside its cell does
        // not matter — only that its centre texels
        // interpolate this face's plane.
        let inset = 0.05 / 8.0;
        let u0 = cell_x / 8.0 + inset;
        let u1 = (cell_x + 1.0) / 8.0 - inset;
        let v0 = cell_y / 8.0 + inset;
        let v1 = (cell_y + 1.0) / 8.0 - inset;
        let uvs = [[u0, v0], [u1, v0], [u0, v1]];
        for (j, corner) in tri.iter().enumerate() {
            positions.push(*corner);
            normals.push(n);
            texcoord0.push(uvs[j]);
            indices.push((k * 3 + j) as u32);
        }
    }
    let count = positions.len();
    let mesh = Mesh {
        name: "bake-control".to_string(),
        node: 0,
        material: 0,
        positions,
        normals,
        color0: vec![[0.0; 4]; count],
        color1: vec![[0.0; 4]; count],
        has_color1: false,
        texcoord0,
        texcoord1: vec![[0.0; 2]; count],
        has_texcoord1: false,
        texcoord2: vec![[0.0; 2]; count],
        has_texcoord2: false,
        toon_normal: vec![[0.0; 4]; count],
        has_toon_normal: false,
        outline_normal: vec![[0.0; 3]; count],
        control: vec![crate::bakeset::NEUTRAL_CONTROL; count],
        has_control: false,
        joints: vec![[0; 4]; count],
        weights: vec![[0.0; 4]; count],
        indices,
        targets: Vec::new(),
        target_names: Vec::new(),
        default_weights: Vec::new(),
    };
    (mesh, triangles)
}

/// Texel index of the sample point of control
/// cell `k` in a grid of the given size: the texel
/// nearest the cell triangle's UV centroid
/// (cell-local (0.35, 0.35) — the inscribed triangle
/// covers only half its cell, so the cell centre
/// itself falls outside it). Grid row 0 is v = 1;
/// cell row 0 sits at low v.
pub fn control_cell_centre(size: u32, k: usize) -> usize {
    let u = ((k % 8) as f64 + 0.35) / 8.0;
    let v = ((k / 8) as f64 + 0.35) / 8.0;
    let x = (u * f64::from(size) - 0.5).floor() as u32;
    let row = ((1.0 - v) * f64::from(size) - 0.5).floor() as u32;
    (row * size + x) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contactao::AoSettings;

    fn settings() -> AoSettings {
        AoSettings {
            enabled: true,
            ..AoSettings::default()
        }
    }

    #[test]
    fn control_bake_reproduces_planted_expectations() {
        let (mesh, triangles) = control_bake_mesh();
        let grid = texel_grid(&mesh, 256).expect("grid");
        let occlusion = bake_cpu(&triangles, &grid, &settings()).expect("bake");
        // Grounded box underside = scene triangles
        // 2, 3 (plane 0-1, then the grounded box's
        // bottom quad): must saturate.
        for k in [2_usize, 3] {
            let texel = control_cell_centre(256, k);
            assert_eq!(occlusion[texel], 1.0, "cell {k} must saturate");
        }
        // Floating box underside = triangles 14, 15:
        // beyond the radius, exactly 0.
        for k in [14_usize, 15] {
            let texel = control_cell_centre(256, k);
            assert_eq!(occlusion[texel], 0.0, "cell {k} must stay 0");
        }
    }

    #[test]
    fn bake_size_is_bounded() {
        let (mesh, _t) = control_bake_mesh();
        assert!(texel_grid(&mesh, 100).is_err());
        assert!(texel_grid(&mesh, 128).is_ok());
    }

    #[test]
    fn factor_form_is_neutral_on_background() {
        let (mesh, triangles) = control_bake_mesh();
        let grid = texel_grid(&mesh, 128).expect("grid");
        let occlusion = bake_cpu(&triangles, &grid, &settings()).expect("bake");
        let rgba = factor_rgba(&grid, &occlusion);
        // A texel far from every cell (bottom-right
        // corner region past the 26 cells) is
        // background: full brightness.
        let corner = ((127 * 128 + 127) * 4) as usize;
        assert_eq!(rgba[corner], 255);
    }
}
