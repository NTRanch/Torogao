//! Texture stage (charakuru gap G1): real UVs and a baked
//! texture for a position-only generated part, bound to the
//! part's locked design views. Chained after [`crate::generate`]
//! in the TRELLIS.2 mesh route: generation emits a
//! single-primitive POSITION-only GLB, and this stage is what
//! turns it into a textured part.
//!
//! Pipeline (a pure function of the part GLB, the view set, and
//! the parameters — re-running the stage on one part regenerates
//! that part, per the census contract term):
//!
//! 1. **Intake** — the part is read through the crate's own
//!    [`GlbDocument`] (its 2 GiB container budget is the stage's
//!    named intake budget, [`INTAKE_BYTES_MAX`]) and merged to
//!    one position/index surface. Fail-closed refusals: no
//!    POSITION, non-triangle mode, non-finite positions, skinned
//!    input (JOINTS_0 / WEIGHTS_0 — the stage is geometry-only,
//!    pre-rig), zero faces. Pre-existing NORMAL / TEXCOORD are
//!    dropped and regenerated, named in the report.
//! 2. **Normals** — area-weighted smooth vertex normals, then a
//!    voxel orientation pass (exterior flood fill on a
//!    [`VOXEL_GRID`]³ grid; per-vertex flip test at ±2.5 cells).
//!    TRELLIS-class exports are unoriented (estate measurement,
//!    `surface.rs`: face normals outward on only ~47% of sampled
//!    faces), so winding alone cannot sign the field.
//! 3. **UVs** — deterministic box charts: each face is charted
//!    by the dominant axis of its oriented face normal (6
//!    charts), all charts share one world→texel density, and the
//!    charts are shelf-packed into the atlas with gutter
//!    spacing under a bounded rescale loop. Vertices split at
//!    chart boundaries. Diagonal-surface stretch is the named
//!    limit of box charts; the [`crate::unwrap`] OptCuts route
//!    stays the clean-topology unwrap and is untouched.
//! 4. **Bake** — per-texel rasterization in UV space. A texel's
//!    winning triangle is the one with strictly greater total
//!    view weight (ties keep the lower triangle index, so the
//!    result is deterministic); the texel's colour is the
//!    winning triangle's view-weighted blend in linear space.
//!    Each view is an orthographic projection along its declared
//!    direction, fitted to the mesh bounds in that plane — the
//!    locked design views are the colour authority and
//!    bounds-fit is the registration (the named v1 limit).
//!    Weight is `(n·d)^view_power`, view alpha multiplies when
//!    present. Gutter dilation passes, then a global-mean fill;
//!    coverage (baked / dilated / filled / atlas texels) is
//!    reported.
//! 5. **Export** — a deterministic GLB through
//!    [`crate::glb_build::BinSink`] and
//!    [`GlbDocument::to_bytes`]: POSITION verbatim, regenerated
//!    NORMAL and TEXCOORD_0, one PBR material (metallic 0,
//!    roughness 1) with a baseColorTexture, one PNG image at
//!    atlas size.
//!
//! View frames are the measured TRELLIS.2 convention. The
//! Phase D probe (numpy centroid-splat of `prima-direct.glb`
//! against the conditioning view's matte, 2026-12-26) put the
//! conditioning view's silhouette on the X–Z plane at IoU
//! 0.9108 — against 0.78 for X–Y and 0.62 for Z–Y — with image
//! right = +X and image up = +Z. So the generated space is
//! Z-up and the character's front faces −Y:
//!
//! | view   | dir (surface→camera) | image right | image up |
//! |--------|----------------------|-------------|----------|
//! | front  | −Y                   | +X          | +Z       |
//! | back   | +Y                   | −X          | +Z       |
//! | left   | +X                   | +Y          | +Z       |
//! | right  | −X                   | −Y          | +Z       |
//! | top    | +Z                   | −X          | −Y       |
//! | bottom | −Z                   | −X          | +Y       |
//!
//! Every frame satisfies dir = right × up. "Left" / "right"
//! name the character's own side (the side the camera stands
//! on): the character's left is +X when it faces −Y with +Z up.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::error::{MeshfitError, Result};
use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::hash;

/// Byte budget for the stage's intake file. The Phase D
/// artefact is 822,809,148 B — over the crate's historical
/// 512 MiB S0 cap — so the stage names its own budget; the
/// crate container cap has since been raised to the same
/// 2 GiB by the TRELLIS intake landing, and
/// [`GlbDocument::parse`] enforces it.
pub const INTAKE_BYTES_MAX: usize = 2 * 1024 * 1024 * 1024;

/// Voxel grid resolution on the longest axis for the
/// orientation pass.
pub const VOXEL_GRID: usize = 192;

// ---------------------------------------------------------------------
// Small vector helpers (f32, fixed operation order — the stage's
// determinism rests on never iterating a hash map for output
// and never reordering float sums).

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// Unit vector in the direction of `a`, or the zero vector when
/// `a` is too short to have a direction.
fn unit(a: [f32; 3]) -> [f32; 3] {
    let len = length(a);
    if len < 1e-20 {
        [0.0, 0.0, 0.0]
    } else {
        [a[0] / len, a[1] / len, a[2] / len]
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

// ---------------------------------------------------------------------
// Views

/// One of the six locked design views, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewName {
    /// The character's front (camera at −Y in generated space).
    Front,
    /// The character's back (camera at +Y).
    Back,
    /// The character's own left side (camera at +X).
    Left,
    /// The character's own right side (camera at −X).
    Right,
    /// From above (camera at +Z).
    Top,
    /// From below (camera at −Z).
    Bottom,
}

impl ViewName {
    /// Parse a view name (`front`, `back`, `left`, `right`,
    /// `top`, `bottom`); anything else is not a design view.
    pub fn parse(text: &str) -> Option<ViewName> {
        match text {
            "front" => Some(ViewName::Front),
            "back" => Some(ViewName::Back),
            "left" => Some(ViewName::Left),
            "right" => Some(ViewName::Right),
            "top" => Some(ViewName::Top),
            "bottom" => Some(ViewName::Bottom),
            _ => None,
        }
    }

    /// The view's name as the CLI and the report spell it.
    pub fn as_str(&self) -> &'static str {
        match self {
            ViewName::Front => "front",
            ViewName::Back => "back",
            ViewName::Left => "left",
            ViewName::Right => "right",
            ViewName::Top => "top",
            ViewName::Bottom => "bottom",
        }
    }

    /// The view frame: (direction from surface to camera,
    /// image-right axis, image-up axis), each a signed unit
    /// axis, with dir = right × up. See the module docs for
    /// the probe that measured this convention.
    fn frame(&self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        match self {
            ViewName::Front => ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ViewName::Back => ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ViewName::Left => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            ViewName::Right => ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
            ViewName::Top => ([0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
            ViewName::Bottom => ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        }
    }
}

/// One design view handed to the stage: decoded pixels plus
/// the hash of the source PNG bytes, which the report binds.
#[derive(Debug, Clone)]
pub struct ViewInput {
    /// Which design view this is.
    pub name: ViewName,
    /// Image width in pixels.
    pub width: usize,
    /// Image height in pixels.
    pub height: usize,
    /// RGBA8 pixels, row-major, top row first.
    pub rgba: Vec<u8>,
    /// SHA-256 (lowercase hex) of the source PNG file bytes.
    pub sha256: String,
}

/// Stage parameters. The defaults are the design's: a 2048
/// atlas, 8 texels of gutter, view power 2.0.
#[derive(Debug, Clone)]
pub struct TextureParams {
    /// Atlas edge length in texels (the atlas is square).
    pub atlas: usize,
    /// Gutter in texels: chart spacing and dilation depth.
    pub gutter: usize,
    /// Exponent on the view-facing weight `(n·d)^view_power`.
    pub view_power: f32,
    /// The part's name, carried into the export's mesh and
    /// material names.
    pub part: String,
}

impl Default for TextureParams {
    fn default() -> TextureParams {
        TextureParams {
            atlas: 2048,
            gutter: 8,
            view_power: 2.0,
            part: "part".to_string(),
        }
    }
}

/// Decode a view PNG to RGBA8 pixels. The bin stays thin: all
/// image handling lives here, in the library surface.
pub fn decode_view_png(bytes: &[u8]) -> Result<(usize, usize, Vec<u8>)> {
    let image = image::load_from_memory(bytes).map_err(|err| MeshfitError::TextureRefused {
        detail: format!("view image does not decode: {err}"),
    })?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok((width as usize, height as usize, rgba.into_raw()))
}

fn encode_png_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Vec<u8>> {
    use image::ImageEncoder as _;
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    encoder
        .write_image(
            rgba,
            width as u32,
            height as u32,
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|err| MeshfitError::TextureRefused {
            detail: format!("atlas PNG encode failed: {err}"),
        })?;
    Ok(out)
}

// ---------------------------------------------------------------------
// Intake

/// The merged position/index surface the stage works on.
struct Part {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
    primitives: usize,
    dropped_attributes: Vec<&'static str>,
}

fn intake(document: &GlbDocument) -> Result<Part> {
    let meshes = document
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| MeshfitError::GlbStructure {
            detail: "document contains no meshes".to_string(),
        })?;
    let mut part = Part {
        positions: Vec::new(),
        indices: Vec::new(),
        primitives: 0,
        dropped_attributes: Vec::new(),
    };
    let dropped = |name: &'static str, part: &mut Part| {
        if !part.dropped_attributes.contains(&name) {
            part.dropped_attributes.push(name);
        }
    };
    for mesh in meshes {
        let primitives = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .ok_or_else(|| MeshfitError::GlbStructure {
                detail: "mesh contains no primitives".to_string(),
            })?;
        for primitive in primitives {
            let mode = primitive.get("mode").and_then(Value::as_u64).unwrap_or(4);
            if mode != 4 {
                return Err(MeshfitError::UnsupportedPrimitiveMode { mode });
            }
            let attributes = primitive
                .get("attributes")
                .and_then(Value::as_object)
                .ok_or_else(|| MeshfitError::GlbStructure {
                    detail: "primitive carries no attributes".to_string(),
                })?;
            if attributes.contains_key("JOINTS_0") || attributes.contains_key("WEIGHTS_0") {
                return Err(MeshfitError::TextureRefused {
                    detail: "skinned input (JOINTS_0/WEIGHTS_0): the texture stage is \
                             geometry-only, pre-rig"
                        .to_string(),
                });
            }
            for name in ["NORMAL", "TEXCOORD_0", "TEXCOORD_1"] {
                if attributes.contains_key(name) {
                    dropped(name, &mut part);
                }
            }
            let position_index = attributes
                .get("POSITION")
                .and_then(Value::as_u64)
                .ok_or_else(|| MeshfitError::TextureRefused {
                    detail: "a primitive carries no POSITION; the texture stage textures \
                             position-only generated parts"
                        .to_string(),
                })? as usize;
            let positions = document.accessor_vec3(position_index)?;
            for (index, vertex) in positions.iter().enumerate() {
                if !vertex.iter().all(|component| component.is_finite()) {
                    return Err(MeshfitError::NonFiniteGeometry {
                        attribute: "POSITION",
                        index: part.positions.len() + index,
                    });
                }
            }
            let base = part.positions.len() as u32;
            part.positions.extend_from_slice(&positions);
            match primitive.get("indices").and_then(Value::as_u64) {
                Some(index) => {
                    let indices = document.accessor_indices(index as usize)?;
                    part.indices
                        .extend(indices.iter().map(|index| index + base));
                }
                None => {
                    let count = positions.len() as u32;
                    part.indices.extend((0..count).map(|index| index + base));
                }
            }
            part.primitives += 1;
        }
    }
    if part.indices.len() < 3 {
        return Err(MeshfitError::TextureRefused {
            detail: "input contains zero faces".to_string(),
        });
    }
    Ok(part)
}

// ---------------------------------------------------------------------
// Normals: smooth field, then voxel orientation

/// Area-weighted smooth vertex normals (the cross product's
/// magnitude is twice the face area, so accumulating it raw is
/// the area weighting). Zero-area faces contribute nothing; a
/// vertex touched only by zero-area faces keeps a zero normal
/// for the orientation pass to repair.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for face in indices.chunks_exact(3) {
        let (a, b, c) = (
            positions[face[0] as usize],
            positions[face[1] as usize],
            positions[face[2] as usize],
        );
        let face_normal = cross(sub(b, a), sub(c, a));
        for corner in face {
            let slot = &mut normals[*corner as usize];
            slot[0] += face_normal[0];
            slot[1] += face_normal[1];
            slot[2] += face_normal[2];
        }
    }
    normals
        .iter_mut()
        .for_each(|normal| *normal = unit(*normal));
    normals
}

const CELL_UNKNOWN: u8 = 0;
const CELL_SURFACE: u8 = 1;
const CELL_EXTERIOR: u8 = 2;

/// The voxel orientation pass. Returns (normals, flipped,
/// zero_repaired): normals whose winding sign disagreed with
/// the voxel exterior are flipped, and zero normals are
/// replaced by the radial direction from the mesh centroid.
fn orient_normals(
    positions: &[[f32; 3]],
    indices: &[u32],
    normals: &[[f32; 3]],
) -> (Vec<[f32; 3]>, usize, usize) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut centroid = [0.0f32; 3];
    for vertex in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
            centroid[axis] += vertex[axis];
        }
    }
    let count = positions.len() as f32;
    centroid = [
        centroid[0] / count,
        centroid[1] / count,
        centroid[2] / count,
    ];
    let extent = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let longest = extent[0].max(extent[1]).max(extent[2]);
    let mut oriented = normals.to_vec();
    if longest <= 0.0 {
        return (oriented, 0, 0);
    }
    let cell = longest / VOXEL_GRID as f32;
    let dims: [usize; 3] = [
        (extent[0] / cell).ceil() as usize + 2,
        (extent[1] / cell).ceil() as usize + 2,
        (extent[2] / cell).ceil() as usize + 2,
    ];
    let origin = [min[0] - cell, min[1] - cell, min[2] - cell];
    let cell_index = |point: [f32; 3]| -> Option<[usize; 3]> {
        let mut index = [0usize; 3];
        for axis in 0..3 {
            let coord = ((point[axis] - origin[axis]) / cell).floor();
            if coord < 0.0 || coord >= dims[axis] as f32 {
                return None;
            }
            index[axis] = coord as usize;
        }
        Some(index)
    };
    let flat = |index: [usize; 3]| (index[2] * dims[1] + index[1]) * dims[0] + index[0];
    let mut grid = vec![CELL_UNKNOWN; dims[0] * dims[1] * dims[2]];
    // Mark surface cells: a barycentric lattice over each
    // triangle, fine enough that no 6-connected flood path
    // slips between marks (lattice step at most 0.75 cells).
    for face in indices.chunks_exact(3) {
        let (a, b, c) = (
            positions[face[0] as usize],
            positions[face[1] as usize],
            positions[face[2] as usize],
        );
        let longest_edge = length(sub(b, a))
            .max(length(sub(c, b)))
            .max(length(sub(a, c)));
        let steps = ((longest_edge / (0.75 * cell)).ceil() as usize).clamp(1, 6);
        for i in 0..=steps {
            for j in 0..=(steps - i) {
                let u = i as f32 / steps as f32;
                let v = j as f32 / steps as f32;
                let point = [
                    a[0] + (b[0] - a[0]) * u + (c[0] - a[0]) * v,
                    a[1] + (b[1] - a[1]) * u + (c[1] - a[1]) * v,
                    a[2] + (b[2] - a[2]) * u + (c[2] - a[2]) * v,
                ];
                if let Some(index) = cell_index(point) {
                    let slot = flat(index);
                    grid[slot] = CELL_SURFACE;
                }
            }
        }
    }
    // Exterior flood fill, 6-connected, seeded from every
    // non-surface border cell.
    let mut stack: Vec<[usize; 3]> = Vec::new();
    for z in 0..dims[2] {
        for y in 0..dims[1] {
            for x in 0..dims[0] {
                let border = x == 0
                    || y == 0
                    || z == 0
                    || x == dims[0] - 1
                    || y == dims[1] - 1
                    || z == dims[2] - 1;
                if border && grid[flat([x, y, z])] != CELL_SURFACE {
                    grid[flat([x, y, z])] = CELL_EXTERIOR;
                    stack.push([x, y, z]);
                }
            }
        }
    }
    while let Some(index) = stack.pop() {
        for axis in 0..3 {
            for delta in [-1isize, 1] {
                let mut next = index;
                let moved = next[axis] as isize + delta;
                if moved < 0 || moved >= dims[axis] as isize {
                    continue;
                }
                next[axis] = moved as usize;
                let slot = flat(next);
                if grid[slot] == CELL_UNKNOWN {
                    grid[slot] = CELL_EXTERIOR;
                    stack.push(next);
                }
            }
        }
    }
    let classify = |point: [f32; 3]| -> u8 {
        match cell_index(point) {
            None => CELL_EXTERIOR,
            Some(index) => {
                let state = grid[flat(index)];
                if state == CELL_SURFACE {
                    CELL_UNKNOWN
                } else {
                    state
                }
            }
        }
    };
    let probe = 2.5 * cell;
    let mut flipped = 0usize;
    let mut zero_repaired = 0usize;
    for (index, vertex) in positions.iter().enumerate() {
        let normal = oriented[index];
        if length(normal) < 0.5 {
            // Zero (or near-zero) normal: repair radially.
            let radial = unit(sub(*vertex, centroid));
            oriented[index] = if length(radial) < 0.5 {
                [0.0, 0.0, 1.0]
            } else {
                radial
            };
            zero_repaired += 1;
            continue;
        }
        let plus = [
            vertex[0] + normal[0] * probe,
            vertex[1] + normal[1] * probe,
            vertex[2] + normal[2] * probe,
        ];
        let minus = [
            vertex[0] - normal[0] * probe,
            vertex[1] - normal[1] * probe,
            vertex[2] - normal[2] * probe,
        ];
        let flip = match (classify(plus), classify(minus)) {
            (CELL_UNKNOWN, CELL_EXTERIOR) => true,
            (CELL_EXTERIOR, CELL_UNKNOWN) => false,
            _ => dot(normal, sub(*vertex, centroid)) < 0.0,
        };
        if flip {
            oriented[index] = [-normal[0], -normal[1], -normal[2]];
            flipped += 1;
        }
    }
    (oriented, flipped, zero_repaired)
}

// ---------------------------------------------------------------------
// Box charts

/// Chart frames in chart-id order [+X, −X, +Y, −Y, +Z, −Z]:
/// (outward axis, image-right axis, image-up axis) with
/// outward = right × up, the same frame law as the views.
const CHART_FRAMES: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
    ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
    ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
    ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
];

/// Chart names in chart-id order, as the report spells them.
const CHART_NAMES: [&str; 6] = ["+x", "-x", "+y", "-y", "+z", "-z"];

/// One chart's placement in the atlas, in texels.
#[derive(Debug, Clone, Copy)]
struct Chart {
    faces: usize,
    u_min: f32,
    u_max: f32,
    v_min: f32,
    v_max: f32,
    rect: [usize; 4],
}

/// The oriented face normal: the geometric normal, signed to
/// agree with the (already oriented) vertex normals.
fn face_normal(positions: &[[f32; 3]], normals: &[[f32; 3]], face: &[u32]) -> [f32; 3] {
    let (a, b, c) = (
        positions[face[0] as usize],
        positions[face[1] as usize],
        positions[face[2] as usize],
    );
    let geometric = cross(sub(b, a), sub(c, a));
    let vertex_sum = [
        normals[face[0] as usize][0] + normals[face[1] as usize][0] + normals[face[2] as usize][0],
        normals[face[0] as usize][1] + normals[face[1] as usize][1] + normals[face[2] as usize][1],
        normals[face[0] as usize][2] + normals[face[1] as usize][2] + normals[face[2] as usize][2],
    ];
    if dot(geometric, vertex_sum) < 0.0 {
        [-geometric[0], -geometric[1], -geometric[2]]
    } else {
        geometric
    }
}

/// Chart id for an oriented face normal: dominant axis, ties
/// resolved in x, y, z order (first strict maximum wins).
fn chart_of(normal: [f32; 3]) -> u8 {
    let mut axis = 0usize;
    if normal[1].abs() > normal[axis].abs() {
        axis = 1;
    }
    if normal[2].abs() > normal[axis].abs() {
        axis = 2;
    }
    (axis * 2 + usize::from(normal[axis] < 0.0)) as u8
}

/// A vertex's coordinates in a chart's plane: (u, v) in world
/// units along the chart's right and up axes.
fn chart_coords(chart: u8, point: [f32; 3]) -> (f32, f32) {
    let (_, right, up) = CHART_FRAMES[chart as usize];
    (dot(point, right), dot(point, up))
}

/// Assign faces to charts and measure each chart's plane
/// bounds. Returns the per-face chart ids and the charts
/// (unpacked; `rect` is filled by [`pack_charts`]).
fn assign_charts(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    indices: &[u32],
) -> (Vec<u8>, [Chart; 6]) {
    let mut charts: [Chart; 6] = std::array::from_fn(|_| Chart {
        faces: 0,
        u_min: f32::INFINITY,
        u_max: f32::NEG_INFINITY,
        v_min: f32::INFINITY,
        v_max: f32::NEG_INFINITY,
        rect: [0; 4],
    });
    let mut face_chart = Vec::with_capacity(indices.len() / 3);
    for face in indices.chunks_exact(3) {
        let chart = chart_of(face_normal(positions, normals, face));
        face_chart.push(chart);
        let slot = &mut charts[chart as usize];
        slot.faces += 1;
        for corner in face {
            let (u, v) = chart_coords(chart, positions[*corner as usize]);
            slot.u_min = slot.u_min.min(u);
            slot.u_max = slot.u_max.max(u);
            slot.v_min = slot.v_min.min(v);
            slot.v_max = slot.v_max.max(v);
        }
    }
    (face_chart, charts)
}

/// Shelf-pack the charts at a uniform world→texel density.
/// On overflow the density shrinks by 0.85 and the pack
/// retries, bounded at 100 rounds; a density that underflows
/// is the stage's named atlas refusal. Returns the density
/// that fit.
fn pack_charts(charts: &mut [Chart; 6], atlas: usize, gutter: usize) -> Result<f32> {
    let max_span = charts
        .iter()
        .filter(|chart| chart.faces > 0)
        .map(|chart| (chart.u_max - chart.u_min).max(chart.v_max - chart.v_min))
        .fold(0.0f32, f32::max);
    if max_span <= 0.0 {
        return Err(MeshfitError::TextureRefused {
            detail: "every chart is degenerate (the part has no area)".to_string(),
        });
    }
    let mut density = atlas as f32 / max_span;
    for _round in 0..100 {
        let mut sizes = [[0usize; 2]; 6];
        for (index, chart) in charts.iter().enumerate() {
            if chart.faces > 0 {
                sizes[index] = [
                    ((chart.u_max - chart.u_min) * density).ceil() as usize + 1,
                    ((chart.v_max - chart.v_min) * density).ceil() as usize + 1,
                ];
            }
        }
        // Shelf order: tallest first, ties by chart id — a
        // fixed order, so the pack is deterministic.
        let mut order: Vec<usize> = (0..6).filter(|&index| charts[index].faces > 0).collect();
        order.sort_by(|&a, &b| sizes[b][1].cmp(&sizes[a][1]).then(a.cmp(&b)));
        let mut rects = [[0usize; 4]; 6];
        let mut x = 0usize;
        let mut y = 0usize;
        let mut shelf_height = 0usize;
        let mut fits = true;
        for index in order {
            let (w, h) = (sizes[index][0], sizes[index][1]);
            if w > atlas {
                fits = false;
                break;
            }
            if x > 0 && x + w > atlas {
                y += shelf_height + gutter;
                x = 0;
                shelf_height = 0;
            }
            if y + h > atlas {
                fits = false;
                break;
            }
            rects[index] = [x, y, w, h];
            x += w + gutter;
            shelf_height = shelf_height.max(h);
        }
        if fits {
            for (index, chart) in charts.iter_mut().enumerate() {
                chart.rect = rects[index];
            }
            return Ok(density);
        }
        density *= 0.85;
    }
    Err(MeshfitError::TextureRefused {
        detail: format!(
            "atlas {atlas} cannot hold the part's charts at any density in the bounded \
             rescale loop"
        ),
    })
}

/// A corner's texel-space coordinates (x right, y down, the
/// PNG's own orientation: chart up maps to decreasing y).
fn corner_texel(chart: &Chart, density: f32, point: [f32; 3], chart_id: u8) -> (f32, f32) {
    let (u, v) = chart_coords(chart_id, point);
    (
        chart.rect[0] as f32 + (u - chart.u_min) * density,
        chart.rect[1] as f32 + (chart.v_max - v) * density,
    )
}

// ---------------------------------------------------------------------
// Bake

/// A view prepared for sampling: linear-space colours and a
/// separate alpha plane, plus its bounds-fit projection.
struct PreparedView {
    dir: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    u_min: f32,
    u_span: f32,
    v_min: f32,
    v_span: f32,
    width: usize,
    height: usize,
    linear: Vec<[f32; 3]>,
    alpha: Vec<f32>,
}

fn prepare_view(view: &ViewInput, positions: &[[f32; 3]]) -> PreparedView {
    let (dir, right, up) = view.name.frame();
    let mut u_min = f32::INFINITY;
    let mut u_max = f32::NEG_INFINITY;
    let mut v_min = f32::INFINITY;
    let mut v_max = f32::NEG_INFINITY;
    for vertex in positions {
        let u = dot(*vertex, right);
        let v = dot(*vertex, up);
        u_min = u_min.min(u);
        u_max = u_max.max(u);
        v_min = v_min.min(v);
        v_max = v_max.max(v);
    }
    let mut linear = Vec::with_capacity(view.width * view.height);
    let mut alpha = Vec::with_capacity(view.width * view.height);
    for pixel in view.rgba.chunks_exact(4) {
        linear.push([
            srgb_to_linear(pixel[0] as f32 / 255.0),
            srgb_to_linear(pixel[1] as f32 / 255.0),
            srgb_to_linear(pixel[2] as f32 / 255.0),
        ]);
        alpha.push(pixel[3] as f32 / 255.0);
    }
    PreparedView {
        dir,
        right,
        up,
        u_min,
        u_span: u_max - u_min,
        v_min,
        v_span: v_max - v_min,
        width: view.width,
        height: view.height,
        linear,
        alpha,
    }
}

/// Bilinear sample of a prepared view at a 3D point: returns
/// (linear rgb, alpha), or None when the view cannot see the
/// point (degenerate projection span).
fn sample_view(view: &PreparedView, point: [f32; 3]) -> Option<([f32; 3], f32)> {
    if view.u_span < 1e-12 || view.v_span < 1e-12 || view.width == 0 || view.height == 0 {
        return None;
    }
    let u = dot(point, view.right);
    let v = dot(point, view.up);
    let fx = ((u - view.u_min) / view.u_span) * view.width as f32 - 0.5;
    let fy = ((v - view.v_min) / view.v_span) * view.height as f32 - 0.5;
    // Image row 0 is the top: v_max maps to fy = -0.5.
    let fy = (view.height as f32 - 1.0) - fy;
    let x0 = fx.floor();
    let y0 = fy.floor();
    let tx = fx - x0;
    let ty = fy - y0;
    let clamp_index = |coord: f32, limit: usize| -> usize {
        if coord < 0.0 {
            0
        } else if coord >= limit as f32 {
            limit - 1
        } else {
            coord as usize
        }
    };
    let (xa, xb) = (
        clamp_index(x0, view.width),
        clamp_index(x0 + 1.0, view.width),
    );
    let (ya, yb) = (
        clamp_index(y0, view.height),
        clamp_index(y0 + 1.0, view.height),
    );
    let mut rgb = [0.0f32; 3];
    let mut a = 0.0f32;
    for (weight, x, y) in [
        ((1.0 - tx) * (1.0 - ty), xa, ya),
        (tx * (1.0 - ty), xb, ya),
        ((1.0 - tx) * ty, xa, yb),
        (tx * ty, xb, yb),
    ] {
        let index = y * view.width + x;
        for channel in 0..3 {
            rgb[channel] += weight * view.linear[index][channel];
        }
        a += weight * view.alpha[index];
    }
    Some((rgb, a))
}

/// The bake's outcome: per-texel linear colour plus the
/// coverage census.
struct Bake {
    rgba: Vec<u8>,
    baked: usize,
    dilated: usize,
    filled: usize,
}

/// Rasterize every face into the atlas, run gutter dilation,
/// then the global-mean fill. Texel state: 0 = untouched,
/// 1 = baked, 2 = dilated; the fill covers what remains.
#[allow(clippy::too_many_arguments)]
fn bake(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    indices: &[u32],
    face_chart: &[u8],
    charts: &[Chart; 6],
    density: f32,
    views: &[PreparedView],
    params: &TextureParams,
) -> Bake {
    let atlas = params.atlas;
    let texels = atlas * atlas;
    let mut best_weight = vec![-1.0f32; texels];
    let mut colour = vec![[0.0f32; 3]; texels];
    let mut state = vec![0u8; texels];
    for (face_index, face) in indices.chunks_exact(3).enumerate() {
        let chart_id = face_chart[face_index];
        let chart = &charts[chart_id as usize];
        let corners = [face[0] as usize, face[1] as usize, face[2] as usize];
        let tex = [
            corner_texel(chart, density, positions[corners[0]], chart_id),
            corner_texel(chart, density, positions[corners[1]], chart_id),
            corner_texel(chart, density, positions[corners[2]], chart_id),
        ];
        let denom = (tex[1].1 - tex[2].1) * (tex[0].0 - tex[2].0)
            + (tex[2].0 - tex[1].0) * (tex[0].1 - tex[2].1);
        if denom.abs() < 1e-9 {
            continue;
        }
        let min_x = tex[0].0.min(tex[1].0).min(tex[2].0);
        let max_x = tex[0].0.max(tex[1].0).max(tex[2].0);
        let min_y = tex[0].1.min(tex[1].1).min(tex[2].1);
        let max_y = tex[0].1.max(tex[1].1).max(tex[2].1);
        let x_from = (min_x.floor() as isize).max(0) as usize;
        let x_to = ((max_x.ceil() as isize).max(0) as usize).min(atlas - 1);
        let y_from = (min_y.floor() as isize).max(0) as usize;
        let y_to = ((max_y.ceil() as isize).max(0) as usize).min(atlas - 1);
        if x_from > x_to || y_from > y_to {
            continue;
        }
        let face_n = face_normal(positions, normals, face);
        for y in y_from..=y_to {
            for x in x_from..=x_to {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((tex[1].1 - tex[2].1) * (px - tex[2].0)
                    + (tex[2].0 - tex[1].0) * (py - tex[2].1))
                    / denom;
                let w1 = ((tex[2].1 - tex[0].1) * (px - tex[2].0)
                    + (tex[0].0 - tex[2].0) * (py - tex[2].1))
                    / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let weights = [w0, w1, w2];
                let mut point = [0.0f32; 3];
                let mut normal = [0.0f32; 3];
                for (slot, &corner) in corners.iter().enumerate() {
                    for axis in 0..3 {
                        point[axis] += weights[slot] * positions[corner][axis];
                        normal[axis] += weights[slot] * normals[corner][axis];
                    }
                }
                let normal = {
                    let candidate = unit(normal);
                    if length(candidate) < 0.5 {
                        unit(face_n)
                    } else {
                        candidate
                    }
                };
                let mut total = 0.0f32;
                let mut blend = [0.0f32; 3];
                for view in views {
                    let facing = dot(normal, view.dir);
                    if facing <= 0.0 {
                        continue;
                    }
                    if let Some((rgb, alpha)) = sample_view(view, point) {
                        let weight = facing.powf(params.view_power) * alpha;
                        total += weight;
                        for channel in 0..3 {
                            blend[channel] += weight * rgb[channel];
                        }
                    }
                }
                let slot = y * atlas + x;
                // Winner rule: strictly greater total view
                // weight takes the texel; ties keep the lower
                // triangle index, which is the one already
                // there (faces are visited in index order).
                if total > best_weight[slot] {
                    best_weight[slot] = total;
                    if total > 0.0 {
                        colour[slot] = [blend[0] / total, blend[1] / total, blend[2] / total];
                        state[slot] = 1;
                    }
                }
            }
        }
    }
    let baked = state.iter().filter(|&&s| s == 1).count();
    // Gutter dilation: each pass fills one ring of unfilled
    // texels from the mean of their filled 8-neighbours,
    // applied simultaneously per pass (deterministic).
    let mut dilated = 0usize;
    for _pass in 0..params.gutter {
        let mut updates: Vec<(usize, [f32; 3])> = Vec::new();
        for y in 0..atlas {
            for x in 0..atlas {
                let slot = y * atlas + x;
                if state[slot] != 0 {
                    continue;
                }
                let mut sum = [0.0f32; 3];
                let mut neighbours = 0usize;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx < 0 || ny < 0 || nx >= atlas as isize || ny >= atlas as isize {
                            continue;
                        }
                        let nslot = ny as usize * atlas + nx as usize;
                        if state[nslot] != 0 {
                            neighbours += 1;
                            for channel in 0..3 {
                                sum[channel] += colour[nslot][channel];
                            }
                        }
                    }
                }
                if neighbours > 0 {
                    let mean = [
                        sum[0] / neighbours as f32,
                        sum[1] / neighbours as f32,
                        sum[2] / neighbours as f32,
                    ];
                    updates.push((slot, mean));
                }
            }
        }
        if updates.is_empty() {
            break;
        }
        dilated += updates.len();
        for (slot, mean) in updates {
            colour[slot] = mean;
            state[slot] = 2;
        }
    }
    // Global-mean fill for everything still untouched.
    let filled = state.iter().filter(|&&s| s == 0).count();
    if filled > 0 {
        let fill = if baked > 0 {
            let mut sum = [0.0f32; 3];
            for (slot, &s) in state.iter().enumerate() {
                if s == 1 {
                    for channel in 0..3 {
                        sum[channel] += colour[slot][channel];
                    }
                }
            }
            [
                sum[0] / baked as f32,
                sum[1] / baked as f32,
                sum[2] / baked as f32,
            ]
        } else {
            let grey = srgb_to_linear(0.5);
            [grey, grey, grey]
        };
        for (slot, &s) in state.iter().enumerate() {
            if s == 0 {
                colour[slot] = fill;
            }
        }
    }
    let mut rgba = Vec::with_capacity(texels * 4);
    for texel in &colour {
        for channel in texel {
            rgba.push((linear_to_srgb(*channel) * 255.0).round() as u8);
        }
        rgba.push(255);
    }
    Bake {
        rgba,
        baked,
        dilated,
        filled,
    }
}

// ---------------------------------------------------------------------
// Export

/// The export vertex stream produced by [`split_vertices`].
struct SplitMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

/// Build the output vertex stream: a vertex used by faces of
/// more than one chart is emitted once per chart it touches,
/// so every output vertex carries exactly one chart's UV.
/// Output order follows face/corner visit order — the split
/// map is only ever looked up, never iterated — so the stream
/// is deterministic.
#[allow(clippy::too_many_arguments)]
fn split_vertices(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    indices: &[u32],
    face_chart: &[u8],
    charts: &[Chart; 6],
    density: f32,
    atlas: usize,
) -> SplitMesh {
    let mut out_positions: Vec<[f32; 3]> = Vec::new();
    let mut out_normals: Vec<[f32; 3]> = Vec::new();
    let mut out_uvs: Vec<[f32; 2]> = Vec::new();
    let mut out_indices: Vec<u32> = Vec::with_capacity(indices.len());
    let mut first_chart = vec![-1i16; positions.len()];
    let mut single_out = vec![u32::MAX; positions.len()];
    let mut split_map: HashMap<(u32, u8), u32> = HashMap::new();
    let emit = |vertex: usize,
                chart_id: u8,
                out_positions: &mut Vec<[f32; 3]>,
                out_normals: &mut Vec<[f32; 3]>,
                out_uvs: &mut Vec<[f32; 2]>|
     -> u32 {
        let chart = &charts[chart_id as usize];
        let (tx, ty) = corner_texel(chart, density, positions[vertex], chart_id);
        out_positions.push(positions[vertex]);
        out_normals.push(normals[vertex]);
        out_uvs.push([tx / atlas as f32, ty / atlas as f32]);
        (out_positions.len() - 1) as u32
    };
    for (face_index, face) in indices.chunks_exact(3).enumerate() {
        let chart_id = face_chart[face_index];
        for &corner in face {
            let vertex = corner as usize;
            let resolved = if first_chart[vertex] < 0 {
                first_chart[vertex] = chart_id as i16;
                let index = emit(
                    vertex,
                    chart_id,
                    &mut out_positions,
                    &mut out_normals,
                    &mut out_uvs,
                );
                single_out[vertex] = index;
                index
            } else if first_chart[vertex] == chart_id as i16 {
                single_out[vertex]
            } else {
                match split_map.get(&(corner, chart_id)) {
                    Some(&index) => index,
                    None => {
                        let index = emit(
                            vertex,
                            chart_id,
                            &mut out_positions,
                            &mut out_normals,
                            &mut out_uvs,
                        );
                        split_map.insert((corner, chart_id), index);
                        index
                    }
                }
            };
            out_indices.push(resolved);
        }
    }
    SplitMesh {
        positions: out_positions,
        normals: out_normals,
        uvs: out_uvs,
        indices: out_indices,
    }
}

// ---------------------------------------------------------------------
// The stage

/// Run the texture stage: `input` is the part GLB's bytes,
/// `views` the locked design views (at least one), `params`
/// the stage parameters. Returns the output GLB's bytes and
/// the `meshfit-texture/1` report as a JSON value. The stage
/// is a pure function of its inputs: identical inputs produce
/// byte-identical outputs.
pub fn run(input: &[u8], views: &[ViewInput], params: &TextureParams) -> Result<(Vec<u8>, Value)> {
    if views.is_empty() {
        return Err(MeshfitError::TextureRefused {
            detail: "no design views: the bake needs at least one locked view".to_string(),
        });
    }
    if params.atlas < 16 || params.atlas > 8192 {
        return Err(MeshfitError::TextureRefused {
            detail: format!("atlas {} outside the named range 16..=8192", params.atlas),
        });
    }
    if params.gutter > 64 {
        return Err(MeshfitError::TextureRefused {
            detail: format!("gutter {} above the named cap 64", params.gutter),
        });
    }
    for view in views {
        if view.rgba.len() != view.width * view.height * 4 {
            return Err(MeshfitError::TextureRefused {
                detail: format!(
                    "view {} carries {} RGBA bytes for a {}x{} image",
                    view.name.as_str(),
                    view.rgba.len(),
                    view.width,
                    view.height
                ),
            });
        }
    }
    let input_sha256 = hash::sha256_hex(input);
    let document = GlbDocument::parse(input)?;
    let part = intake(&document)?;
    let smooth = smooth_normals(&part.positions, &part.indices);
    let (normals, flipped, zero_repaired) = orient_normals(&part.positions, &part.indices, &smooth);
    let (face_chart, mut charts) = assign_charts(&part.positions, &normals, &part.indices);
    let density = pack_charts(&mut charts, params.atlas, params.gutter)?;
    let prepared: Vec<PreparedView> = views
        .iter()
        .map(|view| prepare_view(view, &part.positions))
        .collect();
    let baked = bake(
        &part.positions,
        &normals,
        &part.indices,
        &face_chart,
        &charts,
        density,
        &prepared,
        params,
    );
    let split = split_vertices(
        &part.positions,
        &normals,
        &part.indices,
        &face_chart,
        &charts,
        density,
        params.atlas,
    );
    let png = encode_png_rgba(params.atlas, params.atlas, &baked.rgba)?;
    let mut sink = BinSink::new();
    let image_view = sink.push_buffer_view(&png);
    let position_accessor = sink.accessor_vec3(&split.positions);
    let normal_accessor = sink.accessor_vec3(&split.normals);
    let uv_accessor = sink.accessor_vec2(&split.uvs);
    let index_accessor = sink.accessor_indices(&split.indices);
    let bin_length = sink.bin().len().div_ceil(4) * 4;
    let json = json!({
        "asset": { "version": "2.0", "generator": "torogao-meshfit meshfit-texture" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": params.part, "mesh": 0 }],
        "meshes": [{
            "name": params.part,
            "primitives": [{
                "attributes": {
                    "POSITION": position_accessor,
                    "NORMAL": normal_accessor,
                    "TEXCOORD_0": uv_accessor
                },
                "indices": index_accessor,
                "material": 0
            }]
        }],
        "materials": [{
            "name": params.part,
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": 0 },
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0
            }
        }],
        "textures": [{ "sampler": 0, "source": 0 }],
        "samplers": [{
            "magFilter": 9729,
            "minFilter": 9729,
            "wrapS": 10497,
            "wrapT": 10497
        }],
        "images": [{
            "bufferView": image_view,
            "mimeType": "image/png",
            "name": "atlas"
        }],
        "buffers": [{ "byteLength": bin_length }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors()
    });
    let output = GlbDocument {
        json,
        bin: sink.bin().to_vec(),
    }
    .to_bytes();
    let report = json!({
        "format": "meshfit-texture/1",
        "part": params.part,
        "input": {
            "sha256": format!("sha256:{input_sha256}"),
            "bytes": input.len(),
            "vertices": part.positions.len(),
            "faces": part.indices.len() / 3,
            "primitives": part.primitives,
            "dropped_attributes": part.dropped_attributes
        },
        "views": views.iter().map(|view| json!({
            "name": view.name.as_str(),
            "sha256": format!("sha256:{}", view.sha256),
            "width": view.width,
            "height": view.height
        })).collect::<Vec<_>>(),
        "normals": {
            "flipped_vertices": flipped,
            "zero_normals_repaired": zero_repaired,
            "voxel_grid": VOXEL_GRID
        },
        "uv": {
            "atlas": params.atlas,
            "gutter": params.gutter,
            "texel_density": density,
            "vertices_out": split.positions.len(),
            "charts": charts.iter().enumerate()
                .filter(|(_, chart)| chart.faces > 0)
                .map(|(index, chart)| json!({
                    "chart": CHART_NAMES[index],
                    "faces": chart.faces,
                    "rect": chart.rect
                })).collect::<Vec<_>>()
        },
        "bake": {
            "view_power": params.view_power,
            "coverage": {
                "baked": baked.baked,
                "dilated": baked.dilated,
                "filled": baked.filled,
                "total": params.atlas * params.atlas
            }
        },
        "output": {
            "sha256": format!("sha256:{}", hash::sha256_hex(&output)),
            "bytes": output.len()
        }
    });
    Ok((output, report))
}

// ---------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube centred on the origin (corners at ±0.5),
    /// 12 outward-wound triangles, POSITION only. With
    /// `flipped`, every triangle's winding is reversed.
    fn cube_glb(flipped: bool) -> Vec<u8> {
        let positions: Vec<[f32; 3]> = vec![
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ];
        let mut indices: Vec<u32> = vec![
            1, 0, 3, 1, 3, 2, // -z
            4, 5, 6, 4, 6, 7, // +z
            0, 4, 7, 0, 7, 3, // -x
            5, 1, 2, 5, 2, 6, // +x
            0, 1, 5, 0, 5, 4, // -y (front)
            3, 7, 6, 3, 6, 2, // +y (back)
        ];
        if flipped {
            for face in indices.chunks_exact_mut(3) {
                face.swap(1, 2);
            }
        }
        let mut sink = BinSink::new();
        let position_accessor = sink.accessor_vec3(&positions);
        let index_accessor = sink.accessor_indices(&indices);
        let bin_length = sink.bin().len().div_ceil(4) * 4;
        GlbDocument {
            json: json!({
                "asset": { "version": "2.0", "generator": "texture tests" },
                "meshes": [{
                    "name": "cube",
                    "primitives": [{
                        "attributes": { "POSITION": position_accessor },
                        "indices": index_accessor
                    }]
                }],
                "buffers": [{ "byteLength": bin_length }],
                "bufferViews": sink.buffer_views(),
                "accessors": sink.accessors()
            }),
            bin: sink.bin().to_vec(),
        }
        .to_bytes()
    }

    fn solid_view(name: ViewName, rgb: [u8; 3]) -> ViewInput {
        let (width, height) = (16usize, 16usize);
        let mut rgba = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        let sha256 = hash::sha256_hex(&rgba);
        ViewInput {
            name,
            width,
            height,
            rgba,
            sha256,
        }
    }

    fn test_params() -> TextureParams {
        TextureParams {
            atlas: 64,
            gutter: 2,
            view_power: 2.0,
            part: "cube".to_string(),
        }
    }

    fn output_atlas(document: &GlbDocument) -> (usize, usize, Vec<u8>) {
        let view_index = document.json["images"][0]["bufferView"].as_u64().unwrap() as usize;
        let view = &document.json["bufferViews"][view_index];
        let offset = view["byteOffset"].as_u64().unwrap() as usize;
        let length = view["byteLength"].as_u64().unwrap() as usize;
        decode_view_png(&document.bin[offset..offset + length]).unwrap()
    }

    /// The centre texel of the named chart's atlas rect, as
    /// RGB. A cube face fills its whole chart, so the centre
    /// texel is a baked texel of that face.
    fn chart_centre_texel(document: &GlbDocument, report: &Value, chart: &str) -> [u8; 3] {
        let (width, _, rgba) = output_atlas(document);
        for entry in report["uv"]["charts"].as_array().unwrap() {
            if entry["chart"] == chart {
                let rect = entry["rect"].as_array().unwrap();
                let x = rect[0].as_u64().unwrap() as usize + rect[2].as_u64().unwrap() as usize / 2;
                let y = rect[1].as_u64().unwrap() as usize + rect[3].as_u64().unwrap() as usize / 2;
                let base = (y * width + x) * 4;
                return [rgba[base], rgba[base + 1], rgba[base + 2]];
            }
        }
        panic!("chart {chart} missing from the report");
    }

    #[test]
    fn textured_cube_carries_the_contract() {
        let views = vec![
            solid_view(ViewName::Front, [255, 0, 0]),
            solid_view(ViewName::Back, [0, 0, 255]),
        ];
        let (bytes, report) = run(&cube_glb(false), &views, &test_params()).unwrap();
        assert_eq!(report["format"], "meshfit-texture/1");
        assert_eq!(report["input"]["faces"], 12);
        assert!(report["bake"]["coverage"]["baked"].as_u64().unwrap() > 0);
        let document = GlbDocument::parse(&bytes).unwrap();
        let primitive = &document.json["meshes"][0]["primitives"][0];
        let attributes = &primitive["attributes"];
        assert!(attributes.get("TEXCOORD_0").is_some());
        assert!(attributes.get("NORMAL").is_some());
        assert_eq!(document.json["materials"].as_array().unwrap().len(), 1);
        assert!(
            document.json["materials"][0]["pbrMetallicRoughness"]
                .get("baseColorTexture")
                .is_some()
        );
        let (width, height, _) = output_atlas(&document);
        assert_eq!((width, height), (64, 64));
        // UVs in [0, 1], normals unit.
        let uvs = document
            .accessor_f32(attributes["TEXCOORD_0"].as_u64().unwrap() as usize)
            .unwrap();
        assert!(uvs.iter().all(|component| (0.0..=1.0).contains(component)));
        let normals = document
            .accessor_vec3(attributes["NORMAL"].as_u64().unwrap() as usize)
            .unwrap();
        assert!(
            normals
                .iter()
                .all(|normal| (length(*normal) - 1.0).abs() < 1e-3)
        );
        // The front (-y) chart baked red from the front view;
        // the back (+y) chart baked blue from the back view.
        let front = chart_centre_texel(&document, &report, "-y");
        assert!(
            front[0] > 200 && front[1] < 80 && front[2] < 80,
            "front texel {front:?}"
        );
        let back = chart_centre_texel(&document, &report, "+y");
        assert!(
            back[2] > 200 && back[0] < 80 && back[1] < 80,
            "back texel {back:?}"
        );
    }

    #[test]
    fn twin_runs_are_byte_identical() {
        let views = vec![solid_view(ViewName::Front, [255, 0, 0])];
        let (first, _) = run(&cube_glb(false), &views, &test_params()).unwrap();
        let (second, _) = run(&cube_glb(false), &views, &test_params()).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn inverted_winding_is_oriented_outward() {
        let views = vec![solid_view(ViewName::Front, [255, 0, 0])];
        let (bytes, report) = run(&cube_glb(true), &views, &test_params()).unwrap();
        assert!(report["normals"]["flipped_vertices"].as_u64().unwrap() > 0);
        let document = GlbDocument::parse(&bytes).unwrap();
        let primitive = &document.json["meshes"][0]["primitives"][0];
        let positions = document
            .accessor_vec3(primitive["attributes"]["POSITION"].as_u64().unwrap() as usize)
            .unwrap();
        let normals = document
            .accessor_vec3(primitive["attributes"]["NORMAL"].as_u64().unwrap() as usize)
            .unwrap();
        for (position, normal) in positions.iter().zip(&normals) {
            assert!(
                dot(*position, *normal) > 0.1,
                "normal {normal:?} not outward at {position:?}"
            );
        }
    }

    #[test]
    fn skinned_input_is_refused() {
        // Rebuild the cube with skin attributes added.
        let plain = GlbDocument::parse(&cube_glb(false)).unwrap();
        let mut json = plain.json.clone();
        let mut sink = BinSink::new();
        let joints = sink.accessor_vec4_u16(&[[0u16; 4]; 8]);
        let weights = sink.accessor_vec4_f32(&[[1.0, 0.0, 0.0, 0.0]; 8]);
        // The added accessors live in a second sink; splice
        // their tables in with index offsets.
        let view_offset = json["bufferViews"].as_array().unwrap().len();
        let accessor_offset = json["accessors"].as_array().unwrap().len();
        let bin_offset = plain.bin.len().div_ceil(4) * 4;
        let mut bin = plain.bin.clone();
        while bin.len() < bin_offset {
            bin.push(0);
        }
        bin.extend_from_slice(sink.bin());
        for view in sink.buffer_views() {
            let mut view = view.clone();
            view["byteOffset"] = json!(view["byteOffset"].as_u64().unwrap() + bin_offset as u64);
            json["bufferViews"].as_array_mut().unwrap().push(view);
        }
        for accessor in sink.accessors() {
            let mut accessor = accessor.clone();
            accessor["bufferView"] =
                json!(accessor["bufferView"].as_u64().unwrap() + view_offset as u64);
            json["accessors"].as_array_mut().unwrap().push(accessor);
        }
        json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] =
            json!(accessor_offset + joints);
        json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] =
            json!(accessor_offset + weights);
        json["buffers"][0]["byteLength"] = json!(bin.len().div_ceil(4) * 4);
        let skinned = GlbDocument { json, bin }.to_bytes();
        let views = vec![solid_view(ViewName::Front, [255, 0, 0])];
        let error = run(&skinned, &views, &test_params()).unwrap_err();
        assert!(
            matches!(error, MeshfitError::TextureRefused { .. }),
            "expected TextureRefused, got {error}"
        );
    }

    #[test]
    fn garbage_and_nonfinite_inputs_are_refused() {
        let views = vec![solid_view(ViewName::Front, [255, 0, 0])];
        assert!(run(b"this is not a glb", &views, &test_params()).is_err());
        // One NaN position in an otherwise valid cube.
        let positions: [[f32; 3]; 8] = [
            [f32::NAN, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ];
        let indices: Vec<u32> = vec![
            1, 0, 3, 1, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 5, 1, 2, 5, 2, 6, 0, 1, 5, 0, 5,
            4, 3, 7, 6, 3, 6, 2,
        ];
        let mut sink = BinSink::new();
        let position_accessor = sink.accessor_vec3(&positions);
        let index_accessor = sink.accessor_indices(&indices);
        let bin_length = sink.bin().len().div_ceil(4) * 4;
        let bytes = GlbDocument {
            json: json!({
                "asset": { "version": "2.0" },
                "meshes": [{
                    "primitives": [{
                        "attributes": { "POSITION": position_accessor },
                        "indices": index_accessor
                    }]
                }],
                "buffers": [{ "byteLength": bin_length }],
                "bufferViews": sink.buffer_views(),
                "accessors": sink.accessors()
            }),
            bin: sink.bin().to_vec(),
        }
        .to_bytes();
        let error = run(&bytes, &views, &test_params()).unwrap_err();
        assert!(
            matches!(error, MeshfitError::NonFiniteGeometry { .. }),
            "expected NonFiniteGeometry, got {error}"
        );
    }
}
