//! The raster surface for the cut pipeline: a straight-alpha
//! RGBA8 image, full-canvas sized, plus its PNG boundary.
//!
//! Every image in the pipeline is full-canvas: parts are never
//! cropped, so a part's pixel (x, y) is the canvas's pixel
//! (x, y) — the position law the recomposition gate relies on.
//! Pixel storage is one owner, one buffer; all algorithms in
//! this crate read and write through this type only.

use crate::common::{AssemblyError, Result};

/// Largest canvas width or height, in pixels. A cut spec is
/// hand-authored data; the bound keeps a typo'd canvas from
/// allocating gigabytes before any gate can speak.
pub const MAX_CANVAS_DIMENSION_PX: u32 = 8192;

/// Largest canvas area, in pixels (16 Mi). With a handful of
/// full-canvas buffers alive at once this bounds the cut
/// pipeline's memory near a gigabyte, worst case.
pub const MAX_CANVAS_PIXELS: u64 = 16_777_216;

/// Largest PNG byte string the CLI surface will read.
pub const MAX_PNG_BYTES: usize = 268_435_456;

/// One pixel: red, green, blue, alpha, straight (not
/// premultiplied), each 0..=255.
pub type Pixel = [u8; 4];

/// A full-canvas RGBA8 image, row-major, origin top-left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raster {
    width: u32,
    height: u32,
    pixels: Vec<Pixel>,
}

impl Raster {
    /// A transparent canvas of the given size. Refuses sizes
    /// outside the named canvas bounds.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        check_canvas_bounds(width, height)?;
        let count = (width as usize) * (height as usize);
        Ok(Raster {
            width,
            height,
            pixels: vec![[0, 0, 0, 0]; count],
        })
    }

    /// Build from a raw RGBA buffer (the shape PNG decode and
    /// the report hash are defined over). The buffer length
    /// must equal width * height * 4 exactly.
    pub fn from_rgba_bytes(width: u32, height: u32, bytes: &[u8]) -> Result<Self> {
        check_canvas_bounds(width, height)?;
        let count = (width as usize) * (height as usize);
        if bytes.len() != count * 4 {
            return Err(AssemblyError::new(
                "RASTER_SIZE",
                format!(
                    "RGBA buffer is {} bytes, canvas {width}x{height} needs {}",
                    bytes.len(),
                    count * 4
                ),
            ));
        }
        let mut pixels = Vec::with_capacity(count);
        for chunk in bytes.chunks_exact(4) {
            pixels.push([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Ok(Raster {
            width,
            height,
            pixels,
        })
    }

    /// Canvas width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixel count.
    pub fn len(&self) -> usize {
        self.pixels.len()
    }

    /// True when the canvas has no pixels (cannot happen for a
    /// constructed Raster — bounds refuse 0 — kept for the
    /// slice-shaped call sites).
    pub fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }

    /// The pixel at (x, y). Indices are canvas coordinates;
    /// callers hold the bounds contract (every algorithm in
    /// this crate iterates inside the canvas).
    pub fn get(&self, x: u32, y: u32) -> Pixel {
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }

    /// Set the pixel at (x, y); same bounds contract as
    /// [`Raster::get`].
    pub fn set(&mut self, x: u32, y: u32, pixel: Pixel) {
        let index = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels[index] = pixel;
    }

    /// All pixels, row-major.
    pub fn pixels(&self) -> &[Pixel] {
        &self.pixels
    }

    /// All pixels, mutably.
    pub fn pixels_mut(&mut self) -> &mut [Pixel] {
        &mut self.pixels
    }

    /// The raw RGBA bytes — the byte string the part hashes
    /// in the cut report are taken over.
    pub fn to_rgba_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for pixel in &self.pixels {
            out.extend_from_slice(pixel);
        }
        out
    }

    /// Decode a PNG byte string into a Raster. Colour types
    /// are expanded to RGBA8 by the decoder; a source with no
    /// alpha channel decodes as fully opaque — the anchor
    /// images of record are RGB, and this is the honest
    /// reading of them.
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_PNG_BYTES {
            return Err(AssemblyError::new(
                "INPUT_TOO_LARGE",
                format!(
                    "PNG input is {} bytes, bound is {MAX_PNG_BYTES}",
                    bytes.len()
                ),
            ));
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|err| AssemblyError::new("PNG_DECODE", format!("PNG header: {err}")))?;
        let buffer_size = reader.output_buffer_size().ok_or_else(|| {
            AssemblyError::new("PNG_DECODE", "PNG frame size is not computable".to_string())
        })?;
        let mut buffer = vec![0u8; buffer_size];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|err| AssemblyError::new("PNG_DECODE", format!("PNG frame: {err}")))?;
        if info.bit_depth != png::BitDepth::Eight {
            return Err(AssemblyError::new(
                "PNG_DECODE",
                format!(
                    "PNG bit depth {:?} is not 8 after expansion",
                    info.bit_depth
                ),
            ));
        }
        let rgba: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buffer[..info.buffer_size()].to_vec(),
            png::ColorType::Rgb => {
                let mut out =
                    Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
                for chunk in buffer[..info.buffer_size()].chunks_exact(3) {
                    out.extend_from_slice(chunk);
                    out.push(255);
                }
                out
            }
            png::ColorType::Grayscale => {
                let mut out =
                    Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
                for gray in &buffer[..info.buffer_size()] {
                    out.extend_from_slice(&[*gray, *gray, *gray, 255]);
                }
                out
            }
            png::ColorType::GrayscaleAlpha => {
                let mut out =
                    Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
                for chunk in buffer[..info.buffer_size()].chunks_exact(2) {
                    out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
                }
                out
            }
            other => {
                return Err(AssemblyError::new(
                    "PNG_DECODE",
                    format!("PNG colour type {other:?} does not expand to RGB/RGBA"),
                ));
            }
        };
        Raster::from_rgba_bytes(info.width, info.height, &rgba)
    }

    /// Encode as a PNG byte string (RGBA8, no interlace).
    pub fn to_png_bytes(&self) -> Result<Vec<u8>> {
        let mut out: Vec<u8> = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder
                .write_header()
                .map_err(|err| AssemblyError::new("PNG_ENCODE", format!("PNG header: {err}")))?;
            writer
                .write_image_data(&self.to_rgba_bytes())
                .map_err(|err| AssemblyError::new("PNG_ENCODE", format!("PNG frame: {err}")))?;
        }
        Ok(out)
    }
}

/// Refuse a canvas size outside the named bounds. Shared by
/// every constructor so no path builds an unbounded raster.
pub fn check_canvas_bounds(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(AssemblyError::new(
            "CANVAS_SIZE",
            format!("canvas {width}x{height} has a zero dimension"),
        ));
    }
    if width > MAX_CANVAS_DIMENSION_PX || height > MAX_CANVAS_DIMENSION_PX {
        return Err(AssemblyError::new(
            "CANVAS_SIZE",
            format!(
                "canvas {width}x{height} exceeds the {MAX_CANVAS_DIMENSION_PX} px dimension bound"
            ),
        ));
    }
    if (width as u64) * (height as u64) > MAX_CANVAS_PIXELS {
        return Err(AssemblyError::new(
            "CANVAS_SIZE",
            format!("canvas {width}x{height} exceeds the {MAX_CANVAS_PIXELS} px area bound"),
        ));
    }
    Ok(())
}

/// A boolean canvas mask: the shape a cut path claims.
/// Row-major, same indexing as [`Raster`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    bits: Vec<bool>,
}

impl Mask {
    /// An empty (all-false) mask over the given canvas.
    pub fn new(width: u32, height: u32) -> Self {
        Mask {
            width,
            height,
            bits: vec![false; (width as usize) * (height as usize)],
        }
    }

    /// Canvas width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Whether (x, y) is claimed.
    pub fn get(&self, x: u32, y: u32) -> bool {
        self.bits[(y as usize) * (self.width as usize) + (x as usize)]
    }

    /// Claim or release (x, y).
    pub fn set(&mut self, x: u32, y: u32, value: bool) {
        let index = (y as usize) * (self.width as usize) + (x as usize);
        self.bits[index] = value;
    }

    /// Claimed pixel count.
    pub fn count(&self) -> u64 {
        self.bits.iter().filter(|bit| **bit).count() as u64
    }

    /// Raw bits, row-major.
    pub fn bits(&self) -> &[bool] {
        &self.bits
    }

    /// Raw bits, mutably.
    pub fn bits_mut(&mut self) -> &mut [bool] {
        &mut self.bits
    }
}

/// Premultiply one straight pixel into f64 channels in
/// 0.0..=1.0: (r*a, g*a, b*a, a). The metric and composite
/// math of this crate is defined over this shape.
pub fn premultiply(pixel: Pixel) -> [f64; 4] {
    let alpha = pixel[3] as f64 / 255.0;
    [
        (pixel[0] as f64 / 255.0) * alpha,
        (pixel[1] as f64 / 255.0) * alpha,
        (pixel[2] as f64 / 255.0) * alpha,
        alpha,
    ]
}

/// Source-over composite of `top` over `bottom`, both
/// premultiplied f64 quads: out = top + bottom * (1 - top.a).
pub fn over(top: [f64; 4], bottom: [f64; 4]) -> [f64; 4] {
    let keep = 1.0 - top[3];
    [
        top[0] + bottom[0] * keep,
        top[1] + bottom[1] * keep,
        top[2] + bottom[2] * keep,
        top[3] + bottom[3] * keep,
    ]
}
