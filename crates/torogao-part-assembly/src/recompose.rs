//! The recomposition gate's arithmetic: composite a stack
//! of full-canvas layers and measure how far the composite
//! sits from the reference it claims to reproduce.
//!
//! The three metrics are the gate's whole vocabulary, and
//! they are deliberately the ones a reviewer can recompute
//! by hand from the definition:
//!
//! - `silhouette_iou` — the intersection over union of the
//!   two silhouettes (pixels at alpha >= 128, "over 50%
//!   opacity"). 1.0 is a perfect outline match.
//! - `mean_premultiplied_error` — per pixel, the mean of
//!   the four premultiplied channel differences (colour
//!   weighted by opacity, so a wrong colour under zero
//!   alpha costs nothing); averaged over the canvas. 0.0 is
//!   an exact reproduction.
//! - `high_error_pixels` — the count of pixels whose
//!   per-pixel error exceeds [`HIGH_ERROR_THRESHOLD`]:
//!   the pixels a reviewer would actually see as wrong.

use crate::common::{AssemblyError, Result};
use crate::raster::{Raster, over, premultiply};

/// Per-pixel premultiplied error above which a pixel
/// counts as high-error, in 0.0..=1.0 channel units.
pub const HIGH_ERROR_THRESHOLD: f64 = 0.14;

/// Alpha at or above which a pixel belongs to the
/// silhouette, in 0..=255 units (over 50% opacity).
pub const SILHOUETTE_ALPHA_MIN: u8 = 128;

/// The three recomposition metrics for one comparison.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecomposeMetrics {
    /// Silhouette intersection over union, 0.0..=1.0.
    pub silhouette_iou: f64,
    /// Mean premultiplied error over the canvas, 0.0..=1.0.
    pub mean_premultiplied_error: f64,
    /// Pixels whose per-pixel error exceeds the threshold.
    pub high_error_pixels: u64,
    /// Canvas pixels compared.
    pub compared_pixels: u64,
}

/// Composite layers back-to-front (slice order: index 0 is
/// the back) into premultiplied f64 quads, one per pixel.
pub fn composite_premultiplied(layers: &[&Raster]) -> Vec<[f64; 4]> {
    let Some(first) = layers.first() else {
        return Vec::new();
    };
    let mut out: Vec<[f64; 4]> = first.pixels().iter().map(|px| premultiply(*px)).collect();
    for layer in &layers[1..] {
        for (index, pixel) in layer.pixels().iter().enumerate() {
            out[index] = over(premultiply(*pixel), out[index]);
        }
    }
    out
}

/// Measure a layer stack against a reference image. All
/// layers must share the reference's canvas; a size
/// mismatch is a `CANVAS_MISMATCH` refusal, not a metric.
pub fn recompose_metrics(reference: &Raster, layers: &[&Raster]) -> Result<RecomposeMetrics> {
    for layer in layers {
        if layer.width() != reference.width() || layer.height() != reference.height() {
            return Err(AssemblyError::new(
                "CANVAS_MISMATCH",
                format!(
                    "layer canvas {}x{} does not match reference {}x{}",
                    layer.width(),
                    layer.height(),
                    reference.width(),
                    reference.height()
                ),
            ));
        }
    }
    let composite = composite_premultiplied(layers);
    let mut error_sum = 0.0f64;
    let mut high_error_pixels = 0u64;
    let mut intersection = 0u64;
    let mut union = 0u64;
    for (index, reference_pixel) in reference.pixels().iter().enumerate() {
        let reference_quad = premultiply(*reference_pixel);
        let composite_quad = composite[index];
        let mut pixel_error = 0.0f64;
        for channel in 0..4 {
            pixel_error += (composite_quad[channel] - reference_quad[channel]).abs();
        }
        pixel_error /= 4.0;
        error_sum += pixel_error;
        if pixel_error > HIGH_ERROR_THRESHOLD {
            high_error_pixels += 1;
        }
        let in_composite = composite_quad[3] * 255.0 >= SILHOUETTE_ALPHA_MIN as f64;
        let in_reference = reference_pixel[3] >= SILHOUETTE_ALPHA_MIN;
        if in_composite && in_reference {
            intersection += 1;
        }
        if in_composite || in_reference {
            union += 1;
        }
    }
    let compared_pixels = reference.len() as u64;
    Ok(RecomposeMetrics {
        silhouette_iou: if union == 0 {
            1.0
        } else {
            intersection as f64 / union as f64
        },
        mean_premultiplied_error: if compared_pixels == 0 {
            0.0
        } else {
            error_sum / compared_pixels as f64
        },
        high_error_pixels,
        compared_pixels,
    })
}
