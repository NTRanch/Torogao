//! The CPU rasterizer: measurement-grade rendering of an
//! evaluated rig, in the estate's existing idiom — pixel-
//! centre coverage, bilinear texture sampling with
//! clamp-to-border, per-draw quantization to RGBA8, normal
//! alpha blending. The canvas fits the evaluated geometry
//! bounds, so a render is a pure function of the evaluation:
//! twin runs are byte-identical by construction.
//!
//! Drawables are drawn in evaluated draw order. Clipping
//! masks apply by default (`RenderOptions` can switch
//! them off for measurement): a masked drawable's alpha is
//! multiplied per-pixel by the accumulated alpha of its
//! mask-source drawables rendered in the same view (alpha-
//! over accumulation into an f32 buffer). Mask sources
//! also draw normally in the main pass, as they do in the
//! format's runtime; a mask source's own masks are not
//! applied inside the mask buffer. Drawable blend modes
//! beyond normal are not modelled; the flags byte is
//! carried, not interpreted.

use crate::error::{Live2dError, Result};
use crate::eval::Evaluation;
use crate::moc3::Moc3;

/// A decoded RGBA8 texture, rows top-down.
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    /// RGBA bytes, `width * height * 4`, row-major from the
    /// top row.
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Decode a PNG texture from a file.
    pub fn load(path: &std::path::Path) -> Result<Texture> {
        let image = image::open(path)
            .map_err(|error| {
                Live2dError::new(
                    "io",
                    format!("cannot decode texture {}: {error}", path.display()),
                )
            })?
            .to_rgba8();
        let (width, height) = image.dimensions();
        Ok(Texture {
            width,
            height,
            rgba: image.into_raw(),
        })
    }

    /// A solid-colour texture (tests and headless gates use
    /// it where no atlas file exists).
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Texture {
        let mut bytes = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            bytes.extend_from_slice(&rgba);
        }
        Texture {
            width,
            height,
            rgba: bytes,
        }
    }

    fn texel(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return [0.0; 4];
        }
        let at = ((y as u32 * self.width + x as u32) * 4) as usize;
        [
            self.rgba[at] as f32 / 255.0,
            self.rgba[at + 1] as f32 / 255.0,
            self.rgba[at + 2] as f32 / 255.0,
            self.rgba[at + 3] as f32 / 255.0,
        ]
    }

    /// Bilinear sample at normalized UV, clamp-to-border.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let fx = u * self.width as f32 - 0.5;
        let fy = v * self.height as f32 - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let mut out = [0.0_f32; 4];
        for (dx, wx) in [(0_i32, 1.0 - tx), (1_i32, tx)] {
            for (dy, wy) in [(0_i32, 1.0 - ty), (1_i32, ty)] {
                let w = wx * wy;
                if w == 0.0 {
                    continue;
                }
                let texel = self.texel(x0 + dx, y0 + dy);
                for channel in 0..4 {
                    out[channel] += texel[channel] * w;
                }
            }
        }
        out
    }
}

/// An RGBA8 canvas, rows top-down, transparent at birth.
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// RGBA bytes, row-major from the top row.
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![0; width * height * 4],
        }
    }

    /// Pixels with any non-zero channel — the readback's
    /// non-blank measure.
    pub fn non_blank(&self) -> usize {
        self.pixels
            .chunks_exact(4)
            .filter(|pixel| pixel.iter().any(|channel| *channel != 0))
            .count()
    }

    /// FNV-1a 64 over the pixel bytes, as 16 hex chars — the
    /// frame hash gates compare for twin-run determinism.
    pub fn frame_hash(&self) -> String {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in &self.pixels {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    /// Encode the canvas as a PNG file.
    pub fn save_png(&self, path: &std::path::Path) -> Result<()> {
        let image =
            image::RgbaImage::from_raw(self.width as u32, self.height as u32, self.pixels.clone())
                .ok_or_else(|| Live2dError::new("io", "canvas does not encode as an image"))?;
        image.save(path).map_err(|error| {
            Live2dError::new("io", format!("cannot write {}: {error}", path.display()))
        })?;
        Ok(())
    }

    fn blend_pixel(&mut self, x: usize, y: usize, source: [f32; 4]) {
        let at = (y * self.width + x) * 4;
        let inverse = 1.0 - source[3];
        for channel in 0..4 {
            let under = self.pixels[at + channel] as f32 / 255.0;
            let value = source[channel] + under * inverse;
            self.pixels[at + channel] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

/// Render switches. The default applies clipping masks;
/// the off leg is the measurement baseline (the v1
/// behaviour) for isolating what masks contribute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOptions {
    pub apply_masks: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { apply_masks: true }
    }
}

/// Render an evaluation into a `width` × `height` canvas
/// with the default options (clipping masks applied).
/// The view fits the evaluated geometry's bounding box with
/// a 5% margin, preserving aspect; model y-up maps to canvas
/// rows top-down. Textures are indexed by the drawables'
/// texture numbers; a drawable whose texture is absent is
/// refused by name rather than drawn in a substitute colour.
pub fn render(
    moc3: &Moc3,
    evaluation: &Evaluation,
    textures: &[Texture],
    width: usize,
    height: usize,
) -> Result<Canvas> {
    render_with_options(
        moc3,
        evaluation,
        textures,
        width,
        height,
        &RenderOptions::default(),
    )
}

/// Render an evaluation with explicit options.
pub fn render_with_options(
    moc3: &Moc3,
    evaluation: &Evaluation,
    textures: &[Texture],
    width: usize,
    height: usize,
    options: &RenderOptions,
) -> Result<Canvas> {
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for drawable in &evaluation.drawables {
        for pair in drawable.positions.chunks_exact(2) {
            min_x = min_x.min(pair[0]);
            max_x = max_x.max(pair[0]);
            min_y = min_y.min(pair[1]);
            max_y = max_y.max(pair[1]);
        }
    }
    if !min_x.is_finite() {
        return Err(Live2dError::invalid_model(
            "evaluation carries no geometry to render",
        ));
    }
    let span_x = (max_x - min_x).max(1e-6);
    let span_y = (max_y - min_y).max(1e-6);
    let scale = ((width as f32 / span_x).min(height as f32 / span_y)) * 0.95;
    let centre_x = (min_x + max_x) / 2.0;
    let centre_y = (min_y + max_y) / 2.0;
    let to_pixel = |x: f32, y: f32| -> (f32, f32) {
        (
            (x - centre_x) * scale + width as f32 / 2.0,
            height as f32 / 2.0 - (y - centre_y) * scale,
        )
    };

    let points_of = |index: usize| -> Vec<(f32, f32)> {
        evaluation.drawables[index]
            .positions
            .chunks_exact(2)
            .map(|pair| to_pixel(pair[0], pair[1]))
            .collect()
    };
    let texture_of = |drawable: &crate::moc3::Drawable| -> Result<&Texture> {
        textures.get(drawable.texture as usize).ok_or_else(|| {
            Live2dError::invalid_model(format!(
                "drawable '{}' names texture {}, but {} textures were supplied",
                drawable.id,
                drawable.texture,
                textures.len()
            ))
        })
    };

    let mut canvas = Canvas::new(width, height);
    // Mask alpha buffers, built lazily per distinct mask
    // list and shared by every drawable naming the same
    // sources.
    let mut mask_buffers: std::collections::HashMap<Vec<i32>, Vec<f32>> =
        std::collections::HashMap::new();
    for evaluated in evaluation.render_order() {
        let drawable = &moc3.drawables[evaluated.index];
        let texture = texture_of(drawable)?;
        let opacity = evaluated.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            continue;
        }
        if options.apply_masks
            && drawable.has_real_mask()
            && !mask_buffers.contains_key(&drawable.masks)
        {
            let mut buffer = vec![0.0_f32; width * height];
            for source in drawable.masks.iter().filter(|mask| **mask >= 0) {
                let source = *source as usize;
                let source_drawable = &moc3.drawables[source];
                let source_evaluated = &evaluation.drawables[source];
                let source_opacity = source_evaluated.opacity.clamp(0.0, 1.0);
                if source_opacity <= 0.0 {
                    continue;
                }
                let source_texture = texture_of(source_drawable)?;
                let source_points = points_of(source);
                for triangle in source_drawable.indices.chunks_exact(3) {
                    let (a, b, c) = (
                        triangle[0] as usize,
                        triangle[1] as usize,
                        triangle[2] as usize,
                    );
                    rasterize(
                        &mut RasterTarget::Alpha(&mut buffer),
                        width,
                        height,
                        [source_points[a], source_points[b], source_points[c]],
                        [
                            (source_drawable.uvs[a * 2], source_drawable.uvs[a * 2 + 1]),
                            (source_drawable.uvs[b * 2], source_drawable.uvs[b * 2 + 1]),
                            (source_drawable.uvs[c * 2], source_drawable.uvs[c * 2 + 1]),
                        ],
                        source_texture,
                        source_opacity,
                        None,
                    );
                }
            }
            mask_buffers.insert(drawable.masks.clone(), buffer);
        }
        let mask: Option<&[f32]> = if options.apply_masks && drawable.has_real_mask() {
            mask_buffers.get(&drawable.masks).map(Vec::as_slice)
        } else {
            None
        };
        let points = points_of(evaluated.index);
        for triangle in drawable.indices.chunks_exact(3) {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            rasterize(
                &mut RasterTarget::Canvas(&mut canvas),
                width,
                height,
                [points[a], points[b], points[c]],
                [
                    (drawable.uvs[a * 2], drawable.uvs[a * 2 + 1]),
                    (drawable.uvs[b * 2], drawable.uvs[b * 2 + 1]),
                    (drawable.uvs[c * 2], drawable.uvs[c * 2 + 1]),
                ],
                texture,
                opacity,
                mask,
            );
        }
    }
    Ok(canvas)
}

/// Where a rasterized triangle lands: the canvas (normal
/// alpha blending) or a mask alpha buffer (alpha-over
/// accumulation of coverage alone).
enum RasterTarget<'a> {
    Canvas(&'a mut Canvas),
    Alpha(&'a mut [f32]),
}

#[allow(clippy::too_many_arguments)]
fn rasterize(
    target: &mut RasterTarget,
    width: usize,
    height: usize,
    points: [(f32, f32); 3],
    uvs: [(f32, f32); 3],
    texture: &Texture,
    opacity: f32,
    mask: Option<&[f32]>,
) {
    let area = (points[1].0 - points[0].0) * (points[2].1 - points[0].1)
        - (points[2].0 - points[0].0) * (points[1].1 - points[0].1);
    if area == 0.0 {
        return;
    }
    let min_x = points
        .iter()
        .map(|point| point.0)
        .fold(f32::INFINITY, f32::min);
    let max_x = points
        .iter()
        .map(|point| point.0)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = points
        .iter()
        .map(|point| point.1)
        .fold(f32::INFINITY, f32::min);
    let max_y = points
        .iter()
        .map(|point| point.1)
        .fold(f32::NEG_INFINITY, f32::max);
    let x_begin = (min_x.floor() as i32).max(0);
    let x_end = (max_x.ceil() as i32).min(width as i32);
    let y_begin = (min_y.floor() as i32).max(0);
    let y_end = (max_y.ceil() as i32).min(height as i32);
    for y in y_begin..y_end {
        for x in x_begin..x_end {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((points[1].0 - px) * (points[2].1 - py)
                - (points[2].0 - px) * (points[1].1 - py))
                / area;
            let w1 = ((points[2].0 - px) * (points[0].1 - py)
                - (points[0].0 - px) * (points[2].1 - py))
                / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let u = w0 * uvs[0].0 + w1 * uvs[1].0 + w2 * uvs[2].0;
            let v = w0 * uvs[0].1 + w1 * uvs[1].1 + w2 * uvs[2].1;
            let mut texel = texture.sample(u, v);
            texel[3] *= opacity;
            if let Some(mask) = mask {
                texel[3] *= mask[y as usize * width + x as usize];
            }
            if texel[3] <= 0.0 {
                continue;
            }
            match target {
                RasterTarget::Canvas(canvas) => {
                    // Premultiply colour by alpha for the
                    // over blend.
                    for channel in 0..3 {
                        texel[channel] *= texel[3];
                    }
                    canvas.blend_pixel(x as usize, y as usize, texel);
                }
                RasterTarget::Alpha(buffer) => {
                    let at = y as usize * width + x as usize;
                    buffer[at] = 1.0 - (1.0 - buffer[at]) * (1.0 - texel[3]);
                }
            }
        }
    }
}
