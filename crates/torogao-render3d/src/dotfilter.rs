//! The dot-filter render mode (pixel-art 3D trial,
//! 2026-12-11): a deterministic post chain that turns a
//! continuously lit 3D frame into the pixel-art register —
//! light continuously, ramp coarsely, quantize last.
//!
//! The chain, in order (design of record:
//! `pixel3d-style-research-20261211/DESIGN.md` §2/§5):
//!
//! 1. point-sample downsample of the G-buffer to the
//!    internal resolution (palette voting is a named cure,
//!    not the trial's choice — mud at silhouettes is then a
//!    downsample bug, never a style property);
//! 2. per-pixel lighting from the world normal buffer and
//!    the scene key light, snapped through a cel ramp of
//!    `ramp_steps` bands with per-material band tints
//!    (the normal map carries the modelling at 3 bands);
//! 3. ordered Bayer dithering as a threshold offset before
//!    quantization, on the materials that flag it (sky and
//!    large surfaces first), screen-space or
//!    surface-anchored;
//! 4. quantization to the scene palette (or per-channel
//!    posterize when no palette is configured);
//! 5. outlines from depth + normal discontinuities,
//!    detected AT internal resolution with a 4-neighbour
//!    kernel, so lines are exactly one art pixel, with
//!    convex-edge highlights as a separate channel;
//! 6. upscale to the output size (nearest, or the sharp
//!    fwidth/smoothstep filter), applying the camera
//!    snap's subpixel shift-back.
//!
//! Dual usability (estate doctrine): every component is a
//! named, typed field of [`DotFilterConfig`]. The same
//! JSON document drives this chain from code and is the
//! state behind the debug-overlay panel the chain can
//! draw onto its own output ([`draw_overlay`]) — the
//! reference's overlay, made the hand surface. No
//! parameter exists in only one surface.
//!
//! Determinism: pure functions of the inputs; the noise
//! dither is a seeded integer hash. No wall clock, no
//! ambient state.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::compare::Image;
use crate::error::RenderError;

/// How the internal-resolution image is upscaled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpscaleMode {
    /// Hard blocks; correct at integer scale factors.
    Nearest,
    /// Texel centres stay hard; only the boundary softens
    /// (fwidth + smoothstep). The cure for non-integer
    /// display scales.
    Sharp,
}

/// Dither pattern family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DitherMode {
    Off,
    /// Ordered Bayer 4x4 at art-pixel scale.
    Bayer4,
    /// Seeded hash noise (finer grain; reads less "pixel").
    Noise,
}

/// The space the dither pattern is anchored to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DitherSpace {
    /// Glued to the monitor; crawls under camera motion
    /// (the "dirty windowpane").
    Screen,
    /// Glued to surfaces via the world-position buffer,
    /// projected on the surface normal's dominant axis
    /// (see `surface_cell`); can moire under zoom instead.
    Surface,
}

/// Outline colour source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutlineMode {
    /// A fixed sRGB colour from the config.
    Fixed,
    /// The surface's own quantized colour, darkened.
    DarkenSurface,
}

/// Animation step rate for one element class, as a
/// divisor of the render clock (twos = pose sampled every
/// second frame). The render path quantizes SAMPLE TIME,
/// never the simulation (DESIGN §2f).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepRate {
    Ones,
    Twos,
    Threes,
}

impl StepRate {
    pub fn divisor(self) -> u32 {
        match self {
            StepRate::Ones => 1,
            StepRate::Twos => 2,
            StepRate::Threes => 3,
        }
    }
}

/// Per-element-class step rates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRates {
    pub character: StepRate,
    pub props: StepRate,
    /// Camera is never stepped by the style; the field
    /// exists so a config that tries is visible in the
    /// panel, and `validate` refuses anything but Ones.
    pub camera: StepRate,
}

/// One material's ramp: the light tints its surface takes
/// per cel band, indexed by the G-buffer material index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialRamp {
    pub name: String,
    /// One sRGB tint per ramp band, shadow first. The
    /// shaded colour is albedo x (band tint as light).
    pub band_tints: Vec<[f32; 3]>,
    /// Flat materials (the sky) skip the cel ramp: their
    /// albedo is already the authored gradient and only
    /// palette + dither apply.
    pub flat: bool,
    /// Dither applies to this material (sky and large
    /// surfaces; small detailed parts stay clean).
    pub dither: bool,
}

/// Dither parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DitherConfig {
    pub mode: DitherMode,
    pub space: DitherSpace,
    /// Threshold offset amplitude in palette-distance
    /// units; 1.0 is one full step of the Bayer range.
    pub strength: f32,
    /// Surface-space cell density (cells per world unit)
    /// when `space` is Surface.
    pub surface_density: f32,
}

/// Outline parameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OutlineConfig {
    /// Log-depth discontinuity that counts as a
    /// silhouette edge.
    pub depth_threshold: f32,
    /// Normal angle (radians) that counts as a crease
    /// edge.
    pub normal_threshold: f32,
    /// Normal angle above which a non-outline edge is
    /// treated as convex and highlighted instead. Must be
    /// below `normal_threshold`.
    pub highlight_threshold: f32,
    pub mode: OutlineMode,
    /// sRGB outline colour when `mode` is Fixed.
    pub color: [u8; 3],
    /// Darkening factor when `mode` is DarkenSurface.
    pub darken_factor: f32,
    /// Convex-edge highlight blend, 0..1.
    pub highlight_strength: f32,
    /// sRGB highlight colour.
    pub highlight_color: [u8; 3],
}

/// The full dot-filter parameter surface. This struct IS
/// the render mode's contract: code sets it directly or
/// loads the JSON; the overlay panel renders it; the
/// Blender bench twin consumes the same JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DotFilterConfig {
    pub internal_width: u32,
    pub internal_height: u32,
    pub upscale: UpscaleMode,
    /// Output = internal x factor (integer).
    pub upscale_factor: u32,
    /// Cel ramp band count (2..=8 sane; 1 is the named
    /// adversarial case and must still work).
    pub ramp_steps: u32,
    /// Band boundaries in light value, len ramp_steps-1,
    /// strictly increasing, inside (0,1).
    pub ramp_thresholds: Vec<f32>,
    /// World-space key light direction (toward the sun).
    pub light_dir: [f32; 3],
    /// Key light colour (linear RGB multiplier).
    pub light_tint: [f32; 3],
    /// Ambient/hemisphere fill (linear RGB multiplier).
    pub ambient_tint: [f32; 3],
    /// Normal perturbation strength (1.0 = as authored).
    pub normal_strength: f32,
    /// Materials by G-buffer material index (index 0 is
    /// the fallback for unlisted indices).
    pub materials: Vec<MaterialRamp>,
    /// Scene palette, sRGB. Empty = posterize instead.
    pub palette: Vec<[u8; 3]>,
    /// Per-channel steps when no palette is configured.
    pub posterize_steps: u32,
    pub dither: DitherConfig,
    pub outline: OutlineConfig,
    pub step_rates: StepRates,
    /// Camera texel-snapping (the bench twin applies it;
    /// the chain consumes the recorded shift-back).
    pub camera_snap: bool,
    /// Apply the recorded subpixel shift-back at upscale.
    pub subpixel_shift: bool,
    /// Authoring lint target, texels per world unit.
    pub texel_density: u32,
    /// Draw the debug-overlay panel onto output frames.
    pub overlay: bool,
    /// Seed for the noise dither hash.
    pub seed: u32,
}

impl DotFilterConfig {
    pub fn from_json(bytes: &[u8]) -> Result<DotFilterConfig, RenderError> {
        let cfg: DotFilterConfig = serde_json::from_slice(bytes)
            .map_err(|e| RenderError::Document(format!("dotfilter config: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, RenderError> {
        serde_json::to_vec_pretty(self)
            .map_err(|e| RenderError::Document(format!("dotfilter config write: {e}")))
    }

    /// Structural contract checks. Every failure is a
    /// named refusal, never a panic downstream.
    pub fn validate(&self) -> Result<(), RenderError> {
        let bad = |m: &str| RenderError::Document(format!("dotfilter config: {m}"));
        if self.internal_width == 0 || self.internal_height == 0 {
            return Err(bad("internal resolution must be non-zero"));
        }
        if self.upscale_factor == 0 {
            return Err(bad("upscale_factor must be >= 1"));
        }
        if self.ramp_steps == 0 || self.ramp_steps > 16 {
            return Err(bad("ramp_steps must be in 1..=16"));
        }
        if self.ramp_thresholds.len() != (self.ramp_steps - 1) as usize {
            return Err(bad("ramp_thresholds must have ramp_steps-1 entries"));
        }
        let mut prev = 0.0_f32;
        for t in &self.ramp_thresholds {
            if *t <= prev || *t >= 1.0 {
                return Err(bad("ramp_thresholds must strictly increase inside (0,1)"));
            }
            prev = *t;
        }
        if self.materials.is_empty() {
            return Err(bad(
                "at least one material (the index-0 fallback) is required",
            ));
        }
        for (i, m) in self.materials.iter().enumerate() {
            if m.band_tints.len() != self.ramp_steps as usize {
                return Err(bad(&format!(
                    "material {i} ({}) has {} band tints for {} ramp steps",
                    m.name,
                    m.band_tints.len(),
                    self.ramp_steps
                )));
            }
        }
        if self.palette.is_empty() && self.posterize_steps < 2 {
            return Err(bad("no palette configured and posterize_steps < 2"));
        }
        if self.dither.strength < 0.0 {
            return Err(bad("dither strength must be >= 0"));
        }
        if self.outline.highlight_threshold >= self.outline.normal_threshold {
            return Err(bad(
                "outline highlight_threshold must be < normal_threshold",
            ));
        }
        if self.step_rates.camera != StepRate::Ones {
            return Err(bad(
                "the camera is never stepped by this style (DESIGN 2f): step_rates.camera must be ones",
            ));
        }
        Ok(())
    }

    fn material(&self, index: u8) -> &MaterialRamp {
        self.materials
            .get(index as usize)
            .unwrap_or(&self.materials[0])
    }
}

/// One frame of G-buffer at source resolution, linear
/// floating point. `shadow` is the bench's baked
/// light-visibility factor (1.0 = fully lit); it scales
/// the key light so the character grounds into the set —
/// the ramp still does the graphic work.
#[derive(Debug, Clone)]
pub struct GBuffer {
    pub width: u32,
    pub height: u32,
    /// Linear albedo (texture colour, unlit).
    pub albedo: Vec<[f32; 3]>,
    /// World-space normals (need not be unit; the chain
    /// normalizes).
    pub normal: Vec<[f32; 3]>,
    /// View depth in world units; f32::INFINITY = no hit.
    pub depth: Vec<f32>,
    /// World position (the surface-dither anchor).
    pub position: Vec<[f32; 3]>,
    /// Light-visibility factor, 0..1.
    pub shadow: Vec<f32>,
    /// Material index into `DotFilterConfig::materials`.
    pub material: Vec<u8>,
}

impl GBuffer {
    // Wide constructor, per the crate's own precedent
    // (finish.rs, model.rs carry the same allow).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        width: u32,
        height: u32,
        albedo: Vec<[f32; 3]>,
        normal: Vec<[f32; 3]>,
        depth: Vec<f32>,
        position: Vec<[f32; 3]>,
        shadow: Vec<f32>,
        material: Vec<u8>,
    ) -> Result<GBuffer, RenderError> {
        let n = (width as usize) * (height as usize);
        if width == 0 || height == 0 {
            return Err(RenderError::Document("gbuffer: zero size".into()));
        }
        for (name, len) in [
            ("albedo", albedo.len()),
            ("normal", normal.len()),
            ("depth", depth.len()),
            ("position", position.len()),
            ("shadow", shadow.len()),
            ("material", material.len()),
        ] {
            if len != n {
                return Err(RenderError::Document(format!(
                    "gbuffer: {name} has {len} entries for {width}x{height}"
                )));
            }
        }
        Ok(GBuffer {
            width,
            height,
            albedo,
            normal,
            depth,
            position,
            shadow,
            material,
        })
    }
}

/// Per-frame metadata the bench records: the camera
/// snap's residual, in internal-resolution pixels, to be
/// shifted back at upscale so snapped pixels hold still
/// while motion stays smooth.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct FrameMeta {
    pub shift_px: [f32; 2],
}

/// World-space size of one art pixel at `distance` from
/// a camera with vertical field of view `fov_y_rad`,
/// rendered at `internal_height`. The snap grid, the
/// filter, and the render target must all agree on this
/// number (resolution matching, DESIGN §3).
pub fn texel_world_size(distance: f32, fov_y_rad: f32, internal_height: u32) -> f32 {
    2.0 * distance * (fov_y_rad * 0.5).tan() / internal_height as f32
}

/// Snap a camera-space XY offset (relative to the look
/// target, in the camera's right/up plane) to the texel
/// grid. Returns (snapped offset, residual in art
/// pixels) — the residual is what gets shifted back.
pub fn snap_offset(offset: [f32; 2], texel: f32) -> ([f32; 2], [f32; 2]) {
    if texel <= 0.0 {
        return (offset, [0.0, 0.0]);
    }
    let snapped = [
        (offset[0] / texel).round() * texel,
        (offset[1] / texel).round() * texel,
    ];
    let residual_px = [
        (offset[0] - snapped[0]) / texel,
        (offset[1] - snapped[1]) / texel,
    ];
    (snapped, residual_px)
}

/// Quantize a sample time to an element class's step
/// rate: the pose is sampled on the coarse clock while
/// everything else integrates continuously.
pub fn stepped_time(t: f32, clip_rate: f32, rate: StepRate) -> f32 {
    let steps_per_sec = clip_rate / rate.divisor() as f32;
    if steps_per_sec <= 0.0 {
        return t;
    }
    (t * steps_per_sec).floor() / steps_per_sec
}

/// Load a PNG of any of the bench's shapes (gray/rgb/
/// rgba, 8 or 16 bit) as normalized f32 channels.
/// Returns (width, height, channels, samples).
pub fn load_png_any(path: &Path) -> Result<(u32, u32, usize, Vec<f32>), RenderError> {
    let bytes = crate::error::read_file(path)?;
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder
        .read_info()
        .map_err(|e| RenderError::Document(format!("png {}: {e}", path.display())))?;
    let mut buf = vec![0_u8; reader.output_buffer_size().unwrap_or(1 << 20)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| RenderError::Document(format!("png {}: {e}", path.display())))?;
    buf.truncate(info.buffer_size());
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::GrayscaleAlpha => 2,
        other => {
            return Err(RenderError::Document(format!(
                "png {}: unsupported colour type {other:?}",
                path.display()
            )));
        }
    };
    let samples: Vec<f32> = match info.bit_depth {
        png::BitDepth::Eight => buf.iter().map(|b| *b as f32 / 255.0).collect(),
        png::BitDepth::Sixteen => buf
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]) as f32 / 65535.0)
            .collect(),
        other => {
            return Err(RenderError::Document(format!(
                "png {}: unsupported bit depth {other:?}",
                path.display()
            )));
        }
    };
    Ok((info.width, info.height, channels, samples))
}

// ----------------------------------------------------------------
// Colour helpers (sRGB <-> linear, the chain works in linear and
// the palette is authored in sRGB).

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn palette_linear(palette: &[[u8; 3]]) -> Vec<[f32; 3]> {
    palette
        .iter()
        .map(|p| {
            [
                srgb_to_linear(p[0] as f32 / 255.0),
                srgb_to_linear(p[1] as f32 / 255.0),
                srgb_to_linear(p[2] as f32 / 255.0),
            ]
        })
        .collect()
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-8 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Bayer 4x4 threshold at art-pixel (x, y), in [0, 1).
fn bayer4(x: i64, y: i64) -> f32 {
    const M: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let xi = x.rem_euclid(4) as usize;
    let yi = y.rem_euclid(4) as usize;
    (M[yi][xi] as f32 + 0.5) / 16.0
}

/// Deterministic hash noise in [0, 1) for the noise
/// dither (seeded integer hash; no ambient randomness).
fn hash_noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h =
        x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    (h & 0x00FF_FFFF) as f32 / 0x0100_0000 as f32
}

/// How many art texels a surface dither cell spans at
/// minimum. Two failure modes set the floor, both
/// measured on the orbit bench's sky dome (radius 45,
/// one frame = 1.25 degrees of orbit = ~6.7 texels of
/// apparent surface motion):
///
/// - Aliasing: at the config's world density (8 cells
///   per unit) the dome's cell is 0.8 texels — below the
///   sampling grid, the ordered pattern cannot exist.
/// - Phase re-roll: a surface point's dither phase only
///   survives a frame if its sample motion stays well
///   under one cell. At a 2-texel floor the dome sample
///   still crosses ~3 cells per frame, the phase is
///   effectively random per frame, and a tracked surface
///   point changes colour 28.9% of the time (screen
///   anchoring: 3.0%) — the pattern boils.
///
/// At 8 texels the dome's cell is ~1.24 world units, a
/// point crosses ~0.8 cells per frame, and near surfaces
/// are untouched (their footprint is so small the
/// config's base cell still rules). The pattern reads at
/// every depth as what it is: a halftone painted on the
/// world, at art-pixel scale.
const SURFACE_CELL_TEXELS: f32 = 8.0;

/// The surface-space dither cell for one internal pixel:
/// the world position projected onto the plane facing the
/// surface normal's dominant axis, in cells of
/// max(1/`density`, `footprint` * SURFACE_CELL_TEXELS)
/// world units, where `footprint` is the world-space size
/// of one art texel at this pixel (from the position
/// buffer's local variation — see `texel_footprint`).
///
/// Why dominant-axis (triplanar) projection: a single
/// fixed projection (the trial's first surface draft used
/// XZ for everything) collapses on faces perpendicular to
/// the projection plane — a vertical wall's pattern goes
/// constant along its height and stretches without bound
/// at grazing incidence. Projecting on the dominant axis
/// keeps the cell within a factor of sqrt(2) of nominal
/// size on every face and two-dimensional everywhere.
///
/// Stability contract: the cell is a pure function of the
/// surface point, its normal, and its texel footprint —
/// never of the screen position or the frame — so a fixed
/// surface point keeps its dither phase under camera
/// motion (the crawl cure). The seam where the dominant
/// axis changes is a fixed world-space curve on the
/// surface (|n_a| == |n_b|): it is glued to the surface
/// and moves with it. Ties break Y over Z over X,
/// deterministically. A non-finite position (a no-hit
/// pixel) maps to cell (0, 0): a named, bounded fallback,
/// never a NaN index.
fn surface_cell(pos: [f32; 3], normal: [f32; 3], density: f32, footprint: f32) -> (i64, i64) {
    if !pos[0].is_finite() || !pos[1].is_finite() || !pos[2].is_finite() {
        return (0, 0);
    }
    let n = normalize3(normal);
    let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
    let (u, v) = if ay >= ax && ay >= az {
        (pos[0], pos[2])
    } else if az >= ax {
        (pos[0], pos[1])
    } else {
        (pos[2], pos[1])
    };
    let cell = (1.0 / density).max(footprint * SURFACE_CELL_TEXELS);
    if !cell.is_finite() || cell <= 0.0 {
        return (0, 0);
    }
    ((u / cell).floor() as i64, (v / cell).floor() as i64)
}

/// The world-space size of one art texel at internal
/// pixel (ix, iy): the larger of the world distances to
/// the horizontal and vertical neighbour sample points.
/// Both points lie on the same surface (except across a
/// silhouette, where the step is large and the resulting
/// giant cell simply holds the offset constant across the
/// edge pixel — harmless). Non-finite neighbours (no-hit
/// pixels) contribute no step; a pixel with no finite
/// step reports 0, i.e. the base cell size.
fn texel_footprint(g: &Internal, ix: u32, iy: u32) -> f32 {
    let (w, h) = (g.w, g.h);
    let p = g.position[(iy * w + ix) as usize];
    let mut step_max: f32 = 0.0;
    for (nx, ny) in [
        (
            if ix + 1 < w {
                ix + 1
            } else {
                ix.wrapping_sub(1)
            },
            iy,
        ),
        (
            ix,
            if iy + 1 < h {
                iy + 1
            } else {
                iy.wrapping_sub(1)
            },
        ),
    ] {
        if nx >= w || ny >= h || (nx == ix && ny == iy) {
            continue;
        }
        let q = g.position[(ny * w + nx) as usize];
        let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len.is_finite() && len > step_max {
            step_max = len;
        }
    }
    step_max
}

/// The dither threshold offset for one internal pixel,
/// in signed units centred on 0.
fn dither_offset(
    cfg: &DotFilterConfig,
    x: u32,
    y: u32,
    pos: [f32; 3],
    normal: [f32; 3],
    footprint: f32,
) -> f32 {
    if cfg.dither.mode == DitherMode::Off || cfg.dither.strength == 0.0 {
        return 0.0;
    }
    let t = match (cfg.dither.mode, cfg.dither.space) {
        (DitherMode::Bayer4, DitherSpace::Screen) => bayer4(x as i64, y as i64),
        (DitherMode::Bayer4, DitherSpace::Surface) => {
            let (cx, cy) = surface_cell(pos, normal, cfg.dither.surface_density, footprint);
            bayer4(cx, cy)
        }
        (DitherMode::Noise, DitherSpace::Screen) => hash_noise(x, y, cfg.seed),
        (DitherMode::Noise, DitherSpace::Surface) => {
            let (cx, cy) = surface_cell(pos, normal, cfg.dither.surface_density, footprint);
            // `as u32` truncates the i64 cell (wrapping):
            // deterministic for negative cells, and the
            // hash only needs a stable bit pattern.
            hash_noise(cx as u32, cy as u32, cfg.seed)
        }
        (DitherMode::Off, _) => 0.0,
    };
    (t - 0.5) * cfg.dither.strength
}

/// Quantize a linear colour: nearest palette entry when
/// a palette is configured, else per-channel posterize.
/// `offset` is the dither threshold offset, applied in
/// linear space before the snap.
fn quantize(cfg: &DotFilterConfig, palette_lin: &[[f32; 3]], c: [f32; 3], offset: f32) -> [f32; 3] {
    let shifted = [c[0] + offset, c[1] + offset, c[2] + offset];
    if !palette_lin.is_empty() {
        let mut best = palette_lin[0];
        let mut best_d = f32::INFINITY;
        for p in palette_lin {
            let d = (shifted[0] - p[0]).powi(2)
                + (shifted[1] - p[1]).powi(2)
                + (shifted[2] - p[2]).powi(2);
            if d < best_d {
                best_d = d;
                best = *p;
            }
        }
        best
    } else {
        let steps = cfg.posterize_steps.max(2) as f32;
        [
            (shifted[0].clamp(0.0, 1.0) * steps).round() / steps,
            (shifted[1].clamp(0.0, 1.0) * steps).round() / steps,
            (shifted[2].clamp(0.0, 1.0) * steps).round() / steps,
        ]
    }
}

/// Point-sample one source pixel for internal pixel
/// (ix, iy): the centre of its source block. Point
/// sampling is the trial's named downsample (DESIGN §5).
fn point_sample<T: Copy>(src: &[T], sw: u32, sh: u32, iw: u32, ih: u32, ix: u32, iy: u32) -> T {
    let sx = ((2 * ix + 1) * sw / (2 * iw)).min(sw - 1);
    let sy = ((2 * iy + 1) * sh / (2 * ih)).min(sh - 1);
    src[(sy * sw + sx) as usize]
}

/// The downsampled internal-resolution G-buffer.
struct Internal {
    w: u32,
    h: u32,
    albedo: Vec<[f32; 3]>,
    normal: Vec<[f32; 3]>,
    depth: Vec<f32>,
    position: Vec<[f32; 3]>,
    shadow: Vec<f32>,
    material: Vec<u8>,
}

fn downsample(gb: &GBuffer, cfg: &DotFilterConfig) -> Internal {
    let (iw, ih) = (cfg.internal_width, cfg.internal_height);
    let n = (iw * ih) as usize;
    let mut out = Internal {
        w: iw,
        h: ih,
        albedo: vec![[0.0; 3]; n],
        normal: vec![[0.0; 3]; n],
        depth: vec![0.0; n],
        position: vec![[0.0; 3]; n],
        shadow: vec![0.0; n],
        material: vec![0; n],
    };
    for iy in 0..ih {
        for ix in 0..iw {
            let i = (iy * iw + ix) as usize;
            out.albedo[i] = point_sample(&gb.albedo, gb.width, gb.height, iw, ih, ix, iy);
            out.normal[i] = point_sample(&gb.normal, gb.width, gb.height, iw, ih, ix, iy);
            out.depth[i] = point_sample(&gb.depth, gb.width, gb.height, iw, ih, ix, iy);
            out.position[i] = point_sample(&gb.position, gb.width, gb.height, iw, ih, ix, iy);
            out.shadow[i] = point_sample(&gb.shadow, gb.width, gb.height, iw, ih, ix, iy);
            out.material[i] = point_sample(&gb.material, gb.width, gb.height, iw, ih, ix, iy);
        }
    }
    out
}

/// The cel band for a light value: count of thresholds
/// below it. With ramp_steps == 1 there are no
/// thresholds and everything is band 0.
fn band_of(cfg: &DotFilterConfig, light: f32) -> usize {
    cfg.ramp_thresholds.iter().filter(|t| light >= **t).count()
}

/// Shade + quantize the internal frame (no outlines, no
/// upscale). Exposed for the proving tests: every output
/// pixel of this stage is a palette colour by
/// construction.
pub fn shade_internal(gb: &GBuffer, cfg: &DotFilterConfig) -> Result<Image, RenderError> {
    cfg.validate()?;
    let g = downsample(gb, cfg);
    let palette_lin = palette_linear(&cfg.palette);
    let light_dir = normalize3(cfg.light_dir);
    let (iw, ih) = (g.w, g.h);
    let mut rgba = vec![0_u8; (iw * ih * 4) as usize];
    for iy in 0..ih {
        for ix in 0..iw {
            let i = (iy * iw + ix) as usize;
            let mat = cfg.material(g.material[i]);
            let albedo = g.albedo[i];
            let shaded = if mat.flat {
                albedo
            } else {
                // Perturb the geometric normal toward the
                // authored detail by normal_strength: at
                // strength 1 the buffer normal is used
                // as-is; below 1 it flattens toward the
                // view-facing axis. (The bench buffer IS
                // the normal-mapped normal.)
                let n = normalize3(g.normal[i]);
                let n = normalize3([
                    n[0] * cfg.normal_strength,
                    n[1] * cfg.normal_strength,
                    n[2] * cfg.normal_strength + (1.0 - cfg.normal_strength),
                ]);
                let ndl = dot3(n, light_dir).clamp(0.0, 1.0);
                let key = ndl * g.shadow[i].clamp(0.0, 1.0);
                // Light value in [0,1]: ambient floor plus
                // the key's share, used only to pick the
                // band; the band tint carries the colour.
                let amb = (cfg.ambient_tint[0] + cfg.ambient_tint[1] + cfg.ambient_tint[2]) / 3.0;
                let light = (amb + key * (1.0 - amb)).clamp(0.0, 1.0);
                let band = band_of(cfg, light);
                let tint = mat.band_tints[band];
                [
                    albedo[0] * tint[0] * (0.35 + 0.65 * key + amb),
                    albedo[1] * tint[1] * (0.35 + 0.65 * key + amb),
                    albedo[2] * tint[2] * (0.35 + 0.65 * key + amb),
                ]
            };
            let offset = if mat.dither {
                let footprint = texel_footprint(&g, ix, iy);
                dither_offset(cfg, ix, iy, g.position[i], g.normal[i], footprint)
            } else {
                0.0
            };
            let q = quantize(cfg, &palette_lin, shaded, offset);
            let at = i * 4;
            rgba[at] = (linear_to_srgb(q[0].clamp(0.0, 1.0)) * 255.0).round() as u8;
            rgba[at + 1] = (linear_to_srgb(q[1].clamp(0.0, 1.0)) * 255.0).round() as u8;
            rgba[at + 2] = (linear_to_srgb(q[2].clamp(0.0, 1.0)) * 255.0).round() as u8;
            rgba[at + 3] = 255;
        }
    }
    Image::new(iw, ih, rgba)
}

/// Depth discontinuity between two pixels, in log space
/// (ratio-based, so the threshold is distance-fair).
fn depth_edge(a: f32, b: f32) -> f32 {
    if !a.is_finite() && !b.is_finite() {
        0.0
    } else if !a.is_finite() || !b.is_finite() {
        f32::INFINITY
    } else {
        (a.max(1e-4).ln() - b.max(1e-4).ln()).abs()
    }
}

/// Apply outlines + convex highlights to a shaded
/// internal frame, from the internal G-buffer's depth
/// and normals. Lines are exactly one art pixel: the
/// 4-neighbour kernel marks the pixel itself, never a
/// neighbourhood.
fn apply_outlines(img: &mut Image, g: &Internal, cfg: &DotFilterConfig) {
    let (iw, ih) = (g.w, g.h);
    let oc = cfg.outline;
    let outline_lin = [
        srgb_to_linear(oc.color[0] as f32 / 255.0),
        srgb_to_linear(oc.color[1] as f32 / 255.0),
        srgb_to_linear(oc.color[2] as f32 / 255.0),
    ];
    let hi_lin = [
        srgb_to_linear(oc.highlight_color[0] as f32 / 255.0),
        srgb_to_linear(oc.highlight_color[1] as f32 / 255.0),
        srgb_to_linear(oc.highlight_color[2] as f32 / 255.0),
    ];
    let normals: Vec<[f32; 3]> = g.normal.iter().map(|n| normalize3(*n)).collect();
    let at = |x: u32, y: u32| (y * iw + x) as usize;
    let mut marks: Vec<u8> = vec![0; (iw * ih) as usize]; // 0 none, 1 highlight, 2 outline
    for y in 0..ih {
        for x in 0..iw {
            let i = at(x, y);
            let n0 = normals[i];
            let mut max_depth_edge = 0.0_f32;
            let mut max_normal_angle = 0.0_f32;
            // Convexity witness (view-true, no camera
            // frame needed): along an axis, this pixel is
            // CLOSER than both neighbours while the normal
            // turns by a highlight-band angle — a ridge
            // bulging toward the viewer, as opposed to a
            // concave crease, where the centre is farther.
            let mut convex = false;
            let angle_to = |j: usize| dot3(n0, normals[j]).clamp(-1.0, 1.0).acos();
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx >= iw || ny >= ih {
                    continue;
                }
                let j = at(nx, ny);
                max_depth_edge = max_depth_edge.max(depth_edge(g.depth[i], g.depth[j]));
                max_normal_angle = max_normal_angle.max(angle_to(j));
            }
            for (a, b) in [
                ((x.wrapping_sub(1), y), (x + 1, y)),
                ((x, y.wrapping_sub(1)), (x, y + 1)),
            ] {
                if a.0 >= iw || a.1 >= ih || b.0 >= iw || b.1 >= ih {
                    continue;
                }
                let (ja, jb) = (at(a.0, a.1), at(b.0, b.1));
                let ang = angle_to(ja).max(angle_to(jb));
                if ang > oc.highlight_threshold
                    && ang <= oc.normal_threshold
                    && g.depth[i] <= g.depth[ja]
                    && g.depth[i] <= g.depth[jb]
                {
                    convex = true;
                }
            }
            if max_depth_edge > oc.depth_threshold || max_normal_angle > oc.normal_threshold {
                marks[i] = 2;
            } else if max_normal_angle > oc.highlight_threshold && convex {
                marks[i] = 1;
            }
        }
    }
    for (i, mark) in marks.iter().enumerate() {
        if *mark == 0 {
            continue;
        }
        let px = img.pixel((i as u32) % iw, (i as u32) / iw);
        let cur_lin = [
            srgb_to_linear(px[0] as f32 / 255.0),
            srgb_to_linear(px[1] as f32 / 255.0),
            srgb_to_linear(px[2] as f32 / 255.0),
        ];
        let out_lin = if *mark == 2 {
            match oc.mode {
                OutlineMode::Fixed => outline_lin,
                OutlineMode::DarkenSurface => [
                    cur_lin[0] * oc.darken_factor,
                    cur_lin[1] * oc.darken_factor,
                    cur_lin[2] * oc.darken_factor,
                ],
            }
        } else {
            let s = oc.highlight_strength.clamp(0.0, 1.0);
            [
                cur_lin[0] + (hi_lin[0] - cur_lin[0]) * s,
                cur_lin[1] + (hi_lin[1] - cur_lin[1]) * s,
                cur_lin[2] + (hi_lin[2] - cur_lin[2]) * s,
            ]
        };
        let atb = i * 4;
        img.rgba[atb] = (linear_to_srgb(out_lin[0].clamp(0.0, 1.0)) * 255.0).round() as u8;
        img.rgba[atb + 1] = (linear_to_srgb(out_lin[1].clamp(0.0, 1.0)) * 255.0).round() as u8;
        img.rgba[atb + 2] = (linear_to_srgb(out_lin[2].clamp(0.0, 1.0)) * 255.0).round() as u8;
    }
}

/// Upscale the internal frame by the config factor,
/// applying the snap shift-back (in internal pixels)
/// when enabled.
fn upscale(img: &Image, cfg: &DotFilterConfig, meta: &FrameMeta) -> Image {
    let f = cfg.upscale_factor;
    let (ow, oh) = (img.width * f, img.height * f);
    let (iw, ih) = (img.width as f32, img.height as f32);
    let shift = if cfg.subpixel_shift {
        meta.shift_px
    } else {
        [0.0, 0.0]
    };
    let mut rgba = vec![0_u8; (ow * oh * 4) as usize];
    for oy in 0..oh {
        for ox in 0..ow {
            // Continuous internal-space coordinate of
            // this output pixel's centre, shifted back.
            let cx = (ox as f32 + 0.5) / f as f32 + shift[0];
            let cy = (oy as f32 + 0.5) / f as f32 + shift[1];
            let px = match cfg.upscale {
                UpscaleMode::Nearest => {
                    let ix = (cx.floor() as i32).clamp(0, img.width as i32 - 1) as u32;
                    let iy = (cy.floor() as i32).clamp(0, img.height as i32 - 1) as u32;
                    img.pixel(ix, iy)
                }
                UpscaleMode::Sharp => {
                    // Sharp bilinear: hold the texel
                    // centre hard, soften only across the
                    // boundary (smoothstep of the fraction
                    // within half a texel of the edge).
                    let sharp = |c: f32, n: f32| -> f32 {
                        let base = c.floor();
                        let frac = c - base;
                        let t = ((frac - 0.25) / 0.5).clamp(0.0, 1.0);
                        let s = t * t * (3.0 - 2.0 * t);
                        (base + s).clamp(0.0, n - 1.0)
                    };
                    let fx = sharp(cx - 0.5, iw) + 0.5;
                    let fy = sharp(cy - 0.5, ih) + 0.5;
                    let x0 = (fx.floor() as i32).clamp(0, img.width as i32 - 1);
                    let y0 = (fy.floor() as i32).clamp(0, img.height as i32 - 1);
                    let x1 = (x0 + 1).min(img.width as i32 - 1);
                    let y1 = (y0 + 1).min(img.height as i32 - 1);
                    let tx = (fx - fx.floor()).clamp(0.0, 1.0);
                    let ty = (fy - fy.floor()).clamp(0.0, 1.0);
                    let p00 = img.pixel(x0 as u32, y0 as u32);
                    let p10 = img.pixel(x1 as u32, y0 as u32);
                    let p01 = img.pixel(x0 as u32, y1 as u32);
                    let p11 = img.pixel(x1 as u32, y1 as u32);
                    let mut out = [0_u8; 4];
                    for ch in 0..4 {
                        let v = (p00[ch] as f32 * (1.0 - tx) + p10[ch] as f32 * tx) * (1.0 - ty)
                            + (p01[ch] as f32 * (1.0 - tx) + p11[ch] as f32 * tx) * ty;
                        out[ch] = v.round().clamp(0.0, 255.0) as u8;
                    }
                    out
                }
            };
            let at = ((oy * ow + ox) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(&px);
        }
    }
    Image {
        width: ow,
        height: oh,
        rgba,
    }
}

/// The whole chain: G-buffer in, display frame out.
/// Returns (internal frame, upscaled frame).
pub fn apply(
    gb: &GBuffer,
    cfg: &DotFilterConfig,
    meta: &FrameMeta,
) -> Result<(Image, Image), RenderError> {
    let mut internal = shade_internal(gb, cfg)?;
    let g = downsample(gb, cfg);
    apply_outlines(&mut internal, &g, cfg);
    let mut out = upscale(&internal, cfg, meta);
    if cfg.overlay {
        draw_overlay(&mut out, cfg);
    }
    Ok((internal, out))
}

/// Fraction of masked pixels whose summed absolute RGB
/// delta between two frames exceeds 0.08 (the estate
/// changed-fraction definition, compare.rs) — the
/// shimmer lint. The mask is in internal-frame space.
pub fn masked_changed_fraction(a: &Image, b: &Image, mask: &[bool]) -> Result<f64, RenderError> {
    if a.width != b.width || a.height != b.height {
        return Err(RenderError::Document("lint: frame sizes differ".into()));
    }
    let n = (a.width * a.height) as usize;
    if mask.len() != n {
        return Err(RenderError::Document(format!(
            "lint: mask {} for {} pixels",
            mask.len(),
            n
        )));
    }
    let mut total = 0_u64;
    let mut changed = 0_u64;
    for (i, &masked) in mask.iter().enumerate() {
        if !masked {
            continue;
        }
        total += 1;
        let at = i * 4;
        let d = ((a.rgba[at] as i32 - b.rgba[at] as i32).abs()
            + (a.rgba[at + 1] as i32 - b.rgba[at + 1] as i32).abs()
            + (a.rgba[at + 2] as i32 - b.rgba[at + 2] as i32).abs()) as f32
            / 255.0;
        if d > 0.08 {
            changed += 1;
        }
    }
    if total == 0 {
        return Ok(0.0);
    }
    Ok(changed as f64 / total as f64)
}

// ----------------------------------------------------------------
// The debug-overlay panel: the hand surface. It draws the
// config's own values onto the frame, in the reference's
// overlay idiom (a small block of toggles, top-left). The
// panel is a pure function of the config — what you see is
// exactly what the code surface holds.

/// 5x7 bitmap glyphs, rows top to bottom, '#' = set.
fn glyph(ch: char) -> Option<[&'static str; 7]> {
    let g = match ch {
        'A' => [
            "  #  ", " # # ", "#   #", "#####", "#   #", "#   #", "#   #",
        ],
        'B' => [
            "#### ", "#   #", "#   #", "#### ", "#   #", "#   #", "#### ",
        ],
        'C' => [
            " ### ", "#   #", "#    ", "#    ", "#    ", "#   #", " ### ",
        ],
        'D' => [
            "#### ", "#   #", "#   #", "#   #", "#   #", "#   #", "#### ",
        ],
        'E' => [
            "#####", "#    ", "#    ", "#### ", "#    ", "#    ", "#####",
        ],
        'F' => [
            "#####", "#    ", "#    ", "#### ", "#    ", "#    ", "#    ",
        ],
        'G' => [
            " ### ", "#   #", "#    ", "#  ##", "#   #", "#   #", " ### ",
        ],
        'H' => [
            "#   #", "#   #", "#   #", "#####", "#   #", "#   #", "#   #",
        ],
        'I' => [
            " ### ", "  #  ", "  #  ", "  #  ", "  #  ", "  #  ", " ### ",
        ],
        'J' => [
            "#####", "    #", "    #", "    #", "    #", "#   #", " ### ",
        ],
        'K' => [
            "#   #", "#  # ", "# #  ", "##   ", "# #  ", "#  # ", "#   #",
        ],
        'L' => [
            "#    ", "#    ", "#    ", "#    ", "#    ", "#    ", "#####",
        ],
        'M' => [
            "#   #", "## ##", "# # #", "# # #", "#   #", "#   #", "#   #",
        ],
        'N' => [
            "#   #", "##  #", "# # #", "#  ##", "#   #", "#   #", "#   #",
        ],
        'O' => [
            " ### ", "#   #", "#   #", "#   #", "#   #", "#   #", " ### ",
        ],
        'P' => [
            "#### ", "#   #", "#   #", "#### ", "#    ", "#    ", "#    ",
        ],
        'Q' => [
            " ### ", "#   #", "#   #", "#   #", "# # #", "#  # ", " ## #",
        ],
        'R' => [
            "#### ", "#   #", "#   #", "#### ", "# #  ", "#  # ", "#   #",
        ],
        'S' => [
            " ####", "#    ", "#    ", " ### ", "    #", "    #", "#### ",
        ],
        'T' => [
            "#####", "  #  ", "  #  ", "  #  ", "  #  ", "  #  ", "  #  ",
        ],
        'U' => [
            "#   #", "#   #", "#   #", "#   #", "#   #", "#   #", " ### ",
        ],
        'V' => [
            "#   #", "#   #", "#   #", "#   #", "#   #", " # # ", "  #  ",
        ],
        'W' => [
            "#   #", "#   #", "#   #", "# # #", "# # #", "## ##", "#   #",
        ],
        'X' => [
            "#   #", " # # ", " # # ", "  #  ", " # # ", " # # ", "#   #",
        ],
        'Y' => [
            "#   #", "#   #", " # # ", "  #  ", "  #  ", "  #  ", "  #  ",
        ],
        'Z' => [
            "#####", "    #", "   # ", "  #  ", " #   ", "#    ", "#####",
        ],
        '0' => [
            " ### ", "#  ##", "# # #", "##  #", "#   #", "#   #", " ### ",
        ],
        '1' => [
            "  #  ", " ##  ", "# #  ", "  #  ", "  #  ", "  #  ", "#####",
        ],
        '2' => [
            " ### ", "#   #", "    #", "   # ", "  #  ", " #   ", "#####",
        ],
        '3' => [
            "#####", "   # ", "  #  ", "   # ", "    #", "#   #", " ### ",
        ],
        '4' => [
            "   # ", "  ## ", " # # ", "#  # ", "#####", "   # ", "   # ",
        ],
        '5' => [
            "#####", "#    ", "#### ", "    #", "    #", "#   #", " ### ",
        ],
        '6' => [
            " ### ", "#    ", "#    ", "#### ", "#   #", "#   #", " ### ",
        ],
        '7' => [
            "#####", "    #", "   # ", "   # ", "  #  ", "  #  ", "  #  ",
        ],
        '8' => [
            " ### ", "#   #", "#   #", " ### ", "#   #", "#   #", " ### ",
        ],
        '9' => [
            " ### ", "#   #", "#   #", " ####", "    #", "    #", " ### ",
        ],
        ' ' => [
            "     ", "     ", "     ", "     ", "     ", "     ", "     ",
        ],
        '.' => [
            "     ", "     ", "     ", "     ", "     ", " ##  ", " ##  ",
        ],
        ':' => [
            "     ", " ##  ", " ##  ", "     ", " ##  ", " ##  ", "     ",
        ],
        '/' => [
            "    #", "    #", "   # ", "  #  ", " #   ", "#    ", "#    ",
        ],
        '+' => [
            "     ", "  #  ", "  #  ", "#####", "  #  ", "  #  ", "     ",
        ],
        '-' => [
            "     ", "     ", "     ", "#####", "     ", "     ", "     ",
        ],
        '=' => [
            "     ", "     ", "#####", "     ", "#####", "     ", "     ",
        ],
        '%' => [
            "##   #", "##  # ", "    # ", "   #  ", "  #   ", " #  ##", "#   ##",
        ],
        '(' => [
            "   ##", "  #  ", " #   ", " #   ", " #   ", "  #  ", "   ##",
        ],
        ')' => [
            "##   ", "  #  ", "   # ", "   # ", "   # ", "  #  ", "##   ",
        ],
        '_' => [
            "     ", "     ", "     ", "     ", "     ", "     ", "#####",
        ],
        _ => return None,
    };
    Some(g)
}

fn draw_text(img: &mut Image, x0: u32, y0: u32, scale: u32, text: &str, rgb: [u8; 3]) {
    let mut cx = x0;
    for ch in text.chars() {
        let up = ch.to_ascii_uppercase();
        if let Some(g) = glyph(up) {
            for (row, line) in g.iter().enumerate() {
                for (col, b) in line.chars().enumerate() {
                    if b == '#' {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let x = cx + col as u32 * scale + dx;
                                let y = y0 + row as u32 * scale + dy;
                                if x < img.width && y < img.height {
                                    let at = ((y * img.width + x) * 4) as usize;
                                    img.rgba[at] = rgb[0];
                                    img.rgba[at + 1] = rgb[1];
                                    img.rgba[at + 2] = rgb[2];
                                    img.rgba[at + 3] = 255;
                                }
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

fn fill_rect(img: &mut Image, x0: u32, y0: u32, w: u32, h: u32, rgb: [u8; 3], alpha: u8) {
    for y in y0..(y0 + h).min(img.height) {
        for x in x0..(x0 + w).min(img.width) {
            let at = ((y * img.width + x) * 4) as usize;
            let a = alpha as u32;
            for ch in 0..3 {
                img.rgba[at + ch] =
                    ((img.rgba[at + ch] as u32 * (255 - a) + rgb[ch] as u32 * a) / 255) as u8;
            }
        }
    }
}

fn on_off(b: bool) -> &'static str {
    if b {
        "ON"
    } else {
        "OFF"
    }
}

fn step_name(s: StepRate) -> &'static str {
    match s {
        StepRate::Ones => "ONES",
        StepRate::Twos => "TWOS",
        StepRate::Threes => "THREES",
    }
}

/// The panel's lines, from the config alone. The panel
/// the Owner sees and the config the code reads are the
/// same values, printed by the same function.
pub fn panel_lines(cfg: &DotFilterConfig) -> Vec<String> {
    let dither = match cfg.dither.mode {
        DitherMode::Off => "OFF".to_string(),
        DitherMode::Bayer4 => format!(
            "BAYER4 {} {:.2}",
            match cfg.dither.space {
                DitherSpace::Screen => "SCREEN",
                DitherSpace::Surface => "SURFACE",
            },
            cfg.dither.strength
        ),
        DitherMode::Noise => format!(
            "NOISE {} {:.2}",
            match cfg.dither.space {
                DitherSpace::Screen => "SCREEN",
                DitherSpace::Surface => "SURFACE",
            },
            cfg.dither.strength
        ),
    };
    vec![
        "DOT FILTER".to_string(),
        format!("RES {}X{}", cfg.internal_width, cfg.internal_height),
        format!(
            "UPSCALE {} X{}",
            match cfg.upscale {
                UpscaleMode::Nearest => "NEAREST",
                UpscaleMode::Sharp => "SHARP",
            },
            cfg.upscale_factor
        ),
        format!("RAMP {}", cfg.ramp_steps),
        format!("PALETTE {}", cfg.palette.len()),
        format!("DITHER {}", dither),
        format!(
            "OUTLINE D{:.2} N{:.2}",
            cfg.outline.depth_threshold, cfg.outline.normal_threshold
        ),
        format!(
            "SNAP {} SHIFT {}",
            on_off(cfg.camera_snap),
            on_off(cfg.subpixel_shift)
        ),
        format!(
            "STEP CHAR {} PROP {}",
            step_name(cfg.step_rates.character),
            step_name(cfg.step_rates.props)
        ),
        format!("TEXEL {}", cfg.texel_density),
    ]
}

/// Draw the debug-overlay panel onto an output frame:
/// a translucent dark block, top-left, with the config's
/// values in the estate's overlay idiom.
pub fn draw_overlay(img: &mut Image, cfg: &DotFilterConfig) {
    let lines = panel_lines(cfg);
    let scale = (img.width / 480).max(1);
    let line_h = 9 * scale;
    let w = 6 * scale * (lines.iter().map(|l| l.len()).max().unwrap_or(0) as u32) + 8 * scale;
    let h = line_h * lines.len() as u32 + 8 * scale;
    fill_rect(img, 6 * scale, 6 * scale, w, h, [8, 6, 16], 178);
    for (i, line) in lines.iter().enumerate() {
        draw_text(
            img,
            10 * scale,
            10 * scale + i as u32 * line_h,
            scale,
            line,
            [240, 236, 255],
        );
    }
}

/// The internal-resolution material indices (the lint's
/// masks are built from these).
pub fn internal_material(gb: &GBuffer, cfg: &DotFilterConfig) -> Vec<u8> {
    downsample(gb, cfg).material
}

#[cfg(test)]
mod surface_cell_tests {
    use super::surface_cell;

    #[test]
    fn dominant_axis_selects_the_facing_plane() {
        // Floor (normal +Y): cells run over X and Z; a
        // change in Y alone must not move the cell.
        let a = surface_cell([1.0, 0.0, 2.0], [0.0, 1.0, 0.0], 8.0, 0.0);
        let b = surface_cell([1.0, 9.0, 2.0], [0.0, 1.0, 0.0], 8.0, 0.0);
        assert_eq!(a, b);
        assert_eq!(a, (8, 16));
        // Wall facing +Z: cells run over X and Y (the
        // pre-cure XZ-only projection made this cell
        // constant along Y — the striping defect).
        let c = surface_cell([1.0, 2.0, 5.0], [0.0, 0.0, 1.0], 8.0, 0.0);
        let d = surface_cell([1.0, 3.0, 5.0], [0.0, 0.0, 1.0], 8.0, 0.0);
        assert_eq!(c, (8, 16));
        assert_eq!(d, (8, 24));
        // Wall facing +X: cells run over Z and Y.
        let e = surface_cell([5.0, 2.0, 1.0], [1.0, 0.0, 0.0], 8.0, 0.0);
        assert_eq!(e, (8, 16));
    }

    #[test]
    fn ties_break_y_over_z_over_x() {
        // |ny| == |nz| > |nx|: the Y projection wins.
        let n = [
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ];
        let cell = surface_cell([1.0, 2.0, 3.0], n, 8.0, 0.0);
        assert_eq!(cell, (8, 24)); // (x, z), not (x, y) = (8, 16)
        // |nz| == |nx| > |ny|: the Z projection wins.
        let n = [
            std::f32::consts::FRAC_1_SQRT_2,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ];
        let cell = surface_cell([1.0, 2.0, 3.0], n, 8.0, 0.0);
        assert_eq!(cell, (8, 16)); // (x, y), not (z, y) = (24, 16)
    }

    #[test]
    fn cell_is_a_pure_function_of_the_surface_point() {
        // The same world point under two different
        // "cameras" (nothing else in the signature) must
        // give the same cell — the crawl cure's contract.
        let pos = [3.25, 1.5, -2.75];
        let n = [0.0, 0.0, 1.0];
        assert_eq!(
            surface_cell(pos, n, 8.0, 0.0),
            surface_cell(pos, n, 8.0, 0.0)
        );
        // Negative coordinates floor, never truncate
        // toward zero: -2.75 * 8 = -22 exactly on a
        // boundary; -2.76 * 8 = -22.08 floors to -23.
        assert_eq!(surface_cell([-2.75, 0.0, 0.0], n, 8.0, 0.0), (-22, 0));
        assert_eq!(surface_cell([-2.76, 0.0, 0.0], n, 8.0, 0.0), (-23, 0));
    }

    #[test]
    fn footprint_floor_keeps_cells_at_art_texel_scale() {
        let n = [0.0, 0.0, 1.0];
        // Near surface (footprint too small to reach the
        // floor): the config density rules — cell 1/8.
        assert_eq!(surface_cell([1.0, 2.0, 5.0], n, 8.0, 0.0), (8, 16));
        assert_eq!(surface_cell([1.0, 2.0, 5.0], n, 8.0, 0.01), (8, 16));
        // Mid-distance (footprint 0.05): the floor takes
        // over — cell 0.4 world units.
        assert_eq!(surface_cell([1.0, 2.0, 5.0], n, 8.0, 0.05), (2, 5));
        // Distant surface (footprint 0.25 world units per
        // texel, the sky dome's class): the cell grows to
        // 8 texels = 2 world units, so a surface point's
        // per-frame sample motion stays under one cell
        // and the pattern reads as a painted halftone
        // instead of re-rolled noise.
        assert_eq!(surface_cell([1.0, 2.0, 5.0], n, 8.0, 0.25), (0, 1));
        // A zero density is a degenerate config, not a
        // NaN: the named fallback is the single global
        // cell (a uniform offset).
        assert_eq!(surface_cell([1.0, 2.0, 5.0], n, 0.0, 0.0), (0, 0));
    }

    #[test]
    fn non_finite_position_maps_to_the_named_fallback() {
        let n = [0.0, 1.0, 0.0];
        assert_eq!(surface_cell([f32::INFINITY, 0.0, 0.0], n, 8.0, 0.0), (0, 0));
        assert_eq!(surface_cell([f32::NAN, 0.0, 0.0], n, 8.0, 0.0), (0, 0));
        assert_eq!(
            surface_cell([0.0, 0.0, f32::NEG_INFINITY], n, 8.0, 0.0),
            (0, 0)
        );
    }
}
