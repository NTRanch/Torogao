//! Video route 1 — frame-selection census.
//!
//! A video of a character contributes VIEWS, not a mesh
//! (PIPELINE-DESIGN §4): this tool censuses candidate frames by
//! measurement — sharpness by Laplacian variance, the standard
//! blur measure — rejects blurred frames by number rather than
//! by eye, and selects the sharpest frames as multi-view
//! conditioning for the image route. Selection is a pure
//! function of the frame set: sharpness descending, ties broken
//! by frame name, so twin runs select identically.

use serde::Serialize;

use crate::error::{MeshfitError, Result};

/// Sharpness floor (Laplacian variance of the luma channel).
/// Frames below it are rejected as blurred. This is the route's
/// starting constant, named so a calibration pass can move it
/// in exactly one place.
pub const SHARPNESS_MIN: f32 = 100.0;

/// Pixel budget for one frame (a 64-megapixel ceiling; video
/// frames sit far below it).
pub const FRAME_PIXELS_MAX: usize = 64 * 1024 * 1024;

/// One frame's census row.
#[derive(Debug, Clone, Serialize)]
pub struct FrameCensus {
    /// Frame name (file name or stream label).
    pub name: String,
    /// Laplacian variance of the luma channel.
    pub sharpness: f32,
    /// Mean luma in [0, 1].
    pub mean_luma: f32,
    /// True when the frame falls below [`SHARPNESS_MIN`].
    pub rejected_blur: bool,
}

/// The selection record: the full census plus the chosen
/// frames, so a selection can be audited against its inputs.
#[derive(Debug, Clone, Serialize)]
pub struct SelectionRecord {
    /// Every censused frame, in input order.
    pub census: Vec<FrameCensus>,
    /// Selected frame names, best first.
    pub selected: Vec<String>,
    /// The sharpness floor applied.
    pub sharpness_min: f32,
}

/// Census one PNG frame from memory.
pub fn census_frame(name: &str, png_bytes: &[u8]) -> Result<FrameCensus> {
    let image =
        image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png).map_err(|err| {
            MeshfitError::Io {
                path: name.to_string(),
                detail: format!("PNG decode: {err}"),
            }
        })?;
    let luma = image.to_luma8();
    let (width, height) = luma.dimensions();
    let pixel_count = (width as usize) * (height as usize);
    if pixel_count > FRAME_PIXELS_MAX {
        return Err(MeshfitError::TooLarge {
            what: "frame pixels",
            limit: FRAME_PIXELS_MAX,
            actual: pixel_count,
        });
    }
    if width < 3 || height < 3 {
        return Err(MeshfitError::Io {
            path: name.to_string(),
            detail: "frame smaller than the 3x3 Laplacian kernel".to_string(),
        });
    }
    let pixels = luma.as_raw();
    let mean_luma =
        pixels.iter().map(|value| *value as f32).sum::<f32>() / pixel_count as f32 / 255.0;
    let mut laplacian: Vec<f32> = Vec::with_capacity(pixel_count);
    let stride = width as usize;
    for y in 1..height as usize - 1 {
        for x in 1..width as usize - 1 {
            let at = y * stride + x;
            let value = 4.0 * pixels[at] as f32
                - pixels[at - 1] as f32
                - pixels[at + 1] as f32
                - pixels[at - stride] as f32
                - pixels[at + stride] as f32;
            laplacian.push(value);
        }
    }
    let lap_mean = laplacian.iter().sum::<f32>() / laplacian.len() as f32;
    let sharpness = laplacian
        .iter()
        .map(|value| (value - lap_mean) * (value - lap_mean))
        .sum::<f32>()
        / laplacian.len() as f32;
    Ok(FrameCensus {
        name: name.to_string(),
        sharpness,
        mean_luma,
        rejected_blur: sharpness < SHARPNESS_MIN,
    })
}

/// Select the `select_count` sharpest non-rejected frames.
/// Refuses when fewer than `select_count` frames survive the
/// blur floor — a route that proceeds on blurred views would
/// poison the generator's conditioning, and the refusal is the
/// honest outcome.
pub fn select_frames(census: Vec<FrameCensus>, select_count: usize) -> Result<SelectionRecord> {
    let mut survivors: Vec<&FrameCensus> =
        census.iter().filter(|frame| !frame.rejected_blur).collect();
    survivors.sort_by(|a, b| {
        b.sharpness
            .total_cmp(&a.sharpness)
            .then_with(|| a.name.cmp(&b.name))
    });
    if survivors.len() < select_count {
        return Err(MeshfitError::BudgetExceeded {
            what: "frames surviving the blur floor",
            limit: select_count as f64,
            actual: survivors.len() as f64,
        });
    }
    let selected = survivors
        .iter()
        .take(select_count)
        .map(|frame| frame.name.clone())
        .collect();
    Ok(SelectionRecord {
        census,
        selected,
        sharpness_min: SHARPNESS_MIN,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{GrayImage, ImageEncoder};

    fn png_bytes(image: &GrayImage) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(
                image.as_raw(),
                image.width(),
                image.height(),
                image::ExtendedColorType::L8,
            )
            .expect("encode");
        bytes
    }

    #[test]
    fn sharp_frame_beats_blurred_frame() {
        // A checkerboard is maximally sharp at pixel scale; a
        // flat frame has zero Laplacian variance.
        let mut checker = GrayImage::new(32, 32);
        for (x, y, pixel) in checker.enumerate_pixels_mut() {
            pixel.0 = [if (x + y) % 2 == 0 { 0 } else { 255 }];
        }
        let flat = GrayImage::from_pixel(32, 32, image::Luma([128]));
        let sharp = census_frame("sharp.png", &png_bytes(&checker)).expect("census");
        let blurred = census_frame("flat.png", &png_bytes(&flat)).expect("census");
        assert!(sharp.sharpness > SHARPNESS_MIN);
        assert!(blurred.rejected_blur);
        let record = select_frames(vec![blurred, sharp], 1).expect("selection");
        assert_eq!(record.selected, vec!["sharp.png".to_string()]);
    }

    #[test]
    fn selection_refuses_when_all_frames_are_blurred() {
        let flat = GrayImage::from_pixel(16, 16, image::Luma([90]));
        let census = census_frame("a.png", &png_bytes(&flat)).expect("census");
        assert!(select_frames(vec![census], 1).is_err());
    }
}
