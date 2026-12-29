//! Raster grids, shape rasterization, and mask arithmetic.
//!
//! Shapes are data (design gate section 3.1): polygons, rects,
//! circles, and hash-pinned raster masks, combined in order by
//! `add` / `subtract`. Rasterization samples pixel centres.
//! A shape set evaluates to a value grid (0-255): geometric
//! shapes write 255/0, raster masks write their gray value.
//! Footprint membership is value >= 128; an alpha set takes
//! the grid value directly.

use std::path::Path;

use crate::spec::Shape;
use crate::{Result, read_file, refuse, sha256_hex};

/// A boolean grid over the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub px: Vec<bool>,
}

impl Mask {
    pub fn new(w: usize, h: usize) -> Mask {
        Mask {
            w,
            h,
            px: vec![false; w * h],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> bool {
        self.px[y * self.w + x]
    }

    pub fn set(&mut self, x: usize, y: usize, value: bool) {
        self.px[y * self.w + x] = value;
    }

    pub fn count(&self) -> u64 {
        self.px.iter().filter(|v| **v).count() as u64
    }

    /// Bounding box `[x, y, w, h]` of the set pixels, if any.
    pub fn bbox(&self) -> Option<[usize; 4]> {
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0_usize;
        let mut max_y = 0_usize;
        let mut any = false;
        for y in 0..self.h {
            for x in 0..self.w {
                if self.get(x, y) {
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if any {
            Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
        } else {
            None
        }
    }

    pub fn and(&self, other: &Mask) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for i in 0..self.px.len() {
            out.px[i] = self.px[i] && other.px[i];
        }
        out
    }

    pub fn andnot(&self, other: &Mask) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for i in 0..self.px.len() {
            out.px[i] = self.px[i] && !other.px[i];
        }
        out
    }

    pub fn or(&self, other: &Mask) -> Mask {
        let mut out = Mask::new(self.w, self.h);
        for i in 0..self.px.len() {
            out.px[i] = self.px[i] || other.px[i];
        }
        out
    }

    /// Chebyshev dilation by `radius` pixels (separable
    /// sliding-window over prefix sums).
    pub fn dilate(&self, radius: usize) -> Mask {
        if radius == 0 {
            return self.clone();
        }
        let (w, h) = (self.w, self.h);
        // Horizontal pass.
        let mut horiz = vec![false; w * h];
        for y in 0..h {
            let row = y * w;
            let mut prefix = vec![0_i32; w + 1];
            for x in 0..w {
                prefix[x + 1] = prefix[x] + i32::from(self.px[row + x]);
            }
            for x in 0..w {
                let lo = x.saturating_sub(radius);
                let hi = (x + radius).min(w - 1);
                horiz[row + x] = prefix[hi + 1] - prefix[lo] > 0;
            }
        }
        // Vertical pass.
        let mut out = Mask::new(w, h);
        for x in 0..w {
            let mut prefix = vec![0_i32; h + 1];
            for y in 0..h {
                prefix[y + 1] = prefix[y] + i32::from(horiz[y * w + x]);
            }
            for y in 0..h {
                let lo = y.saturating_sub(radius);
                let hi = (y + radius).min(h - 1);
                out.px[y * w + x] = prefix[hi + 1] - prefix[lo] > 0;
            }
        }
        out
    }
}

/// Load a hash-pinned raster mask PNG as a gray grid. If the
/// PNG carries a non-uniform alpha channel, the alpha channel
/// is the mask; otherwise the luma channel is.
pub fn load_mask_grid(
    base_dir: &Path,
    rel_path: &str,
    expected_sha256: &str,
    canvas_w: usize,
    canvas_h: usize,
) -> Result<Vec<u8>> {
    let path = base_dir.join(rel_path);
    let bytes = read_file(&path, "raster mask")?;
    let actual = sha256_hex(&bytes);
    if actual != expected_sha256 {
        return refuse(
            "MASK_HASH_MISMATCH",
            format!(
                "mask {} hashes to {actual}, spec pins {expected_sha256}",
                path.display()
            ),
        );
    }
    let img = image::load_from_memory(&bytes).map_err(|e| {
        crate::Refusal(format!(
            "MASK_DECODE_FAILED: cannot decode mask {}: {e}",
            path.display()
        ))
    })?;
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    if iw != canvas_w || ih != canvas_h {
        return refuse(
            "MASK_DIMENSIONS",
            format!(
                "mask {} is {iw}x{ih}, canvas is {canvas_w}x{canvas_h}",
                path.display()
            ),
        );
    }
    let rgba = img.to_rgba8();
    let luma = img.to_luma8();
    let has_alpha = rgba.pixels().any(|p| p[3] != 255);
    let mut grid = vec![0_u8; canvas_w * canvas_h];
    for i in 0..grid.len() {
        grid[i] = if has_alpha {
            rgba.as_raw()[i * 4 + 3]
        } else {
            luma.as_raw()[i]
        };
    }
    Ok(grid)
}

fn point_in_polygon(px: f64, py: f64, points: &[[f64; 2]]) -> bool {
    // Even-odd ray cast to +x.
    let mut inside = false;
    let n = points.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (points[i][0], points[i][1]);
        let (xj, yj) = (points[j][0], points[j][1]);
        if (yi > py) != (yj > py) {
            let x_cross = xi + (py - yi) * (xj - xi) / (yj - yi);
            if px < x_cross {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// Rasterize a shape set to a value grid over the canvas.
/// Shapes apply in order; later shapes override earlier ones
/// where they cover.
pub fn rasterize_shapes(shapes: &[Shape], w: usize, h: usize, base_dir: &Path) -> Result<Vec<u8>> {
    let mut grid = vec![0_u8; w * h];
    for shape in shapes {
        match shape {
            Shape::Polygon { op, points } => {
                for y in 0..h {
                    for x in 0..w {
                        if point_in_polygon(x as f64 + 0.5, y as f64 + 0.5, points) {
                            grid[y * w + x] = if op.is_add() { 255 } else { 0 };
                        }
                    }
                }
            }
            Shape::Rect {
                op,
                x: rx,
                y: ry,
                w: rw,
                h: rh,
            } => {
                for y in 0..h {
                    for x in 0..w {
                        let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
                        if cx >= *rx && cx < rx + rw && cy >= *ry && cy < ry + rh {
                            grid[y * w + x] = if op.is_add() { 255 } else { 0 };
                        }
                    }
                }
            }
            Shape::Circle { op, cx, cy, r } => {
                for y in 0..h {
                    for x in 0..w {
                        let dx = x as f64 + 0.5 - cx;
                        let dy = y as f64 + 0.5 - cy;
                        if dx * dx + dy * dy <= r * r {
                            grid[y * w + x] = if op.is_add() { 255 } else { 0 };
                        }
                    }
                }
            }
            Shape::Mask { op, path, sha256 } => {
                let gray = load_mask_grid(base_dir, path, sha256, w, h)?;
                for i in 0..grid.len() {
                    if op.is_add() {
                        if gray[i] > 0 {
                            grid[i] = gray[i];
                        }
                    } else if gray[i] >= 128 {
                        grid[i] = 0;
                    }
                }
            }
        }
    }
    Ok(grid)
}

/// Threshold a value grid into a boolean mask (value >= 128).
pub fn threshold(grid: &[u8], w: usize, h: usize) -> Mask {
    let mut mask = Mask::new(w, h);
    for i in 0..grid.len() {
        mask.px[i] = grid[i] >= 128;
    }
    mask
}
