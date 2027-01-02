//! Sprite intake mechanisms for torogao (clean-room adaptation of the
//! mechanisms ruled ADAPT in the sprite-forge grill, 2026-12-30:
//! M03 matte, M04 pixel-grid recovery, M07 colour lock, M11 sheet QC,
//! M18 loop selection; SABER follow-ons, 2026-12-31: F-T1 palette
//! structural descriptors feeding the M07 lock report, F-T2
//! deterministic cycle-QA sub-scores beside M11).
//!
//! These tools live at intake, beside `torogao-l2d-intake`. The
//! sprite-motion core refuses palette/matte/grid parameters by design;
//! that refusal stands. Everything here is a pure function over RGBA
//! frames: deterministic, no clock, no ambient state.

use std::collections::{BTreeMap, HashMap};

use image::{Rgba, RgbaImage};
use serde::Serialize;

// ---------------------------------------------------------------- M03 matte

/// A key colour in RGB.
pub type KeyColour = [u8; 3];

/// Outcome census of one matte pass.
#[derive(Clone, Debug, Default, Serialize)]
pub struct MatteReport {
    pub key: KeyColour,
    pub transparent_px: u64,
    pub opaque_px: u64,
    pub partial_px: u64,
    pub despilled_px: u64,
}

/// Estimate the key colour from an image's border: the most common
/// exact border colour (ties break to the lexicographically smallest,
/// so the estimate is deterministic).
pub fn estimate_key(img: &RgbaImage) -> KeyColour {
    let (w, h) = img.dimensions();
    let mut counts: HashMap<KeyColour, u64> = HashMap::new();
    let mut bump = |p: &Rgba<u8>| {
        *counts.entry([p[0], p[1], p[2]]).or_default() += 1;
    };
    for x in 0..w {
        bump(img.get_pixel(x, 0));
        bump(img.get_pixel(x, h - 1));
    }
    for y in 0..h {
        bump(img.get_pixel(0, y));
        bump(img.get_pixel(w - 1, y));
    }
    let mut best: Option<(KeyColour, u64)> = None;
    for (colour, n) in counts {
        let better = match best {
            None => true,
            Some((bc, bn)) => n > bn || (n == bn && colour < bc),
        };
        if better {
            best = Some((colour, n));
        }
    }
    best.map(|(c, _)| c).unwrap_or([255, 0, 255])
}

fn colour_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d0 = a[0] - b[0];
    let d1 = a[1] - b[1];
    let d2 = a[2] - b[2];
    (d0 * d0 + d1 * d1 + d2 * d2).sqrt() / (255.0 * 3.0f32.sqrt())
}

/// Soft matte over a flat key ground: alpha ramps with colour distance
/// from the key (0 at the key, 1 at `softness`, a normalised distance),
/// and partial-alpha pixels are despilled — channels the key dominates
/// (>= 128) are pulled down to the strongest non-key channel, the
/// standard chroma-spill cure. Fully opaque interior pixels and fully
/// transparent exterior pixels pass through byte-identical, which is
/// what makes the intake output comparable to a hand-keyed reference.
pub fn soft_matte(
    img: &RgbaImage,
    key: Option<KeyColour>,
    softness: f32,
) -> (RgbaImage, MatteReport) {
    let key = key.unwrap_or_else(|| estimate_key(img));
    let kf = [key[0] as f32, key[1] as f32, key[2] as f32];
    let key_channels: Vec<usize> = (0..3).filter(|&c| key[c] >= 128).collect();
    let mut out = img.clone();
    let mut report = MatteReport {
        key,
        ..Default::default()
    };
    for (x, y, p) in img.enumerate_pixels() {
        let d = colour_distance([p[0] as f32, p[1] as f32, p[2] as f32], kf);
        let alpha_f = (d / softness.max(1e-6)).clamp(0.0, 1.0);
        let alpha = (alpha_f * 255.0).round() as u8;
        let mut q = *p;
        q[3] = alpha;
        if alpha == 0 {
            report.transparent_px += 1;
        } else if alpha == 255 {
            report.opaque_px += 1;
        } else {
            report.partial_px += 1;
            if !key_channels.is_empty() && key_channels.len() < 3 {
                let non_key_max = (0..3)
                    .filter(|c| !key_channels.contains(c))
                    .map(|c| p[c])
                    .max()
                    .unwrap_or(0);
                let mut touched = false;
                for &c in &key_channels {
                    if q[c] > non_key_max {
                        q[c] = non_key_max;
                        touched = true;
                    }
                }
                if touched {
                    report.despilled_px += 1;
                }
            }
        }
        out.put_pixel(x, y, q);
    }
    (out, report)
}

// ------------------------------------------------------- M04 pixel grid

/// The measured fake-pixel grid of a generated picture.
#[derive(Clone, Debug, Serialize)]
pub struct GridReport {
    pub period_x: u32,
    pub period_y: u32,
    pub cells_x: u32,
    pub cells_y: u32,
}

/// Adjacent-run score for one axis: the fraction of adjacent line
/// pairs inside a run of length `p` that are identical. A true
/// nearest-neighbour upscale scores 1.0 at its period and at every
/// divisor of it, so the caller takes the largest perfect period.
fn axis_score(lines: &[Vec<[u8; 4]>], p: usize) -> f64 {
    let mut same = 0u64;
    for (left, pair) in lines.windows(2).enumerate() {
        // The pair (i, i+1) is inside a cell iff (i+1) % p != 0.
        if (left + 1) % p != 0 && pair[0] == pair[1] {
            same += 1;
        }
    }
    // Normalise by the number of inside pairs, not all pairs.
    let n = lines.len() as u64;
    let inside = (0..n.saturating_sub(1))
        .filter(|i| (i + 1) % (p as u64) != 0)
        .count() as u64;
    if inside == 0 {
        return 0.0;
    }
    same as f64 / inside as f64
}

fn detect_axis(lines: &[Vec<[u8; 4]>], max_period: usize) -> u32 {
    let mut best_p = 1usize;
    let mut best_score = -1.0f64;
    for p in 2..=max_period {
        let s = axis_score(lines, p);
        // Prefer the largest period among near-perfect scores: the
        // true period's divisors also score perfectly.
        if s > best_score + 1e-9 || ((s - best_score).abs() <= 1e-9 && p > best_p) {
            best_score = s;
            best_p = p;
        }
    }
    best_p as u32
}

/// Measure the fake pixel grid: per-axis period by adjacent-run
/// analysis over rows and columns.
pub fn detect_grid(img: &RgbaImage) -> GridReport {
    let (w, h) = img.dimensions();
    let cols: Vec<Vec<[u8; 4]>> = (0..w)
        .map(|x| (0..h).map(|y| img.get_pixel(x, y).0).collect())
        .collect();
    let rows: Vec<Vec<[u8; 4]>> = (0..h)
        .map(|y| (0..w).map(|x| img.get_pixel(x, y).0).collect())
        .collect();
    let max_p = ((w.min(h) / 2).clamp(2, 32)) as usize;
    let period_x = detect_axis(&cols, max_p);
    let period_y = detect_axis(&rows, max_p);
    GridReport {
        period_x,
        period_y,
        cells_x: w.div_ceil(period_x),
        cells_y: h.div_ceil(period_y),
    }
}

fn mode_colour(img: &RgbaImage, x0: u32, y0: u32, cw: u32, ch: u32) -> [u8; 4] {
    let mut counts: HashMap<[u8; 4], u64> = HashMap::new();
    for y in y0..(y0 + ch).min(img.height()) {
        for x in x0..(x0 + cw).min(img.width()) {
            *counts.entry(img.get_pixel(x, y).0).or_default() += 1;
        }
    }
    let mut best: Option<([u8; 4], u64)> = None;
    for (c, n) in counts {
        let better = match best {
            None => true,
            Some((bc, bn)) => n > bn || (n == bn && c < bc),
        };
        if better {
            best = Some((c, n));
        }
    }
    best.map(|(c, _)| c).unwrap_or([0, 0, 0, 0])
}

fn nearest_palette(colour: [u8; 4], palette: &[[u8; 3]]) -> [u8; 4] {
    let mut best: Option<([u8; 3], i64)> = None;
    for &p in palette {
        let d = (0..3)
            .map(|c| {
                let v = colour[c] as i64 - p[c] as i64;
                v * v
            })
            .sum::<i64>();
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((p, d));
        }
    }
    match best {
        Some((p, _)) => [p[0], p[1], p[2], colour[3]],
        None => colour,
    }
}

/// Resample a fake-pixel picture onto its measured true grid: one
/// mode colour per cell, optionally locked to a palette. Returns the
/// 1x sprite and the grid report it was measured from.
pub fn recover_grid(img: &RgbaImage, palette: Option<&[[u8; 3]]>) -> (RgbaImage, GridReport) {
    let report = detect_grid(img);
    let mut out = RgbaImage::new(report.cells_x, report.cells_y);
    for cy in 0..report.cells_y {
        for cx in 0..report.cells_x {
            let c = mode_colour(
                img,
                cx * report.period_x,
                cy * report.period_y,
                report.period_x,
                report.period_y,
            );
            let c = match palette {
                Some(pal) if c[3] >= 128 => nearest_palette(c, pal),
                _ => c,
            };
            out.put_pixel(cx, cy, Rgba(c));
        }
    }
    (out, report)
}

// ------------------------------------------------------- M07 colour lock

/// Per-band colour-lock outcome.
#[derive(Clone, Debug, Serialize)]
pub struct LockReport {
    pub bands: u32,
    pub mean_distance_before: f64,
    pub mean_distance_after: f64,
    /// Master colours the F-T1 descriptors mark as structural
    /// outline colours (outline ratio at or above
    /// [`OUTLINE_RATIO_MIN`]): named here so a lock run never
    /// silently treats an outline colour like a fill.
    pub outline_colours: Vec<[u8; 3]>,
}

fn band_means(img: &RgbaImage, bands: u32) -> Vec<Option<[f64; 3]>> {
    let h = img.height();
    let mut sums = vec![[0f64; 3]; bands as usize];
    let mut counts = vec![0u64; bands as usize];
    for (x, y, p) in img.enumerate_pixels() {
        let _ = x;
        if p[3] < 128 {
            continue;
        }
        let b = ((y * bands) / h.max(1)).min(bands - 1) as usize;
        for c in 0..3 {
            sums[b][c] += p[c] as f64;
        }
        counts[b] += 1;
    }
    (0..bands as usize)
        .map(|b| {
            if counts[b] == 0 {
                None
            } else {
                Some([
                    sums[b][0] / counts[b] as f64,
                    sums[b][1] / counts[b] as f64,
                    sums[b][2] / counts[b] as f64,
                ])
            }
        })
        .collect()
}

fn mean_band_distance(a: &[Option<[f64; 3]>], b: &[Option<[f64; 3]>]) -> f64 {
    let (mut total, mut n) = (0f64, 0u64);
    for (x, y) in a.iter().zip(b.iter()) {
        if let (Some(x), Some(y)) = (x, y) {
            let d = (0..3).map(|c| (x[c] - y[c]).powi(2)).sum::<f64>().sqrt();
            total += d;
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { total / n as f64 }
}

/// Pull a frame's design colours back to the master's, per height
/// band: each band's opaque-pixel mean is shifted by the master's
/// band delta. A frame already on the master's colours is a byte
/// no-op (every delta is zero), which is the intake proof the grill
/// asks for. The report names the master's structural outline
/// colours (F-T1), so what the shift does to them is on the record,
/// never silent.
pub fn colour_lock(master: &RgbaImage, frame: &RgbaImage, bands: u32) -> (RgbaImage, LockReport) {
    let bands = bands.max(1);
    let master_means = band_means(master, bands);
    let frame_means = band_means(frame, bands);
    let before = mean_band_distance(&master_means, &frame_means);
    let mut out = frame.clone();
    let h = frame.height();
    for (x, y, p) in frame.enumerate_pixels() {
        if p[3] < 128 {
            continue;
        }
        let b = ((y * bands) / h.max(1)).min(bands - 1) as usize;
        if let (Some(m), Some(f)) = (master_means[b], frame_means[b]) {
            let mut q = *p;
            for c in 0..3 {
                let v = (p[c] as f64 + (m[c] - f[c])).round();
                q[c] = v.clamp(0.0, 255.0) as u8;
            }
            out.put_pixel(x, y, q);
        }
    }
    let after_means = band_means(&out, bands);
    let after = mean_band_distance(&master_means, &after_means);
    let outline_colours = palette_descriptors(master)
        .into_iter()
        .filter(|d| d.outline_ratio >= OUTLINE_RATIO_MIN)
        .map(|d| d.colour)
        .collect();
    (
        out,
        LockReport {
            bands,
            mean_distance_before: before,
            mean_distance_after: after,
            outline_colours,
        },
    )
}

// ------------------------------------------- F-T1 palette descriptors

/// Outline-ratio floor for the colour lock's report: a palette
/// colour whose pixels mostly border something else is a structural
/// outline colour, and the lock names it instead of silently
/// treating it like a fill.
pub const OUTLINE_RATIO_MIN: f64 = 0.5;

/// Structural description of one palette colour in a reference frame
/// (SABER follow-on F-T1, from grill G3): how much of the sprite the
/// colour covers, where it sits, how much of it is outline, and
/// whether it is one region or scattered accents. Pure counting over
/// foreground pixels (alpha >= 128, the crate-wide foreground
/// convention); no colour is described that is not present.
#[derive(Clone, Debug, Serialize)]
pub struct PaletteDescriptor {
    pub colour: [u8; 3],
    /// Share of the frame's foreground pixels carrying this colour.
    pub coverage: f64,
    /// Mean pixel position, normalised inside the foreground
    /// bounding box (0.5 on a degenerate single-row/column box).
    pub centroid_x: f64,
    pub centroid_y: f64,
    /// Population standard deviation of pixel position, normalised
    /// by the bounding-box span (0 on a degenerate box).
    pub spread_x: f64,
    pub spread_y: f64,
    /// Fraction of this colour's pixels with an in-frame 4-neighbour
    /// that is not the same foreground colour (another colour, or
    /// transparency). Out-of-frame positions are not pixels and
    /// never count, so a frame-filling solid scores exactly 0.
    pub outline_ratio: f64,
    /// 4-connected components of this colour's pixels.
    pub components: usize,
}

fn colour_components(fg: &[Option<[u8; 3]>], w: u32, h: u32, colour: [u8; 3]) -> usize {
    let mut seen = vec![false; fg.len()];
    let mut count = 0usize;
    for y in 0..h {
        for x in 0..w {
            let start = (y * w + x) as usize;
            if seen[start] || fg[start] != Some(colour) {
                seen[start] = true;
                continue;
            }
            count += 1;
            let mut stack = vec![(x, y)];
            seen[start] = true;
            while let Some((cx, cy)) = stack.pop() {
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let ni = (ny * w + nx) as usize;
                        if !seen[ni] && fg[ni] == Some(colour) {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
        }
    }
    count
}

/// Describe every palette colour present in a reference frame,
/// sorted by colour so the report is deterministic. An empty frame
/// (no foreground) yields an empty report.
pub fn palette_descriptors(frame: &RgbaImage) -> Vec<PaletteDescriptor> {
    let (w, h) = frame.dimensions();
    let fg: Vec<Option<[u8; 3]>> = frame
        .pixels()
        .map(|p| {
            if p[3] >= 128 {
                Some([p[0], p[1], p[2]])
            } else {
                None
            }
        })
        .collect();
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut total = 0u64;
    for (i, c) in fg.iter().enumerate() {
        if c.is_some() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            total += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    if total == 0 {
        return Vec::new();
    }
    let span_x = (max_x - min_x) as f64;
    let span_y = (max_y - min_y) as f64;
    let mut by_colour: BTreeMap<[u8; 3], Vec<usize>> = BTreeMap::new();
    for (i, c) in fg.iter().enumerate() {
        if let Some(c) = c {
            by_colour.entry(*c).or_default().push(i);
        }
    }
    let mut out = Vec::with_capacity(by_colour.len());
    for (colour, pixels) in by_colour {
        let n = pixels.len() as f64;
        let (mut mx, mut my) = (0f64, 0f64);
        for &i in &pixels {
            mx += (i as u32 % w) as f64;
            my += (i as u32 / w) as f64;
        }
        mx /= n;
        my /= n;
        let (mut vx, mut vy) = (0f64, 0f64);
        for &i in &pixels {
            let dx = (i as u32 % w) as f64 - mx;
            let dy = (i as u32 / w) as f64 - my;
            vx += dx * dx;
            vy += dy * dy;
        }
        let mut outline = 0u64;
        for &i in &pixels {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let neighbours = [
                (x.wrapping_sub(1), y, x > 0),
                (x + 1, y, x + 1 < w),
                (x, y.wrapping_sub(1), y > 0),
                (x, y + 1, y + 1 < h),
            ];
            if neighbours
                .iter()
                .any(|&(nx, ny, inside)| inside && fg[(ny * w + nx) as usize] != Some(colour))
            {
                outline += 1;
            }
        }
        out.push(PaletteDescriptor {
            colour,
            coverage: pixels.len() as f64 / total as f64,
            centroid_x: if span_x > 0.0 {
                (mx - min_x as f64) / span_x
            } else {
                0.5
            },
            centroid_y: if span_y > 0.0 {
                (my - min_y as f64) / span_y
            } else {
                0.5
            },
            spread_x: if span_x > 0.0 {
                (vx / n).sqrt() / span_x
            } else {
                0.0
            },
            spread_y: if span_y > 0.0 {
                (vy / n).sqrt() / span_y
            } else {
                0.0
            },
            outline_ratio: outline as f64 / n,
            components: colour_components(&fg, w, h, colour),
        });
    }
    out
}

// ---------------------------------------------------------- M11 sheet QC

/// Thresholds for the generation-side sheet QC screen.
#[derive(Clone, Copy, Debug)]
pub struct QcThresholds {
    /// Max tolerated key-spill pixels per frame.
    pub spill_max: u64,
    /// Max tolerated alpha components per frame (1 = one owned body).
    pub components_max: usize,
    /// Min normalised cross-correlation between consecutive frames.
    pub ncc_min: f64,
}

impl Default for QcThresholds {
    fn default() -> Self {
        QcThresholds {
            spill_max: 0,
            components_max: 1,
            ncc_min: 0.5,
        }
    }
}

/// One frame's QC measurements.
#[derive(Clone, Debug, Serialize)]
pub struct FrameQc {
    pub spill_px: u64,
    pub components: usize,
    pub largest_component_share: f64,
    pub lower_centroid_x: f64,
}

/// The sheet QC verdict over a frame set.
#[derive(Clone, Debug, Serialize)]
pub struct SheetQcReport {
    pub frames: Vec<FrameQc>,
    /// True when the lower-body centroid alternates side across the
    /// set (the walk-cycle leg-alternation signal).
    pub leg_alternation: bool,
    /// Worst (lowest) consecutive-frame NCC in the set.
    pub ncc_worst: f64,
    pub spill_ok: bool,
    pub ownership_ok: bool,
    pub ncc_ok: bool,
    pub pass: bool,
}

fn is_spill(p: &Rgba<u8>) -> bool {
    // Magenta-class spill: red and blue high, green far below both.
    p[3] >= 128
        && p[0] > 150
        && p[2] > 150
        && (p[0] as i32 - p[1] as i32) > 60
        && (p[2] as i32 - p[1] as i32) > 60
}

fn components(img: &RgbaImage) -> Vec<u64> {
    let (w, h) = img.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let mut sizes = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) as usize;
            if seen[idx] || img.get_pixel(x, y)[3] < 128 {
                seen[idx] = true;
                continue;
            }
            let mut stack = vec![(x, y)];
            seen[idx] = true;
            let mut size = 0u64;
            while let Some((cx, cy)) = stack.pop() {
                size += 1;
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let ni = (ny * w + nx) as usize;
                        if !seen[ni] && img.get_pixel(nx, ny)[3] >= 128 {
                            seen[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            sizes.push(size);
        }
    }
    sizes
}

fn lower_centroid_x(img: &RgbaImage) -> f64 {
    let h = img.height();
    let (mut sum, mut n) = (0f64, 0u64);
    for (x, y, p) in img.enumerate_pixels() {
        if y >= h / 2 && p[3] >= 128 {
            sum += x as f64;
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { sum / n as f64 }
}

fn ncc(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let lum =
        |p: &Rgba<u8>| -> f64 { 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64 };
    let (mut ma, mut mb, mut n) = (0f64, 0f64, 0u64);
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        ma += lum(pa);
        mb += lum(pb);
        n += 1;
    }
    if n == 0 {
        return 1.0;
    }
    ma /= n as f64;
    mb /= n as f64;
    let (mut num, mut da, mut db) = (0f64, 0f64, 0f64);
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        let (x, y) = (lum(pa) - ma, lum(pb) - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da == 0.0 || db == 0.0 {
        return 1.0;
    }
    num / (da.sqrt() * db.sqrt())
}

/// Generation-side sheet QC: chroma spill, component ownership,
/// leg alternation, and NCC drift — the deterministic defect screen
/// a generated sheet passes before any sprite-motion work is spent
/// on it. Numeric only; visual approval stays the Owner's eye.
pub fn sheet_qc(frames: &[RgbaImage], thresholds: &QcThresholds) -> SheetQcReport {
    let mut per_frame = Vec::new();
    let mut spill_ok = true;
    let mut ownership_ok = true;
    for f in frames {
        let spill_px = f.pixels().filter(|p| is_spill(p)).count() as u64;
        let comps = components(f);
        let total: u64 = comps.iter().sum();
        let largest = comps.iter().max().copied().unwrap_or(0);
        if spill_px > thresholds.spill_max {
            spill_ok = false;
        }
        if comps.len() > thresholds.components_max {
            ownership_ok = false;
        }
        per_frame.push(FrameQc {
            spill_px,
            components: comps.len(),
            largest_component_share: if total == 0 {
                0.0
            } else {
                largest as f64 / total as f64
            },
            lower_centroid_x: lower_centroid_x(f),
        });
    }
    let centroids: Vec<f64> = per_frame.iter().map(|f| f.lower_centroid_x).collect();
    let leg_alternation = centroids.len() >= 3 && {
        let mean = centroids.iter().sum::<f64>() / centroids.len() as f64;
        let signs: Vec<i32> = centroids
            .iter()
            .map(|c| if *c >= mean { 1 } else { -1 })
            .collect();
        signs.windows(2).all(|w| w[0] != w[1])
    };
    let ncc_worst = frames
        .windows(2)
        .map(|w| ncc(&w[0], &w[1]))
        .fold(1.0f64, f64::min);
    let ncc_ok = ncc_worst >= thresholds.ncc_min;
    SheetQcReport {
        frames: per_frame,
        leg_alternation,
        ncc_worst,
        spill_ok,
        ownership_ok,
        ncc_ok,
        pass: spill_ok && ownership_ok && ncc_ok,
    }
}

// ------------------------------------------------------- F-T2 cycle QA

/// Deterministic cycle-QA sub-scores (SABER follow-on F-T2, from
/// grill G5): the deterministic core of the $S_{anim}$ evaluation at
/// intake, beside M11's per-frame screen. Sub-scores are reported
/// separately by name, never combined into one number, so no
/// sub-score can hide another. The motion terms exist only against
/// a reference cycle; without one they are `None` and the
/// self-consistency terms (drift, flicker) carry the temporal
/// check, as the grill ruled. Numeric only; visual approval stays
/// the Owner's eye.
#[derive(Clone, Debug, Serialize)]
pub struct CycleQaReport {
    /// Fraction of all pixels in all frames with partial alpha
    /// (0 < a < 255): matte leakage in a hard-alpha intake.
    pub alpha_leak_rate: f64,
    /// Fraction of foreground pixels (alpha >= 128) whose RGB is
    /// not in the given palette.
    pub out_of_palette_rate: f64,
    /// Fraction of always-opaque positions whose colour at the last
    /// frame differs from the first: a region that should have
    /// returned to itself and did not.
    pub stationary_drift: f64,
    /// One-frame blips per always-opaque position per interior
    /// frame: a position whose colour leaves the colour its two
    /// neighbouring frames agree on, for exactly one frame.
    pub flicker_rate: f64,
    /// IoU of the candidate's and reference's motion masks
    /// (positions that change colour in at least one consecutive
    /// pair; 1.0 when both masks are empty). `None` without a
    /// reference of matching frame count.
    pub motion_iou: Option<f64>,
    /// Mean per-pair IoU of the frame-delta masks against the
    /// reference (1.0 for a pair whose deltas are both empty).
    /// `None` without a reference of matching frame count.
    pub frame_delta_fidelity: Option<f64>,
}

fn rgb_of(p: &Rgba<u8>) -> [u8; 3] {
    [p[0], p[1], p[2]]
}

fn motion_at(set: &[RgbaImage], x: u32, y: u32) -> bool {
    set.windows(2)
        .any(|pair| rgb_of(pair[0].get_pixel(x, y)) != rgb_of(pair[1].get_pixel(x, y)))
}

/// Score a candidate cycle. Temporal terms run over the frames'
/// shared extent (smallest width and height in the set), and only
/// over positions opaque (alpha = 255) in every frame: a position
/// that is ever partial or transparent is counted by the leak and
/// palette terms, never by drift or flicker. The motion terms
/// additionally require the position opaque in every reference
/// frame, and are `None` when the reference is absent, empty, or
/// of a different frame count.
pub fn cycle_qa(
    frames: &[RgbaImage],
    palette: &[[u8; 3]],
    reference: Option<&[RgbaImage]>,
) -> CycleQaReport {
    let (mut partial, mut total, mut fg_count, mut off_palette) = (0u64, 0u64, 0u64, 0u64);
    for f in frames {
        for p in f.pixels() {
            total += 1;
            if p[3] > 0 && p[3] < 255 {
                partial += 1;
            }
            if p[3] >= 128 {
                fg_count += 1;
                if !palette.contains(&rgb_of(p)) {
                    off_palette += 1;
                }
            }
        }
    }
    let rate = |n: u64, d: u64| if d == 0 { 0.0 } else { n as f64 / d as f64 };
    let mut report = CycleQaReport {
        alpha_leak_rate: rate(partial, total),
        out_of_palette_rate: rate(off_palette, fg_count),
        stationary_drift: 0.0,
        flicker_rate: 0.0,
        motion_iou: None,
        frame_delta_fidelity: None,
    };
    if frames.is_empty() {
        return report;
    }
    let n = frames.len();
    let w = frames.iter().map(|f| f.width()).min().unwrap_or(0);
    let h = frames.iter().map(|f| f.height()).min().unwrap_or(0);
    let opaque_in =
        |set: &[RgbaImage], x: u32, y: u32| set.iter().all(|f| f.get_pixel(x, y)[3] == 255);
    let (mut pop, mut drifted, mut blips) = (0u64, 0u64, 0u64);
    for y in 0..h {
        for x in 0..w {
            if !opaque_in(frames, x, y) {
                continue;
            }
            pop += 1;
            if rgb_of(frames[0].get_pixel(x, y)) != rgb_of(frames[n - 1].get_pixel(x, y)) {
                drifted += 1;
            }
            for t in 1..n.saturating_sub(1) {
                let prev = rgb_of(frames[t - 1].get_pixel(x, y));
                let cur = rgb_of(frames[t].get_pixel(x, y));
                let next = rgb_of(frames[t + 1].get_pixel(x, y));
                if prev == next && cur != prev {
                    blips += 1;
                }
            }
        }
    }
    report.stationary_drift = rate(drifted, pop);
    if n >= 3 {
        report.flicker_rate = rate(blips, pop * (n as u64 - 2));
    }
    if let Some(reference) = reference {
        if reference.len() == n && !reference.is_empty() {
            let mw = w.min(reference.iter().map(|f| f.width()).min().unwrap_or(0));
            let mh = h.min(reference.iter().map(|f| f.height()).min().unwrap_or(0));
            let mut mask: Vec<bool> = Vec::with_capacity((mw * mh) as usize);
            for y in 0..mh {
                for x in 0..mw {
                    mask.push(opaque_in(frames, x, y) && opaque_in(reference, x, y));
                }
            }
            let at = |x: u32, y: u32| mask[(y * mw + x) as usize];
            let (mut inter, mut union) = (0u64, 0u64);
            for y in 0..mh {
                for x in 0..mw {
                    if !at(x, y) {
                        continue;
                    }
                    let (cm, rm) = (motion_at(frames, x, y), motion_at(reference, x, y));
                    if cm && rm {
                        inter += 1;
                    }
                    if cm || rm {
                        union += 1;
                    }
                }
            }
            report.motion_iou = Some(if union == 0 {
                1.0
            } else {
                inter as f64 / union as f64
            });
            report.frame_delta_fidelity = Some(if n < 2 {
                1.0
            } else {
                let mut sum = 0f64;
                for t in 0..n - 1 {
                    let (mut pi, mut pu) = (0u64, 0u64);
                    for y in 0..mh {
                        for x in 0..mw {
                            if !at(x, y) {
                                continue;
                            }
                            let cd = rgb_of(frames[t].get_pixel(x, y))
                                != rgb_of(frames[t + 1].get_pixel(x, y));
                            let rd = rgb_of(reference[t].get_pixel(x, y))
                                != rgb_of(reference[t + 1].get_pixel(x, y));
                            if cd && rd {
                                pi += 1;
                            }
                            if cd || rd {
                                pu += 1;
                            }
                        }
                    }
                    sum += if pu == 0 { 1.0 } else { pi as f64 / pu as f64 };
                }
                sum / (n - 1) as f64
            });
        }
    }
    report
}

// -------------------------------------------------------- M18 loop select

/// What kind of loop is being selected; walks never ping-pong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopClass {
    Walk,
    Idle,
    Hover,
    Generic,
}

/// The chosen loop interval over a frame set.
#[derive(Clone, Debug, Serialize)]
pub struct LoopChoice {
    pub start: usize,
    pub len: usize,
    pub distance: f64,
    /// Frames that hold (feature-identical to their predecessor).
    pub holds: Vec<usize>,
    /// Always false for walk-class input; recorded, never hidden.
    pub ping_pong: bool,
}

fn feature(img: &RgbaImage) -> Vec<f32> {
    // 16x16 box-mean RGBA feature.
    let (w, h) = img.dimensions();
    let mut out = Vec::with_capacity(16 * 16 * 4);
    for by in 0..16u32 {
        for bx in 0..16u32 {
            let (x0, x1) = (bx * w / 16, ((bx + 1) * w / 16).max(bx * w / 16 + 1));
            let (y0, y1) = (by * h / 16, ((by + 1) * h / 16).max(by * h / 16 + 1));
            let mut sum = [0f64; 4];
            let mut n = 0u64;
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let p = img.get_pixel(x, y);
                    for c in 0..4 {
                        sum[c] += p[c] as f64;
                    }
                    n += 1;
                }
            }
            let n = n.max(1) as f64;
            for s in &sum {
                out.push((s / n / 255.0) as f32);
            }
        }
    }
    out
}

fn feature_l1(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y).abs() as f64)
        .sum::<f64>()
        / a.len().max(1) as f64
}

/// Choose a loop interval by pairwise feature L1 with hold
/// detection. Deterministic: ties break to the smallest start, then
/// the smallest length. Returns `None` when no pair fits the length
/// bounds.
pub fn select_loop(
    frames: &[RgbaImage],
    min_len: usize,
    max_len: usize,
    _class: LoopClass,
) -> Option<LoopChoice> {
    if frames.len() < 2 || min_len == 0 || max_len < min_len {
        return None;
    }
    let feats: Vec<Vec<f32>> = frames.iter().map(feature).collect();
    let mut holds = Vec::new();
    for i in 1..frames.len() {
        if feature_l1(&feats[i - 1], &feats[i]) <= 1e-9 {
            holds.push(i);
        }
    }
    let mut best: Option<(usize, usize, f64)> = None;
    for start in 0..frames.len() {
        for len in min_len..=max_len {
            let end = start + len;
            if end >= frames.len() {
                break;
            }
            let d = feature_l1(&feats[start], &feats[end]);
            let better = match best {
                None => true,
                Some((bs, bl, bd)) => {
                    d < bd - 1e-12
                        || ((d - bd).abs() <= 1e-12 && (start < bs || (start == bs && len < bl)))
                }
            };
            if better {
                best = Some((start, len, d));
            }
        }
    }
    best.map(|(start, len, distance)| LoopChoice {
        start,
        len,
        distance,
        holds,
        ping_pong: false, // walks never ping-pong; no class emits it here
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: u32, h: u32, fill: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba(fill))
    }

    // ---- M03 matte: validation + adversarial
    #[test]
    fn matte_keys_synthetic_magenta_ground() {
        let mut f = img(8, 8, [255, 0, 255, 255]);
        for y in 2..6 {
            for x in 2..6 {
                f.put_pixel(x, y, Rgba([200, 30, 30, 255]));
            }
        }
        let (out, report) = soft_matte(&f, None, 0.25);
        assert_eq!(report.key, [255, 0, 255]);
        assert_eq!(*out.get_pixel(0, 0), Rgba([255, 0, 255, 0]));
        assert_eq!(*out.get_pixel(3, 3), Rgba([200, 30, 30, 255]));
        assert_eq!(report.transparent_px, 48);
        assert_eq!(report.opaque_px, 16);
    }

    #[test]
    fn matte_green_key_and_despill() {
        let mut f = img(4, 4, [0, 255, 0, 255]);
        // A partial-edge pixel: green-dominant blend.
        f.put_pixel(1, 1, Rgba([40, 200, 40, 255]));
        let (out, report) = soft_matte(&f, Some([0, 255, 0]), 0.6);
        assert!(report.partial_px >= 1);
        let p = out.get_pixel(1, 1);
        assert!(
            p[1] <= 40,
            "despill must pull green down to the non-key max, got {p:?}"
        );
    }

    // ---- M04 grid recovery: exact on integer upscales
    fn upscale(src: &RgbaImage, k: u32) -> RgbaImage {
        let mut out = RgbaImage::new(src.width() * k, src.height() * k);
        for y in 0..out.height() {
            for x in 0..out.width() {
                out.put_pixel(x, y, *src.get_pixel(x / k, y / k));
            }
        }
        out
    }

    fn logical_fixture() -> RgbaImage {
        let mut f = RgbaImage::new(6, 5);
        for y in 0..5 {
            for x in 0..6 {
                let v = ((x * 37 + y * 91) % 251) as u8;
                f.put_pixel(
                    x,
                    y,
                    Rgba([v, 255 - v, ((u16::from(v) * 3) % 256) as u8, 255]),
                );
            }
        }
        f
    }

    #[test]
    fn grid_recovery_exact_at_2x_3x_4x() {
        let logical = logical_fixture();
        for k in [2u32, 3, 4] {
            let up = upscale(&logical, k);
            let (recovered, report) = recover_grid(&up, None);
            assert_eq!((report.period_x, report.period_y), (k, k), "k={k}");
            assert_eq!(recovered, logical, "k={k}");
        }
    }

    #[test]
    fn grid_recovery_locks_to_palette() {
        let logical = logical_fixture();
        let up = upscale(&logical, 3);
        let palette: Vec<[u8; 3]> = logical.pixels().map(|p| [p[0], p[1], p[2]]).collect();
        let (recovered, _) = recover_grid(&up, Some(&palette));
        assert_eq!(recovered, logical);
    }

    // ---- M07 colour lock: no-op proof + drift closure
    #[test]
    fn colour_lock_is_noop_on_master_colours() {
        let master = logical_fixture();
        let (out, report) = colour_lock(&master, &master.clone(), 4);
        assert_eq!(out, master);
        assert_eq!(report.mean_distance_before, 0.0);
        assert_eq!(report.mean_distance_after, 0.0);
    }

    #[test]
    fn colour_lock_closes_drift() {
        let master = logical_fixture();
        let mut drifted = master.clone();
        for p in drifted.pixels_mut() {
            p[0] = p[0].saturating_add(30);
        }
        let (_out, report) = colour_lock(&master, &drifted, 2);
        assert!(
            report.mean_distance_before > 20.0,
            "before={}",
            report.mean_distance_before
        );
        assert!(
            report.mean_distance_after < 1.0,
            "after={}",
            report.mean_distance_after
        );
    }

    // ---- F-T1 palette descriptors: hand-counted ground truth
    const RING: [u8; 3] = [220, 40, 40];
    const FILL: [u8; 3] = [40, 40, 220];

    fn ring_fill_frame() -> RgbaImage {
        // 10x10 transparent; the sprite is the border ring of the
        // (1,1)..=(8,8) region in RING, its 6x6 interior in FILL.
        let mut f = img(10, 10, [0, 0, 0, 0]);
        for y in 1..=8u32 {
            for x in 1..=8u32 {
                let c = if x == 1 || x == 8 || y == 1 || y == 8 {
                    RING
                } else {
                    FILL
                };
                f.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
            }
        }
        f
    }

    fn descriptor(frame: &RgbaImage, colour: [u8; 3]) -> PaletteDescriptor {
        palette_descriptors(frame)
            .into_iter()
            .find(|d| d.colour == colour)
            .expect("descriptor for colour")
    }

    #[test]
    fn descriptors_ring_and_fill_exact() {
        let f = ring_fill_frame();
        let ring = descriptor(&f, RING);
        assert_eq!(ring.coverage, 28.0 / 64.0);
        assert_eq!(ring.outline_ratio, 1.0);
        assert_eq!(ring.components, 1);
        assert_eq!((ring.centroid_x, ring.centroid_y), (0.5, 0.5));
        let fill = descriptor(&f, FILL);
        assert_eq!(fill.coverage, 36.0 / 64.0);
        assert!(
            (fill.outline_ratio - 20.0 / 36.0).abs() < 1e-12,
            "{}",
            fill.outline_ratio
        );
        assert_eq!(fill.components, 1);
        assert_eq!((fill.centroid_x, fill.centroid_y), (0.5, 0.5));
    }

    #[test]
    fn descriptors_solid_fill_zero_outline() {
        let f = img(8, 8, [90, 90, 90, 255]);
        let ds = palette_descriptors(&f);
        assert_eq!(ds.len(), 1);
        let d = &ds[0];
        assert_eq!(d.coverage, 1.0);
        assert_eq!(d.outline_ratio, 0.0);
        assert_eq!(d.components, 1);
        assert_eq!((d.centroid_x, d.centroid_y), (0.5, 0.5));
        assert!(
            (d.spread_x - 5.25f64.sqrt() / 7.0).abs() < 1e-12,
            "{}",
            d.spread_x
        );
        assert!(
            (d.spread_y - 5.25f64.sqrt() / 7.0).abs() < 1e-12,
            "{}",
            d.spread_y
        );
    }

    #[test]
    fn descriptors_four_dot_accent_components() {
        let mut f = img(8, 8, [0, 0, 0, 0]);
        for (x, y) in [(1u32, 1u32), (1, 6), (6, 1), (6, 6)] {
            f.put_pixel(x, y, Rgba([10, 200, 10, 255]));
        }
        let d = descriptor(&f, [10, 200, 10]);
        assert_eq!(d.components, 4);
        assert_eq!(d.coverage, 1.0);
        assert_eq!(d.outline_ratio, 1.0);
        assert_eq!((d.centroid_x, d.centroid_y), (0.5, 0.5));
        assert_eq!((d.spread_x, d.spread_y), (0.5, 0.5));
    }

    #[test]
    fn descriptors_empty_and_subthreshold_frames() {
        assert!(palette_descriptors(&img(4, 4, [0, 0, 0, 0])).is_empty());
        let mut f = img(4, 4, [0, 0, 0, 0]);
        f.put_pixel(0, 0, Rgba([9, 9, 9, 100])); // below the foreground floor
        f.put_pixel(1, 1, Rgba([8, 8, 8, 255]));
        let ds = palette_descriptors(&f);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].colour, [8, 8, 8]);
        assert_eq!(ds[0].coverage, 1.0);
    }

    #[test]
    fn colour_lock_names_outline_colour() {
        // 14x14 master: ring of the (1,1)..=(12,12) region in RING,
        // 10x10 FILL interior (the fill's outline ratio is 36/100,
        // below the naming floor; the ring's is exactly 1).
        let mut master = img(14, 14, [0, 0, 0, 0]);
        for y in 1..=12u32 {
            for x in 1..=12u32 {
                let c = if x == 1 || x == 12 || y == 1 || y == 12 {
                    RING
                } else {
                    FILL
                };
                master.put_pixel(x, y, Rgba([c[0], c[1], c[2], 255]));
            }
        }
        // Drift that touches the outline colour only.
        let mut drifted = master.clone();
        for y in 1..=12u32 {
            for x in 1..=12u32 {
                if x == 1 || x == 12 || y == 1 || y == 12 {
                    drifted.put_pixel(x, y, Rgba([250, 40, 40, 255]));
                }
            }
        }
        let (_out, report) = colour_lock(&master, &drifted, 2);
        assert_eq!(report.outline_colours, vec![RING]);
    }

    // ---- M11 sheet QC: planted defects caught, clean sheet passes
    fn body_frame(centroid_left: bool) -> RgbaImage {
        let mut f = img(16, 16, [0, 0, 0, 0]);
        for y in 2..14 {
            for x in 6..10 {
                f.put_pixel(x, y, Rgba([180, 120, 60, 255]));
            }
        }
        // Lower-body blob on one side: the "leg".
        let (lx, lw) = if centroid_left {
            (4u32, 3u32)
        } else {
            (9u32, 3u32)
        };
        for y in 10..15 {
            for x in lx..lx + lw {
                f.put_pixel(x, y, Rgba([180, 120, 60, 255]));
            }
        }
        f
    }

    #[test]
    fn sheet_qc_clean_walk_passes_with_alternation() {
        let frames = vec![
            body_frame(true),
            body_frame(false),
            body_frame(true),
            body_frame(false),
        ];
        let report = sheet_qc(&frames, &QcThresholds::default());
        assert!(report.pass, "{report:?}");
        assert!(report.leg_alternation);
    }

    #[test]
    fn sheet_qc_catches_spill_and_stray_component() {
        let mut f = body_frame(true);
        f.put_pixel(0, 0, Rgba([255, 0, 255, 255])); // spill + stray component
        let report = sheet_qc(&[f], &QcThresholds::default());
        assert!(!report.spill_ok);
        assert!(!report.ownership_ok);
        assert!(!report.pass);
    }

    // ---- F-T2 cycle QA: planted defects move exactly their sub-score
    const QA_A: [u8; 3] = [10, 20, 30];
    const QA_B: [u8; 3] = [200, 100, 50];
    const QA_PALETTE: [[u8; 3]; 2] = [QA_A, QA_B];

    fn qa_frame(block_x: u32) -> RgbaImage {
        let mut f = img(8, 8, [QA_A[0], QA_A[1], QA_A[2], 255]);
        for y in 3..5u32 {
            for x in block_x..block_x + 2 {
                f.put_pixel(x, y, Rgba([QA_B[0], QA_B[1], QA_B[2], 255]));
            }
        }
        f
    }

    /// A clean six-frame loop: the block walks 2 -> 3 -> 4, holds,
    /// and returns 3 -> 2. Every position's excursion is sustained
    /// (no one-frame blips) and every position ends on its starting
    /// colour.
    fn qa_clean_cycle() -> Vec<RgbaImage> {
        [2u32, 3, 4, 4, 3, 2].into_iter().map(qa_frame).collect()
    }

    fn assert_clean(q: &CycleQaReport) {
        assert_eq!(q.alpha_leak_rate, 0.0);
        assert_eq!(q.out_of_palette_rate, 0.0);
        assert_eq!(q.stationary_drift, 0.0);
        assert_eq!(q.flicker_rate, 0.0);
    }

    #[test]
    fn cycle_qa_clean_cycle_scores_clean() {
        let frames = qa_clean_cycle();
        let q = cycle_qa(&frames, &QA_PALETTE, None);
        assert_clean(&q);
        assert_eq!(q.motion_iou, None);
        assert_eq!(q.frame_delta_fidelity, None);
        let q = cycle_qa(&frames, &QA_PALETTE, Some(&frames));
        assert_clean(&q);
        assert_eq!(q.motion_iou, Some(1.0));
        assert_eq!(q.frame_delta_fidelity, Some(1.0));
    }

    #[test]
    fn cycle_qa_planted_flicker_moves_only_flicker() {
        let mut frames = qa_clean_cycle();
        // One interior frame, one static-background pixel blips to
        // the other palette colour and returns.
        frames[2].put_pixel(0, 0, Rgba([QA_B[0], QA_B[1], QA_B[2], 255]));
        let q = cycle_qa(&frames, &QA_PALETTE, None);
        assert_eq!(q.flicker_rate, 1.0 / 256.0);
        assert_eq!(q.alpha_leak_rate, 0.0);
        assert_eq!(q.out_of_palette_rate, 0.0);
        assert_eq!(q.stationary_drift, 0.0);
        assert_eq!(q.motion_iou, None);
    }

    #[test]
    fn cycle_qa_planted_drift_moves_only_drift() {
        let mut frames = qa_clean_cycle();
        // A static pixel changes in the last frame and does not
        // return: net displacement, no blip.
        frames[5].put_pixel(0, 0, Rgba([QA_B[0], QA_B[1], QA_B[2], 255]));
        let q = cycle_qa(&frames, &QA_PALETTE, None);
        assert_eq!(q.stationary_drift, 1.0 / 64.0);
        assert_eq!(q.flicker_rate, 0.0);
        assert_eq!(q.alpha_leak_rate, 0.0);
        assert_eq!(q.out_of_palette_rate, 0.0);
    }

    #[test]
    fn cycle_qa_planted_wrong_motion_moves_only_motion_scores() {
        let reference = qa_clean_cycle();
        // The block teleports to x=5 for the middle of the cycle
        // instead of walking: sustained, returns at the end, so
        // drift and flicker stay clean and only the motion terms
        // move. Hand-counted: motion IoU 6/10, delta fidelity
        // (0.2 + 0 + 1 + 0 + 0.2) / 5.
        let candidate: Vec<RgbaImage> = [2u32, 5, 5, 5, 5, 2].into_iter().map(qa_frame).collect();
        let q = cycle_qa(&candidate, &QA_PALETTE, Some(&reference));
        assert_clean(&q);
        let iou = q.motion_iou.expect("motion iou");
        assert!((iou - 0.6).abs() < 1e-12, "{iou}");
        let fidelity = q.frame_delta_fidelity.expect("delta fidelity");
        assert!((fidelity - 0.28).abs() < 1e-12, "{fidelity}");
    }

    #[test]
    fn cycle_qa_planted_alpha_leak_moves_only_leak() {
        let mut frames = qa_clean_cycle();
        for x in 0..4u32 {
            frames[2].put_pixel(x, 0, Rgba([QA_A[0], QA_A[1], QA_A[2], 128]));
        }
        let q = cycle_qa(&frames, &QA_PALETTE, None);
        assert_eq!(q.alpha_leak_rate, 4.0 / 384.0);
        assert_eq!(q.out_of_palette_rate, 0.0);
        assert_eq!(q.stationary_drift, 0.0);
        assert_eq!(q.flicker_rate, 0.0);
    }

    #[test]
    fn cycle_qa_planted_off_palette_moves_only_palette() {
        let mut frames = qa_clean_cycle();
        for f in frames.iter_mut() {
            f.put_pixel(7, 7, Rgba([1, 2, 3, 255]));
        }
        let q = cycle_qa(&frames, &QA_PALETTE, None);
        assert_eq!(q.out_of_palette_rate, 6.0 / 384.0);
        assert_eq!(q.alpha_leak_rate, 0.0);
        assert_eq!(q.stationary_drift, 0.0);
        assert_eq!(q.flicker_rate, 0.0);
    }

    #[test]
    fn cycle_qa_degenerate_inputs() {
        let q = cycle_qa(&[], &QA_PALETTE, None);
        assert_clean(&q);
        assert_eq!(q.motion_iou, None);
        let q = cycle_qa(&[qa_frame(2)], &QA_PALETTE, None);
        assert_clean(&q);
        // A reference of a different frame count yields no motion
        // terms; the self-consistency terms still score.
        let frames = qa_clean_cycle();
        let short = qa_clean_cycle()[..3].to_vec();
        let q = cycle_qa(&frames, &QA_PALETTE, Some(&short));
        assert_clean(&q);
        assert_eq!(q.motion_iou, None);
        assert_eq!(q.frame_delta_fidelity, None);
    }

    // ---- M18 loop select: planted cycle found, holds detected
    #[test]
    fn loop_select_finds_planted_cycle() {
        let a = img(8, 8, [200, 0, 0, 255]);
        let b = img(8, 8, [0, 200, 0, 255]);
        let c = img(8, 8, [0, 0, 200, 255]);
        // A B C A B C A — the cycle is length 3 from 0.
        let frames = vec![
            a.clone(),
            b.clone(),
            c.clone(),
            a.clone(),
            b.clone(),
            c.clone(),
            a,
        ];
        let choice = select_loop(&frames, 2, 5, LoopClass::Walk).expect("a loop");
        assert_eq!((choice.start, choice.len), (0, 3));
        assert!(!choice.ping_pong);
    }

    #[test]
    fn loop_select_detects_holds() {
        let a = img(8, 8, [10, 10, 10, 255]);
        let b = img(8, 8, [90, 90, 90, 255]);
        let frames = vec![a.clone(), a.clone(), b.clone(), a];
        let choice = select_loop(&frames, 1, 3, LoopClass::Idle).expect("a loop");
        assert_eq!(choice.holds, vec![1]);
    }
}
