//! A minimal owned RGBA image: the one pixel type the intake
//! pipeline measures and files. Construction is checked — a buffer
//! whose length disagrees with its dimensions is a typed error,
//! never a panic — and dimensions are capped so a hostile or
//! corrupt PNG cannot make the checklist allocate without bound.

use std::fmt;
use std::io::Cursor;

use image::ImageEncoder;

/// Largest accepted image dimension, in pixels.
pub const DIMENSION_MAX_PX: u32 = 16_384;
/// Largest accepted pixel count (64M pixels = 256 MiB of RGBA).
pub const PIXELS_MAX: u64 = 64_000_000;
/// Largest accepted encoded PNG size, in bytes.
pub const PNG_BYTES_MAX: usize = 256 * 1024 * 1024;

/// An image-shape or PNG codec failure.
#[derive(Debug)]
pub enum ImageError {
    /// Dimensions or buffer length violate the checked contract.
    Shape(String),
    /// The PNG codec refused the bytes.
    Codec(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImageError::Shape(message) => write!(f, "image shape: {message}"),
            ImageError::Codec(message) => write!(f, "png codec: {message}"),
        }
    }
}

impl std::error::Error for ImageError {}

/// An owned RGBA8 image, row-major, four bytes per pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl RgbaImage {
    /// Checked construction: `rgba` must hold exactly
    /// `width * height * 4` bytes, and both dimensions must be in
    /// `1..=DIMENSION_MAX_PX` with the pixel count under
    /// [`PIXELS_MAX`].
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ImageError> {
        check_dimensions(width, height)?;
        let expected = (u64::from(width) * u64::from(height) * 4) as usize;
        if rgba.len() != expected {
            return Err(ImageError::Shape(format!(
                "buffer holds {} bytes, dimensions require {expected}",
                rgba.len()
            )));
        }
        Ok(RgbaImage {
            width,
            height,
            rgba,
        })
    }

    /// A solid-colour image (fixture and test construction).
    pub fn solid(width: u32, height: u32, pixel: [u8; 4]) -> Result<Self, ImageError> {
        check_dimensions(width, height)?;
        let count = (u64::from(width) * u64::from(height)) as usize;
        let mut rgba = Vec::with_capacity(count * 4);
        for _ in 0..count {
            rgba.extend_from_slice(&pixel);
        }
        Ok(RgbaImage {
            width,
            height,
            rgba,
        })
    }

    /// Decode a PNG from memory. Only PNG is accepted — the intake
    /// pipeline's interchange format — and the byte cap is enforced
    /// before the codec sees the data.
    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self, ImageError> {
        if bytes.len() > PNG_BYTES_MAX {
            return Err(ImageError::Shape("png exceeds the byte cap".to_string()));
        }
        let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| ImageError::Codec(e.to_string()))?;
        let rgba = decoded.to_rgba8();
        let (width, height) = (rgba.width(), rgba.height());
        RgbaImage::new(width, height, rgba.into_raw())
    }

    /// Encode as PNG bytes.
    pub fn to_png_bytes(&self) -> Result<Vec<u8>, ImageError> {
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(Cursor::new(&mut out));
        encoder
            .write_image(
                &self.rgba,
                self.width,
                self.height,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| ImageError::Codec(e.to_string()))?;
        Ok(out)
    }

    /// Image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel at `(x, y)`. Callers pass in-bounds coordinates;
    /// out-of-bounds is a programming error and asserts.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(
            x < self.width && y < self.height,
            "pixel coordinate out of bounds"
        );
        let offset = ((u64::from(y) * u64::from(self.width) + u64::from(x)) * 4) as usize;
        [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            self.rgba[offset + 3],
        ]
    }

    /// Set the pixel at `(x, y)` (fixture construction).
    pub fn set_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        assert!(
            x < self.width && y < self.height,
            "pixel coordinate out of bounds"
        );
        let offset = ((u64::from(y) * u64::from(self.width) + u64::from(x)) * 4) as usize;
        self.rgba[offset..offset + 4].copy_from_slice(&pixel);
    }

    /// Fill the half-open rectangle `[x0, x1) x [y0, y1)`, clipped
    /// to the image (fixture construction).
    pub fn fill_rect(&mut self, x0: u32, y0: u32, x1: u32, y1: u32, pixel: [u8; 4]) {
        let (x1, y1) = (x1.min(self.width), y1.min(self.height));
        for y in y0.min(self.height)..y1 {
            for x in x0.min(self.width)..x1 {
                self.set_pixel(x, y, pixel);
            }
        }
    }

    /// Fill the disc of `radius` around `(cx, cy)`, clipped to the
    /// image (fixture construction).
    pub fn fill_disc(&mut self, cx: u32, cy: u32, radius: u32, pixel: [u8; 4]) {
        let r = i64::from(radius);
        let (cx, cy) = (i64::from(cx), i64::from(cy));
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let (x, y) = (cx + dx, cy + dy);
                if x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height) {
                    self.set_pixel(x as u32, y as u32, pixel);
                }
            }
        }
    }
}

fn check_dimensions(width: u32, height: u32) -> Result<(), ImageError> {
    if width == 0 || height == 0 || width > DIMENSION_MAX_PX || height > DIMENSION_MAX_PX {
        return Err(ImageError::Shape(format!(
            "dimensions {width}x{height} outside 1..={DIMENSION_MAX_PX}"
        )));
    }
    if u64::from(width) * u64::from(height) > PIXELS_MAX {
        return Err(ImageError::Shape("pixel count exceeds the cap".to_string()));
    }
    Ok(())
}

/// Integer Rec. 601 luminance of an RGB triple, in `0..=255`.
pub fn luminance(pixel: [u8; 4]) -> u32 {
    (299 * u32::from(pixel[0]) + 587 * u32::from(pixel[1]) + 114 * u32::from(pixel[2])) / 1000
}

/// Per-channel Chebyshev distance between two pixels' RGB triples.
pub fn channel_distance(a: [u8; 4], b: [u8; 4]) -> u32 {
    (0..3)
        .map(|i| u32::from(a[i].abs_diff(b[i])))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_contract_is_checked() {
        assert!(RgbaImage::new(2, 2, vec![0; 15]).is_err());
        assert!(RgbaImage::new(0, 2, Vec::new()).is_err());
        assert!(RgbaImage::new(2, 2, vec![0; 16]).is_ok());
    }

    #[test]
    fn png_roundtrip_is_lossless() {
        let mut image = RgbaImage::solid(8, 6, [10, 20, 30, 255]).expect("solid");
        image.set_pixel(3, 2, [200, 100, 50, 255]);
        let bytes = image.to_png_bytes().expect("encode");
        let decoded = RgbaImage::from_png_bytes(&bytes).expect("decode");
        assert_eq!(decoded, image);
    }
}
