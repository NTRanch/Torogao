//! The `layerset/1` package: geometry computation (observed
//! regions, completion regions), the deterministic compile,
//! and the measured verification gates. `compile` runs the
//! same verify code path as the standalone `verify` verb on
//! the package it just wrote, and refuses by name if any gate
//! fails.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

use image::{ImageBuffer, Luma, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::raster::{Mask, load_mask_grid, rasterize_shapes, threshold};
use crate::spec::{CompletionPolicy, DecompSpec, LayerClass, LayerSpec, Shape};
use crate::{Refusal, Result, read_file, refuse, sha256_hex, write_file};

pub const PACKAGE_FORMAT: &str = "layerset/1";
pub const VERTEX_CAP: usize = 32_767;

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

/// Per-layer raster geometry, computed from the spec and the
/// source. All grids are canvas-sized.
pub struct LayerGeom {
    pub footprint: Mask,
    /// Effective alpha value inside the footprint (0 outside).
    pub alpha: Vec<u8>,
    pub grown: Mask,
    pub observed: Mask,
    pub completion_region: Mask,
    pub override_add_px: u64,
    pub override_subtract_px: u64,
}

pub struct Geometry {
    pub layers: Vec<LayerGeom>,
    pub identity_union: Mask,
    pub ignore: Mask,
    pub unclaimed_px: u64,
}

/// Load and decode the spec's source image, checking the
/// pinned hash and (when the spec carries them) the canvas
/// dimensions.
pub fn load_source(spec: &DecompSpec, base_dir: &Path) -> Result<(Vec<u8>, RgbaImage)> {
    let path = base_dir.join(&spec.source.path);
    let bytes = read_file(&path, "source image")?;
    let actual = sha256_hex(&bytes);
    if actual != spec.source.sha256 {
        return refuse(
            "SOURCE_HASH_MISMATCH",
            format!(
                "source {} hashes to {actual}, spec pins {}",
                path.display(),
                spec.source.sha256
            ),
        );
    }
    let img = image::load_from_memory(&bytes)
        .map_err(|e| Refusal(format!("SOURCE_DECODE_FAILED: cannot decode source: {e}")))?
        .to_rgba8();
    if let (Some(w), Some(h)) = (spec.source.width, spec.source.height) {
        if img.width() != w || img.height() != h {
            return refuse(
                "SOURCE_CANVAS_MISMATCH",
                format!(
                    "source is {}x{}, spec declares {w}x{h}",
                    img.width(),
                    img.height()
                ),
            );
        }
    }
    Ok((bytes, img))
}

fn layer_alpha_values(
    layer: &LayerSpec,
    footprint: &Mask,
    w: usize,
    h: usize,
    base_dir: &Path,
) -> Result<Vec<u8>> {
    let mut values = vec![0_u8; w * h];
    let grid = match &layer.alpha {
        None => None,
        Some(alpha) => {
            if let Some(mask) = &alpha.mask {
                Some(load_mask_grid(base_dir, &mask.path, &mask.sha256, w, h)?)
            } else if let Some(shapes) = &alpha.shapes {
                Some(rasterize_shapes(shapes, w, h, base_dir)?)
            } else {
                None
            }
        }
    };
    for i in 0..values.len() {
        if footprint.px[i] {
            values[i] = grid.as_ref().map_or(255, |g| g[i]);
        }
    }
    Ok(values)
}

/// The part of `candidate` reachable from `seed` by
/// 4-connected steps through candidate pixels (the seed
/// itself included where it is also a candidate pixel).
fn keep_connected(candidate: &Mask, seed: &Mask) -> Mask {
    let (w, h) = (candidate.w, candidate.h);
    let mut kept = Mask::new(w, h);
    let mut queue: VecDeque<usize> = VecDeque::new();
    for i in 0..w * h {
        if seed.px[i] && candidate.px[i] {
            kept.px[i] = true;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        for j in neighbours(x, y, w, h) {
            if candidate.px[j] && !kept.px[j] {
                kept.px[j] = true;
                queue.push_back(j);
            }
        }
    }
    kept
}

/// Compute every layer's observed and completion regions.
/// This is the design's section 2 computation, plus the
/// section 3/5 raster-level refusals.
pub fn compute_geometry(
    spec: &DecompSpec,
    source: &RgbaImage,
    base_dir: &Path,
) -> Result<Geometry> {
    let (w, h) = (source.width() as usize, source.height() as usize);
    let n = w * h;
    let src_alpha: Vec<u8> = (0..n).map(|i| source.as_raw()[i * 4 + 3]).collect();

    // Identity union: declared zones plus identity-class
    // footprints.
    let mut identity_union = Mask::new(w, h);
    for zone in &spec.identity_zones {
        let grid = rasterize_shapes(&zone.shapes, w, h, base_dir)?;
        let mask = threshold(&grid, w, h);
        identity_union = identity_union.or(&mask);
    }

    let ignore = {
        let grid = rasterize_shapes(&spec.ignore, w, h, base_dir)?;
        threshold(&grid, w, h)
    };

    // Footprints and alpha first (identity footprints join the
    // union before any completion check).
    let mut footprints: Vec<Mask> = Vec::with_capacity(spec.layers.len());
    let mut alphas: Vec<Vec<u8>> = Vec::with_capacity(spec.layers.len());
    for layer in &spec.layers {
        let grid = rasterize_shapes(&layer.footprint, w, h, base_dir)?;
        let footprint = threshold(&grid, w, h);
        if footprint.count() == 0 {
            return refuse(
                "SPEC_FOOTPRINT_EMPTY",
                format!("layer '{}' footprint rasterizes to zero pixels", layer.id),
            );
        }
        if layer.class == LayerClass::Identity {
            identity_union = identity_union.or(&footprint);
        }
        alphas.push(layer_alpha_values(layer, &footprint, w, h, base_dir)?);
        footprints.push(footprint);
    }

    // Observed regions, front to back. `covered_above[idx]`
    // is the opaque union of the layers above layer idx —
    // margin growth is clipped to it (growth happens *under
    // neighbours*, design section 3), so a grown ring can
    // never sit exposed over a layer below.
    let mut covered = Mask::new(w, h);
    let mut covered_above_rev: Vec<Mask> = Vec::with_capacity(spec.layers.len());
    let mut observed_rev: Vec<Mask> = Vec::with_capacity(spec.layers.len());
    let mut add_px = vec![0_u64; spec.layers.len()];
    let mut sub_px = vec![0_u64; spec.layers.len()];
    for (idx, layer) in spec.layers.iter().enumerate().rev() {
        covered_above_rev.push(covered.clone());
        let footprint = &footprints[idx];
        let mut obs = Mask::new(w, h);
        for i in 0..n {
            obs.px[i] = footprint.px[i] && !covered.px[i] && src_alpha[i] > 0;
        }
        if let Some(over) = &layer.observed_override {
            if !over.add.is_empty() {
                let grid = rasterize_shapes(&over.add, w, h, base_dir)?;
                let add = threshold(&grid, w, h);
                for i in 0..n {
                    if add.px[i] && footprint.px[i] && src_alpha[i] > 0 && !obs.px[i] {
                        obs.px[i] = true;
                        add_px[idx] += 1;
                    }
                }
            }
            if !over.subtract.is_empty() {
                let grid = rasterize_shapes(&over.subtract, w, h, base_dir)?;
                let sub = threshold(&grid, w, h);
                for i in 0..n {
                    if sub.px[i] && obs.px[i] {
                        obs.px[i] = false;
                        sub_px[idx] += 1;
                    }
                }
            }
        }
        // This layer covers what is below it where it is
        // opaque (footprint and alpha == 255).
        for i in 0..n {
            if footprint.px[i] && alphas[idx][i] == 255 {
                covered.px[i] = true;
            }
        }
        observed_rev.push(obs);
    }
    observed_rev.reverse();
    covered_above_rev.reverse();

    let mut layers = Vec::with_capacity(spec.layers.len());
    for (idx, layer) in spec.layers.iter().enumerate() {
        let grown = if layer.margin_px == 0 {
            footprints[idx].clone()
        } else {
            let candidate = footprints[idx]
                .dilate(layer.margin_px as usize)
                .and(&covered_above_rev[idx])
                .or(&footprints[idx]);
            // Growth is the layer's own art extending under a
            // neighbour, so it must stay connected to the
            // footprint through covered pixels. A patch of the
            // clipped ring that no covered path joins to the
            // footprint (say, an unrelated layer above crossing
            // the ring) is not this layer's to complete - and
            // the boundary-diffusion fill could never seed it.
            keep_connected(&candidate, &footprints[idx])
        };
        let completion_region = grown.andnot(&observed_rev[idx]);
        if layer.completion == CompletionPolicy::Routed
            && completion_region.and(&identity_union).count() > 0
        {
            return refuse(
                "COMPLETION_INTERSECTS_IDENTITY_ZONE",
                format!(
                    "routed layer '{}' completion region intersects an identity zone or identity layer",
                    layer.id
                ),
            );
        }
        layers.push(LayerGeom {
            footprint: footprints[idx].clone(),
            alpha: alphas[idx].clone(),
            grown,
            observed: observed_rev[idx].clone(),
            completion_region,
            override_add_px: add_px[idx],
            override_subtract_px: sub_px[idx],
        });
    }

    let mut unclaimed_px = 0_u64;
    for i in 0..n {
        if src_alpha[i] > 0 && !ignore.px[i] && !layers.iter().any(|l| l.observed.px[i]) {
            unclaimed_px += 1;
        }
    }

    Ok(Geometry {
        layers,
        identity_union,
        ignore,
        unclaimed_px,
    })
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceEntry {
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanvasEntry {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtlasEntry {
    pub page: usize,
    pub rect: [usize; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvenanceCounts {
    pub source: u64,
    pub extension: u64,
    pub route: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionState {
    pub policy: CompletionPolicy,
    pub region_px: u64,
    pub state: String,
    pub incomplete_px: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestLayer {
    pub id: String,
    pub group: String,
    pub class: LayerClass,
    pub draw_index: usize,
    pub crop: [usize; 4],
    pub atlas: AtlasEntry,
    pub uv_bounds: [f32; 4],
    pub pivot: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swap_set: Option<String>,
    pub provenance: ProvenanceCounts,
    pub completion: CompletionState,
    pub mesh: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub name: String,
    pub source: SourceEntry,
    pub spec_sha256: String,
    pub canvas: CanvasEntry,
    pub layers: Vec<ManifestLayer>,
}

impl Manifest {
    pub fn load(dir: &Path) -> Result<Manifest> {
        let bytes = read_file(&dir.join("layerset.json"), "package manifest")?;
        serde_json::from_slice(&bytes).map_err(|e| {
            Refusal(format!(
                "PACKAGE_MANIFEST_PARSE: layerset.json does not parse: {e}"
            ))
        })
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut text = serde_json::to_string_pretty(self)
            .map_err(|e| Refusal(format!("PACKAGE_MANIFEST_WRITE: {e}")))?;
        text.push('\n');
        write_file(&dir.join("layerset.json"), text.as_bytes())
    }
}

// ---------------------------------------------------------------------------
// Layer art construction
// ---------------------------------------------------------------------------

/// Boundary-diffusion fill of a completion region, seeded by
/// the layer's observed pixels. Returns a canvas-sized colour
/// grid (RGBA) defined on filled pixels, plus the filled set.
fn diffusion_fill(
    region: &Mask,
    observed: &Mask,
    source: &RgbaImage,
    alpha_values: &[u8],
) -> (Vec<[u8; 4]>, Mask) {
    let (w, h) = (region.w, region.h);
    let raw = source.as_raw();
    let mut filled = Mask::new(w, h);
    let mut colour = vec![[0_u8; 4]; w * h];
    let mut dist = vec![i32::MAX; w * h];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut order: Vec<usize> = Vec::new();
    for i in 0..w * h {
        if !region.px[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let touches = neighbours(x, y, w, h).any(|j| observed.px[j]);
        if touches {
            dist[i] = 1;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        order.push(i);
        let (x, y) = (i % w, i / w);
        for j in neighbours(x, y, w, h) {
            if region.px[j] && dist[j] == i32::MAX {
                dist[j] = dist[i] + 1;
                queue.push_back(j);
            }
        }
    }
    for &i in &order {
        let (x, y) = (i % w, i / w);
        let (mut r, mut g, mut b, mut count) = (0_u32, 0_u32, 0_u32, 0_u32);
        for j in neighbours(x, y, w, h) {
            if observed.px[j] {
                r += u32::from(raw[j * 4]);
                g += u32::from(raw[j * 4 + 1]);
                b += u32::from(raw[j * 4 + 2]);
                count += 1;
            } else if filled.px[j] {
                r += u32::from(colour[j][0]);
                g += u32::from(colour[j][1]);
                b += u32::from(colour[j][2]);
                count += 1;
            }
        }
        if count > 0 {
            let a = if alpha_values[i] > 0 {
                alpha_values[i]
            } else {
                255
            };
            colour[i] = [(r / count) as u8, (g / count) as u8, (b / count) as u8, a];
            filled.set(x, y, true);
        }
    }
    (colour, filled)
}

fn neighbours(x: usize, y: usize, w: usize, h: usize) -> Neighbours {
    Neighbours {
        x,
        y,
        w,
        h,
        step: 0,
    }
}

struct Neighbours {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    step: usize,
}

impl Iterator for Neighbours {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        loop {
            self.step += 1;
            let (dx, dy) = match self.step {
                1 => (-1_i32, 0_i32),
                2 => (1, 0),
                3 => (0, -1),
                4 => (0, 1),
                _ => return None,
            };
            let nx = self.x as i32 + dx;
            let ny = self.y as i32 + dy;
            if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                return Some(ny as usize * self.w + nx as usize);
            }
        }
    }
}

/// One built layer: cropped RGBA, cropped provenance map, and
/// its mesh (UVs filled after atlas placement).
pub struct BuiltLayer {
    pub crop: [usize; 4],
    pub image: RgbaImage,
    pub provenance: ImageBuffer<Luma<u8>, Vec<u8>>,
    pub counts: ProvenanceCounts,
    pub incomplete_px: u64,
}

pub fn build_layer(layer: &LayerSpec, geom: &LayerGeom, source: &RgbaImage) -> Result<BuiltLayer> {
    let crop = geom.grown.bbox().ok_or_else(|| {
        Refusal(format!(
            "SPEC_FOOTPRINT_EMPTY: layer '{}' grown footprint is empty",
            layer.id
        ))
    })?;
    let [cx, cy, cw, ch] = crop;
    let (w, _h) = (source.width() as usize, source.height() as usize);
    let raw = source.as_raw();
    let (fill_colour, filled) = if layer.completion == CompletionPolicy::Extend {
        diffusion_fill(&geom.completion_region, &geom.observed, source, &geom.alpha)
    } else {
        (Vec::new(), Mask::new(w, source.height() as usize))
    };
    let mut image = RgbaImage::new(cw as u32, ch as u32);
    let mut provenance = ImageBuffer::<Luma<u8>, Vec<u8>>::new(cw as u32, ch as u32);
    let mut counts = ProvenanceCounts {
        source: 0,
        extension: 0,
        route: 0,
    };
    let mut incomplete_px = 0_u64;
    for ly in 0..ch {
        for lx in 0..cw {
            let (gx, gy) = (cx + lx, cy + ly);
            let gi = gy * w + gx;
            let out = image.get_pixel_mut(lx as u32, ly as u32);
            if geom.observed.px[gi] {
                let a = ((u32::from(raw[gi * 4 + 3]) * u32::from(geom.alpha[gi])) / 255) as u8;
                *out = Rgba([raw[gi * 4], raw[gi * 4 + 1], raw[gi * 4 + 2], a]);
                provenance.put_pixel(lx as u32, ly as u32, Luma([1]));
                counts.source += 1;
            } else if filled.px[gi] {
                *out = Rgba(fill_colour[gi]);
                provenance.put_pixel(lx as u32, ly as u32, Luma([2]));
                counts.extension += 1;
            } else if geom.completion_region.px[gi] {
                incomplete_px += 1;
            }
        }
    }
    Ok(BuiltLayer {
        crop,
        image,
        provenance,
        counts,
        incomplete_px,
    })
}

// ---------------------------------------------------------------------------
// Atlas + mesh
// ---------------------------------------------------------------------------

pub struct Placement {
    pub page: usize,
    pub x: usize,
    pub y: usize,
}

fn pow2_at_least(v: usize) -> usize {
    let mut p = 1_usize;
    while p < v {
        p *= 2;
    }
    p
}

/// Deterministic shelf packing in draw order (design section
/// 4): page width = smallest power of two >= the widest layer
/// (cap 4096), 2 px padding, no rotation.
pub fn pack_atlas(crops: &[[usize; 4]]) -> Result<(usize, usize, Vec<Placement>, usize)> {
    let widest = crops.iter().map(|c| c[2]).max().unwrap_or(0);
    let tallest = crops.iter().map(|c| c[3]).max().unwrap_or(0);
    if widest > 4096 || tallest > 4096 {
        return refuse(
            "ATLAS_LAYER_TOO_WIDE",
            format!("a layer is {widest}x{tallest}; atlas pages cap at 4096"),
        );
    }
    let page_w = pow2_at_least(widest.max(1));
    let page_h = pow2_at_least(tallest.max(1)).max(page_w);
    let mut placements = Vec::with_capacity(crops.len());
    let mut page = 0_usize;
    let (mut x, mut y, mut shelf_h) = (0_usize, 0_usize, 0_usize);
    for crop in crops {
        let (lw, lh) = (crop[2], crop[3]);
        if x + lw > page_w {
            y += shelf_h + 2;
            x = 0;
            shelf_h = 0;
        }
        if y + lh > page_h {
            page += 1;
            x = 0;
            y = 0;
            shelf_h = 0;
        }
        placements.push(Placement { page, x, y });
        x += lw + 2;
        shelf_h = shelf_h.max(lh);
    }
    Ok((page_w, page_h, placements, page + 1))
}

/// The minimum cell_px whose grid over `crop` fits the vertex
/// cap.
pub fn min_cell_for_cap(crop: [usize; 4], cap: usize) -> usize {
    let mut cell = 1_usize;
    loop {
        let nx = grid_stops(crop[2], cell).len();
        let ny = grid_stops(crop[3], cell).len();
        if nx * ny <= cap || cell >= crop[2].max(crop[3]).max(1) {
            return cell;
        }
        cell += 1;
    }
}

fn grid_stops(len: usize, cell: usize) -> Vec<usize> {
    let mut stops = vec![0_usize];
    let mut v = cell;
    while v < len {
        stops.push(v);
        v += cell;
    }
    if len > 0 {
        stops.push(len);
    }
    stops
}

#[derive(Debug)]
pub struct MeshData {
    pub vertices: Vec<[f32; 2]>,
    pub uvs: Vec<[f32; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

pub fn build_mesh(
    layer: &LayerSpec,
    crop: [usize; 4],
    placement: &Placement,
    page_w: usize,
    page_h: usize,
) -> Result<MeshData> {
    let cell = layer.mesh.cell_px as usize;
    let xs = grid_stops(crop[2], cell);
    let ys = grid_stops(crop[3], cell);
    let (nx, ny) = (xs.len(), ys.len());
    if nx * ny > VERTEX_CAP {
        return refuse(
            "MESH_VERTEX_CAP",
            format!(
                "layer '{}' grid at cell_px {} gives {} vertices, over the {VERTEX_CAP} cap; minimum cell_px is {}",
                layer.id,
                cell,
                nx * ny,
                min_cell_for_cap(crop, VERTEX_CAP)
            ),
        );
    }
    let mut vertices = Vec::with_capacity(nx * ny);
    let mut uvs = Vec::with_capacity(nx * ny);
    for &dy in &ys {
        for &dx in &xs {
            vertices.push([(crop[0] + dx) as f32, (crop[1] + dy) as f32]);
            uvs.push([
                (placement.x + dx) as f32 / page_w as f32,
                (placement.y + dy) as f32 / page_h as f32,
            ]);
        }
    }
    let mut triangles = Vec::with_capacity((nx - 1) * (ny - 1) * 2);
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = (j * nx + i) as u32;
            let b = a + 1;
            let c = a + nx as u32;
            let d = c + 1;
            triangles.push([a, c, b]);
            triangles.push([b, c, d]);
        }
    }
    Ok(MeshData {
        vertices,
        uvs,
        triangles,
    })
}

pub fn mesh_json(layer: &LayerSpec, crop: [usize; 4], mesh: &MeshData) -> Value {
    json!({
        "layer": layer.id,
        "crop": crop,
        "cell_px": layer.mesh.cell_px,
        "pivot": [layer.mesh.pivot[0], layer.mesh.pivot[1]],
        "vertices": mesh.vertices.iter().map(|v| json!([v[0], v[1]])).collect::<Vec<_>>(),
        "uvs": mesh.uvs.iter().map(|v| json!([v[0], v[1]])).collect::<Vec<_>>(),
        "triangles": mesh.triangles.iter().map(|t| json!([t[0], t[1], t[2]])).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// Compositing
// ---------------------------------------------------------------------------

/// Straight-alpha source-over composite of built layers, in
/// draw order, at canvas size.
pub fn composite_layers(
    layers: &[&RgbaImage],
    crops: &[[usize; 4]],
    w: usize,
    h: usize,
) -> RgbaImage {
    let mut acc = vec![[0.0_f32; 4]; w * h];
    for (image, crop) in layers.iter().zip(crops.iter()) {
        let [cx, cy, cw, ch] = *crop;
        let raw = image.as_raw();
        for ly in 0..ch {
            for lx in 0..cw {
                let si = (ly * cw + lx) * 4;
                let sa = f32::from(raw[si + 3]) / 255.0;
                if sa == 0.0 {
                    continue;
                }
                let gi = (cy + ly) * w + (cx + lx);
                let dst = acc[gi];
                let da = dst[3];
                let na = sa + da * (1.0 - sa);
                if na > 0.0 {
                    for c in 0..3 {
                        acc[gi][c] = (f32::from(raw[si + c]) * sa + dst[c] * da * (1.0 - sa)) / na;
                    }
                    acc[gi][3] = na;
                }
            }
        }
    }
    let mut out = RgbaImage::new(w as u32, h as u32);
    for (i, px) in acc.iter().enumerate() {
        out.as_mut()[i * 4] = px[0].round().clamp(0.0, 255.0) as u8;
        out.as_mut()[i * 4 + 1] = px[1].round().clamp(0.0, 255.0) as u8;
        out.as_mut()[i * 4 + 2] = px[2].round().clamp(0.0, 255.0) as u8;
        out.as_mut()[i * 4 + 3] = (px[3] * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    out
}

// ---------------------------------------------------------------------------
// Compile
// ---------------------------------------------------------------------------

fn completion_state(layer: &LayerSpec, geom: &LayerGeom, built: &BuiltLayer) -> CompletionState {
    let region_px = geom.completion_region.count();
    let state = if region_px == 0 {
        "complete"
    } else {
        match layer.completion {
            CompletionPolicy::None => "incomplete",
            CompletionPolicy::Extend => "extended",
            CompletionPolicy::Routed => "awaiting_completion",
        }
    };
    CompletionState {
        policy: layer.completion,
        region_px,
        state: state.to_string(),
        incomplete_px: built.incomplete_px,
    }
}

/// Copy every raster mask the spec references into the
/// package at the same relative path, so the package is
/// self-contained for verify. Mask paths must be relative
/// and stay inside the package.
fn collect_mask_paths(shapes: &[Shape], paths: &mut Vec<String>) {
    for shape in shapes {
        if let Shape::Mask { path, .. } = shape {
            paths.push(path.clone());
        }
    }
}

fn copy_spec_masks(spec: &DecompSpec, spec_dir: &Path, out_dir: &Path) -> Result<()> {
    let mut paths: Vec<String> = Vec::new();
    for zone in &spec.identity_zones {
        collect_mask_paths(&zone.shapes, &mut paths);
    }
    collect_mask_paths(&spec.ignore, &mut paths);
    for layer in &spec.layers {
        collect_mask_paths(&layer.footprint, &mut paths);
        if let Some(alpha) = &layer.alpha {
            if let Some(shapes) = &alpha.shapes {
                collect_mask_paths(shapes, &mut paths);
            }
            if let Some(mask) = &alpha.mask {
                paths.push(mask.path.clone());
            }
        }
        if let Some(over) = &layer.observed_override {
            collect_mask_paths(&over.add, &mut paths);
            collect_mask_paths(&over.subtract, &mut paths);
        }
    }
    paths.sort();
    paths.dedup();
    for rel in paths {
        let path = Path::new(&rel);
        if path.is_absolute() || rel.split('/').any(|part| part == ".." || part.is_empty()) {
            return refuse(
                "SPEC_MASK_PATH",
                format!("mask path '{rel}' must be a plain relative path inside the package"),
            );
        }
        let bytes = read_file(&spec_dir.join(&rel), "spec raster mask")?;
        write_file(&out_dir.join(&rel), &bytes)?;
    }
    Ok(())
}

/// Compile a spec + source into a package directory, then
/// verify the package through the standalone gate path.
/// Returns the verification report.
pub fn compile_package(spec_path: &Path, out_dir: &Path) -> Result<Value> {
    let spec_bytes = read_file(spec_path, "spec")?;
    let spec = DecompSpec::parse(&spec_bytes)?;
    spec.validate()?;
    let spec_dir = spec_path.parent().map_or(Path::new("."), |p| p);
    let (_src_bytes, source) = load_source(&spec, spec_dir)?;
    let (w, h) = (source.width() as usize, source.height() as usize);
    let geometry = compute_geometry(&spec, &source, spec_dir)?;

    // Build layers.
    let mut built: Vec<BuiltLayer> = Vec::with_capacity(spec.layers.len());
    for (layer, geom) in spec.layers.iter().zip(geometry.layers.iter()) {
        built.push(build_layer(layer, geom, &source)?);
    }
    let crops: Vec<[usize; 4]> = built.iter().map(|b| b.crop).collect();
    let (page_w, page_h, placements, page_count) = pack_atlas(&crops)?;

    // Meshes (after placement: UVs are atlas-normalised).
    let mut meshes = Vec::with_capacity(spec.layers.len());
    for (i, layer) in spec.layers.iter().enumerate() {
        meshes.push(build_mesh(layer, crops[i], &placements[i], page_w, page_h)?);
    }

    // Atlas pages.
    let mut pages: Vec<RgbaImage> = (0..page_count)
        .map(|_| RgbaImage::new(page_w as u32, page_h as u32))
        .collect();
    for (i, b) in built.iter().enumerate() {
        let p = &placements[i];
        let page = &mut pages[p.page];
        for ly in 0..b.crop[3] {
            for lx in 0..b.crop[2] {
                let px = *b.image.get_pixel(lx as u32, ly as u32);
                page.put_pixel((p.x + lx) as u32, (p.y + ly) as u32, px);
            }
        }
    }

    // Composite.
    let images: Vec<&RgbaImage> = built.iter().map(|b| &b.image).collect();
    let composite = composite_layers(&images, &crops, w, h);

    // Write the package. The package name derives from the
    // spec (an input), never from the output directory (a
    // destination): same spec + same source must give a
    // byte-identical package in any directory (twin-run gate).
    let name = spec_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "layerset".to_string());
    let mut manifest_layers = Vec::with_capacity(spec.layers.len());
    for (i, layer) in spec.layers.iter().enumerate() {
        let b = &built[i];
        let p = &placements[i];
        let uv_bounds = [
            p.x as f32 / page_w as f32,
            p.y as f32 / page_h as f32,
            (p.x + b.crop[2]) as f32 / page_w as f32,
            (p.y + b.crop[3]) as f32 / page_h as f32,
        ];
        manifest_layers.push(ManifestLayer {
            id: layer.id.clone(),
            group: layer.group.clone(),
            class: layer.class,
            draw_index: i,
            crop: b.crop,
            atlas: AtlasEntry {
                page: p.page,
                rect: [p.x, p.y, b.crop[2], b.crop[3]],
            },
            uv_bounds,
            pivot: layer.mesh.pivot,
            swap_set: layer.swap_set.clone(),
            provenance: b.counts.clone(),
            completion: completion_state(layer, &geometry.layers[i], b),
            mesh: format!("{}.json", layer.id),
        });
        save_rgba(
            &b.image,
            &out_dir.join("layers").join(format!("{}.png", layer.id)),
        )?;
        save_luma(
            &b.provenance,
            &out_dir.join("provenance").join(format!("{}.png", layer.id)),
        )?;
        let mut mesh_text = serde_json::to_string_pretty(&mesh_json(layer, b.crop, &meshes[i]))
            .map_err(|e| Refusal(format!("MESH_WRITE: {e}")))?;
        mesh_text.push('\n');
        write_file(
            &out_dir.join("meshes").join(format!("{}.json", layer.id)),
            mesh_text.as_bytes(),
        )?;
    }
    for (pi, page) in pages.iter().enumerate() {
        save_rgba(page, &out_dir.join(format!("atlas-{pi}.png")))?;
    }
    save_rgba(&composite, &out_dir.join("composite.png"))?;
    write_file(&out_dir.join("spec.json"), &spec_bytes)?;
    copy_spec_masks(&spec, spec_dir, out_dir)?;
    let manifest = Manifest {
        format: PACKAGE_FORMAT.to_string(),
        name,
        source: SourceEntry {
            file: Path::new(&spec.source.path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| spec.source.path.clone()),
            sha256: spec.source.sha256.clone(),
        },
        spec_sha256: spec.spec_sha256.clone(),
        canvas: CanvasEntry {
            width: w as u32,
            height: h as u32,
        },
        layers: manifest_layers,
    };
    manifest.save(out_dir)?;

    let source_path = spec_dir.join(&spec.source.path);
    let report = verify_package(out_dir, &source_path)?;
    if report["pass"].as_bool() != Some(true) {
        let failed = first_failed_gate(&report);
        return refuse("GATE_FAILED", failed);
    }
    Ok(report)
}

fn first_failed_gate(report: &Value) -> String {
    if let Some(gates) = report["gates"].as_object() {
        for (name, gate) in gates {
            if gate["pass"].as_bool() != Some(true) {
                return format!("gate '{name}' failed: {gate}");
            }
        }
    }
    "verification report did not pass".to_string()
}

pub fn save_rgba(image: &RgbaImage, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            Refusal(format!(
                "WRITE_FAILED: cannot create {}: {e}",
                parent.display()
            ))
        })?;
    }
    image
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| {
            Refusal(format!(
                "WRITE_FAILED: cannot write {}: {e}",
                path.display()
            ))
        })
}

pub fn save_luma(image: &ImageBuffer<Luma<u8>, Vec<u8>>, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            Refusal(format!(
                "WRITE_FAILED: cannot create {}: {e}",
                parent.display()
            ))
        })?;
    }
    image
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| {
            Refusal(format!(
                "WRITE_FAILED: cannot write {}: {e}",
                path.display()
            ))
        })
}

pub fn load_rgba(path: &Path, what: &str) -> Result<RgbaImage> {
    let bytes = read_file(path, what)?;
    image::load_from_memory(&bytes)
        .map(|img| img.to_rgba8())
        .map_err(|e| {
            Refusal(format!(
                "DECODE_FAILED: cannot decode {}: {e}",
                path.display()
            ))
        })
}

pub fn load_luma(path: &Path, what: &str) -> Result<ImageBuffer<Luma<u8>, Vec<u8>>> {
    let bytes = read_file(path, what)?;
    image::load_from_memory(&bytes)
        .map(|img| img.to_luma8())
        .map_err(|e| {
            Refusal(format!(
                "DECODE_FAILED: cannot decode {}: {e}",
                path.display()
            ))
        })
}

// ---------------------------------------------------------------------------
// Verify
// ---------------------------------------------------------------------------

struct Gate {
    pass: bool,
    numbers: Map<String, Value>,
}

impl Gate {
    fn new(pass: bool) -> Gate {
        Gate {
            pass,
            numbers: Map::new(),
        }
    }
    fn num(mut self, key: &str, value: u64) -> Gate {
        self.numbers.insert(key.to_string(), Value::from(value));
        self
    }
    fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("pass".to_string(), Value::Bool(self.pass));
        for (k, v) in &self.numbers {
            obj.insert(k.clone(), v.clone());
        }
        Value::Object(obj)
    }
}

/// Run every measured gate over a package on disk. `source`
/// is the path to the original still (its hash must match the
/// manifest). Returns the report; `pass` is the conjunction.
pub fn verify_package(dir: &Path, source_path: &Path) -> Result<Value> {
    let manifest = Manifest::load(dir)?;
    let spec_bytes = read_file(&dir.join("spec.json"), "package spec")?;
    let spec = DecompSpec::parse(&spec_bytes)?;
    if spec.spec_sha256 != manifest.spec_sha256 {
        return refuse(
            "PACKAGE_SPEC_HASH",
            "package spec hash does not match the manifest",
        );
    }
    let src_bytes = read_file(source_path, "source image")?;
    if sha256_hex(&src_bytes) != manifest.source.sha256 {
        return refuse(
            "SOURCE_HASH_MISMATCH",
            "the given source does not hash to the manifest's pinned source hash",
        );
    }
    let source = image::load_from_memory(&src_bytes)
        .map_err(|e| Refusal(format!("SOURCE_DECODE_FAILED: {e}")))?
        .to_rgba8();
    let (w, h) = (source.width() as usize, source.height() as usize);
    if manifest.canvas.width as usize != w || manifest.canvas.height as usize != h {
        return refuse(
            "PACKAGE_CANVAS",
            "manifest canvas does not match the source",
        );
    }
    let geometry = compute_geometry(&spec, &source, dir)?;
    let raw = source.as_raw();

    // Load package artefacts.
    let mut layer_images: Vec<RgbaImage> = Vec::new();
    let mut prov_maps: Vec<ImageBuffer<Luma<u8>, Vec<u8>>> = Vec::new();
    for ml in &manifest.layers {
        layer_images.push(load_rgba(
            &dir.join("layers").join(format!("{}.png", ml.id)),
            "layer",
        )?);
        prov_maps.push(load_luma(
            &dir.join("provenance").join(format!("{}.png", ml.id)),
            "provenance map",
        )?);
    }
    let composite = load_rgba(&dir.join("composite.png"), "composite")?;
    let page_count = manifest
        .layers
        .iter()
        .map(|l| l.atlas.page)
        .max()
        .map_or(0, |m| m + 1);
    let mut atlas_pages: Vec<RgbaImage> = Vec::new();
    for pi in 0..page_count {
        atlas_pages.push(load_rgba(
            &dir.join(format!("atlas-{pi}.png")),
            "atlas page",
        )?);
    }

    let mut gates: BTreeMap<String, Gate> = BTreeMap::new();

    // -- Source fidelity + provenance consistency.
    let (mut fidelity_bad, mut prov_bad) = (0_u64, 0_u64);
    let (mut ext_bad, mut route_bad) = (0_u64, 0_u64);
    let (mut zone_bad, mut visible_bad) = (0_u64, 0_u64);
    for (i, ml) in manifest.layers.iter().enumerate() {
        let geom = &geometry.layers[i];
        let layer_spec = &spec.layers[i];
        let img = &layer_images[i];
        let prov = &prov_maps[i];
        let [cx, cy, cw, ch] = ml.crop;
        for ly in 0..ch {
            for lx in 0..cw {
                let (gx, gy) = (cx + lx, cy + ly);
                let gi = gy * w + gx;
                let p = prov.get_pixel(lx as u32, ly as u32)[0];
                let lp = img.get_pixel(lx as u32, ly as u32);
                match p {
                    1 => {
                        if !geom.observed.px[gi] {
                            prov_bad += 1;
                        }
                        let expect_a =
                            ((u32::from(raw[gi * 4 + 3]) * u32::from(geom.alpha[gi])) / 255) as u8;
                        if lp[0] != raw[gi * 4]
                            || lp[1] != raw[gi * 4 + 1]
                            || lp[2] != raw[gi * 4 + 2]
                            || lp[3] != expect_a
                        {
                            fidelity_bad += 1;
                        }
                    }
                    2 => {
                        if !geom.completion_region.px[gi]
                            || layer_spec.completion != CompletionPolicy::Extend
                        {
                            ext_bad += 1;
                        }
                        if geometry.identity_union.px[gi] {
                            zone_bad += 1;
                        }
                    }
                    3 => {
                        if !geom.completion_region.px[gi]
                            || layer_spec.completion != CompletionPolicy::Routed
                        {
                            route_bad += 1;
                        }
                        if geometry.identity_union.px[gi] {
                            zone_bad += 1;
                        }
                    }
                    _ => {}
                }
                if (p == 2 || p == 3)
                    && !covered_by_opaque_above(&manifest, &layer_images, i, gx, gy)
                {
                    visible_bad += 1;
                }
            }
        }
        // Every observed pixel must be marked source.
        for ly in 0..ch {
            for lx in 0..cw {
                let gi = (cy + ly) * w + (cx + lx);
                if geom.observed.px[gi] && prov.get_pixel(lx as u32, ly as u32)[0] != 1 {
                    prov_bad += 1;
                }
            }
        }
        if layer_spec.completion == CompletionPolicy::Extend {
            // Extension must fill the whole completion region.
            for ly in 0..ch {
                for lx in 0..cw {
                    let gi = (cy + ly) * w + (cx + lx);
                    if geom.completion_region.px[gi] && prov.get_pixel(lx as u32, ly as u32)[0] != 2
                    {
                        ext_bad += 1;
                    }
                }
            }
        }
    }
    gates.insert(
        "source_fidelity".to_string(),
        Gate::new(fidelity_bad == 0).num("mismatched_px", fidelity_bad),
    );
    gates.insert(
        "provenance_consistency".to_string(),
        Gate::new(prov_bad == 0).num("mismatched_px", prov_bad),
    );
    gates.insert(
        "completion_confinement".to_string(),
        Gate::new(ext_bad == 0 && route_bad == 0 && zone_bad == 0)
            .num("extension_outside_region_px", ext_bad)
            .num("route_outside_region_px", route_bad)
            .num("identity_zone_completed_px", zone_bad),
    );
    gates.insert(
        "completion_rest_hidden".to_string(),
        Gate::new(visible_bad == 0).num("visible_completed_px", visible_bad),
    );

    // -- Recomposite: composite.png equals a fresh composite
    // of the stored layers, and matches the source within the
    // design tolerances over claimed pixels.
    let images_ref: Vec<&RgbaImage> = layer_images.iter().collect();
    let crops: Vec<[usize; 4]> = manifest.layers.iter().map(|l| l.crop).collect();
    let recomputed = composite_layers(&images_ref, &crops, w, h);
    let composite_bad = count_rgba_diff(&recomputed, &composite);
    gates.insert(
        "composite_matches_layers".to_string(),
        Gate::new(composite_bad == 0).num("differing_px", composite_bad),
    );
    let (mut claimed, mut exact, mut max_delta) = (0_u64, 0_u64, 0_u64);
    for i in 0..w * h {
        if raw[i * 4 + 3] > 0 && !geometry.ignore.px[i] {
            claimed += 1;
            let mut d = 0_u64;
            for c in 0..4 {
                let delta = (i32::from(composite.as_raw()[i * 4 + c]) - i32::from(raw[i * 4 + c]))
                    .unsigned_abs() as u64;
                d = d.max(delta);
            }
            if d == 0 {
                exact += 1;
            }
            max_delta = max_delta.max(d);
        }
    }
    let frac_ok = claimed == 0 || (exact as f64) / (claimed as f64) >= 0.9999;
    gates.insert(
        "recomposite".to_string(),
        Gate::new(geometry.unclaimed_px == 0 && frac_ok && max_delta <= 1)
            .num("unclaimed_px", geometry.unclaimed_px)
            .num("claimed_px", claimed)
            .num("exact_px", exact)
            .num("max_delta", max_delta),
    );

    // -- Atlas texels equal layer texels over every rect.
    let mut atlas_bad = 0_u64;
    for (i, ml) in manifest.layers.iter().enumerate() {
        let page = &atlas_pages[ml.atlas.page];
        let [ax, ay, aw, ah] = ml.atlas.rect;
        for ly in 0..ah {
            for lx in 0..aw {
                if page.get_pixel((ax + lx) as u32, (ay + ly) as u32)
                    != layer_images[i].get_pixel(lx as u32, ly as u32)
                {
                    atlas_bad += 1;
                }
            }
        }
    }
    gates.insert(
        "atlas_texels".to_string(),
        Gate::new(atlas_bad == 0).num("mismatched_px", atlas_bad),
    );

    // -- Mesh validity.
    let mut mesh_bad = 0_u64;
    let mut mesh_detail = String::new();
    for ml in &manifest.layers {
        let bytes = read_file(&dir.join("meshes").join(&ml.mesh), "mesh")?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|e| Refusal(format!("MESH_PARSE: {} does not parse: {e}", ml.mesh)))?;
        let vertices = value["vertices"].as_array().map_or(0, Vec::len);
        let uvs = value["uvs"].as_array().map_or(0, Vec::len);
        if vertices == 0 || vertices != uvs || vertices > VERTEX_CAP {
            mesh_bad += 1;
            mesh_detail = format!("layer {} vertex/uv counts {vertices}/{uvs}", ml.id);
            continue;
        }
        if let Some(tris) = value["triangles"].as_array() {
            for tri in tris {
                let idx: Vec<i64> = tri
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                if idx.len() != 3 || idx.iter().any(|v| *v < 0 || *v as usize >= vertices) {
                    mesh_bad += 1;
                    mesh_detail = format!("layer {} triangle index out of range", ml.id);
                    break;
                }
                let p: Vec<[f64; 2]> = idx
                    .iter()
                    .map(|v| {
                        let pt = &value["vertices"][*v as usize];
                        [pt[0].as_f64().unwrap_or(0.0), pt[1].as_f64().unwrap_or(0.0)]
                    })
                    .collect();
                let cross = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
                    - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
                if cross == 0.0 {
                    mesh_bad += 1;
                    mesh_detail = format!("layer {} degenerate triangle", ml.id);
                    break;
                }
            }
        } else {
            mesh_bad += 1;
            mesh_detail = format!("layer {} has no triangles", ml.id);
        }
        if let Some(uvs_arr) = value["uvs"].as_array() {
            let [u0, v0, u1, v1] = ml.uv_bounds;
            for uv in uvs_arr {
                let (u, v) = (
                    uv[0].as_f64().unwrap_or(f64::NAN),
                    uv[1].as_f64().unwrap_or(f64::NAN),
                );
                if !(u >= f64::from(u0) - 1e-6
                    && u <= f64::from(u1) + 1e-6
                    && v >= f64::from(v0) - 1e-6
                    && v <= f64::from(v1) + 1e-6)
                {
                    mesh_bad += 1;
                    mesh_detail = format!("layer {} uv outside its atlas rect", ml.id);
                    break;
                }
            }
        }
    }
    let mut mesh_gate = Gate::new(mesh_bad == 0).num("invalid_items", mesh_bad);
    if !mesh_detail.is_empty() {
        mesh_gate
            .numbers
            .insert("detail".to_string(), Value::String(mesh_detail));
    }
    gates.insert("mesh_atlas_validity".to_string(), mesh_gate);

    let pass = gates.values().all(|g| g.pass);
    let mut gates_obj = Map::new();
    for (name, gate) in &gates {
        gates_obj.insert(name.clone(), gate.to_value());
    }
    let report = json!({
        "format": "layerset-report/1",
        "package": manifest.name,
        "pass": pass,
        "gates": gates_obj,
    });
    let mut text =
        serde_json::to_string_pretty(&report).map_err(|e| Refusal(format!("REPORT_WRITE: {e}")))?;
    text.push('\n');
    write_file(&dir.join("report.json"), text.as_bytes())?;
    Ok(report)
}

fn covered_by_opaque_above(
    manifest: &Manifest,
    layer_images: &[RgbaImage],
    layer_idx: usize,
    gx: usize,
    gy: usize,
) -> bool {
    for (j, ml) in manifest.layers.iter().enumerate().skip(layer_idx + 1) {
        let [cx, cy, cw, ch] = ml.crop;
        if gx >= cx && gx < cx + cw && gy >= cy && gy < cy + ch {
            // The design's rest-hidden bar: covered by a
            // layer above at alpha >= 0.98.
            if layer_images[j].get_pixel((gx - cx) as u32, (gy - cy) as u32)[3] >= 250 {
                return true;
            }
        }
    }
    false
}

fn count_rgba_diff(a: &RgbaImage, b: &RgbaImage) -> u64 {
    if a.dimensions() != b.dimensions() {
        return u64::MAX;
    }
    let mut bad = 0_u64;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        if pa != pb {
            bad += 1;
        }
    }
    bad
}

/// The package directory's own record of where its source
/// sits is only a file name; callers pass the real path.
pub fn package_source_hint(dir: &Path) -> Result<String> {
    let manifest = Manifest::load(dir)?;
    Ok(manifest.source.file)
}
