//! Deterministic cleanup stage. Port of the Python `mocap/cleanup.py`,
//! operation for operation, in the same order, with the same report
//! semantics (including the Python report's per-coordinate counting of
//! filled samples and held gaps — preserved so the differential is
//! exact, and named here rather than silently "fixed").

use crate::retarget::{ANK_L, ANK_R};
use crate::savgol::savgol_filter;
use crate::{LANDMARKS, Result, V3, invalid};

/// Cleanup parameters (the subset of the pipeline config this stage
/// reads, mirroring the dict the Python CLI assembles).
#[derive(Debug, Clone)]
pub struct CleanupConfig {
    pub confidence_tau: f64,
    pub spike_cap_mps: f64,
    pub max_gap: i64,
    pub savgol_window: usize,
    pub savgol_poly: usize,
    pub foot_contact_eps_m: f64,
    pub foot_pin_min_frames: usize,
    /// Clip rate in frames per second (`rate_num / rate_den`).
    pub rate: f64,
}

/// What each cleanup operation touched; becomes part of the loss report.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CleanupReport {
    pub gated: usize,
    pub spikes: usize,
    pub filled: usize,
    pub held_gaps: Vec<[i64; 3]>,
    pub foot_pinned_frames: usize,
}

fn true_runs(mask: &[bool]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < mask.len() {
        if mask[i] {
            let mut j = i;
            while j < mask.len() && mask[j] {
                j += 1;
            }
            runs.push((i, j));
            i = j;
        } else {
            i += 1;
        }
    }
    runs
}

/// numpy `interp` over the valid samples (linear, end-held).
fn interp(idx_valid: &[usize], col_valid: &[f64], n: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    for (i, cell) in out.iter_mut().enumerate() {
        if i <= idx_valid[0] {
            *cell = col_valid[0];
        } else if i >= idx_valid[idx_valid.len() - 1] {
            *cell = col_valid[col_valid.len() - 1];
        } else {
            let k = idx_valid.partition_point(|&x| x < i);
            let (x0, x1) = (idx_valid[k - 1], idx_valid[k]);
            let (y0, y1) = (col_valid[k - 1], col_valid[k]);
            *cell = y0 + (y1 - y0) * ((i - x0) as f64) / ((x1 - x0) as f64);
        }
    }
    out
}

/// numpy percentile with linear interpolation (the default method).
fn percentile(values: &[f64], q: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    assert!(n > 0, "percentile of an empty slice is a caller bug");
    let rank = q / 100.0 * (n - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(n - 1);
    let frac = rank - lo as f64;
    sorted[lo] + (sorted[hi] - sorted[lo]) * frac
}

fn median(values: &[f64]) -> f64 {
    percentile(values, 50.0)
}

/// Clean one landmark track set. `world` is (frames, 33, 3);
/// `visibility` is (frames, 33). Returns (cleaned, report).
pub fn cleanup(
    world: &[Vec<V3>],
    visibility: &[Vec<f64>],
    cfg: &CleanupConfig,
) -> Result<(Vec<Vec<V3>>, CleanupReport)> {
    if world.len() != visibility.len() {
        return invalid("world/visibility frame counts differ");
    }
    if world.iter().any(|f| f.len() != LANDMARKS) {
        return invalid("world frames must carry 33 landmarks");
    }
    let n = world.len();
    let mut report = CleanupReport::default();
    let mut p: Vec<Vec<V3>> = world.to_vec();
    let mut missing = vec![vec![false; LANDMARKS]; n];

    let bad_count: usize = (0..n)
        .map(|i| {
            (0..LANDMARKS)
                .filter(|&j| visibility[i][j] < cfg.confidence_tau)
                .count()
        })
        .sum();
    report.gated = bad_count;
    for i in 0..n {
        for j in 0..LANDMARKS {
            if visibility[i][j] < cfg.confidence_tau {
                missing[i][j] = true;
            }
        }
    }

    let cap = cfg.spike_cap_mps / cfg.rate;
    if n > 1 {
        let mut spike = vec![vec![false; LANDMARKS]; n];
        for i in 0..n - 1 {
            for j in 0..LANDMARKS {
                let d = crate::pose_math::sub(p[i + 1][j], p[i][j]);
                let speed = crate::pose_math::norm(d);
                let pair_ok = !missing[i + 1][j] && !missing[i][j];
                if speed > cap && pair_ok {
                    spike[i + 1][j] = true;
                }
            }
        }
        report.spikes = spike.iter().flatten().filter(|&&s| s).count();
        for i in 0..n {
            for j in 0..LANDMARKS {
                if spike[i][j] {
                    missing[i][j] = true;
                }
            }
        }
    }

    // Gap fill per landmark/coordinate (Python counts `filled` and
    // appends held gaps once per coordinate — preserved, see module doc).
    for j in 0..LANDMARKS {
        let m: Vec<bool> = (0..n).map(|i| missing[i][j]).collect();
        if m.iter().all(|&x| x) {
            continue;
        }
        for c in 0..3 {
            let col: Vec<f64> = (0..n).map(|i| p[i][j][c]).collect();
            let idx_valid: Vec<usize> = (0..n).filter(|&i| !m[i]).collect();
            if idx_valid.is_empty() {
                continue;
            }
            let col_valid: Vec<f64> = idx_valid.iter().map(|&i| col[i]).collect();
            let mut filled = interp(&idx_valid, &col_valid, n);
            for (a, b) in true_runs(&m) {
                if (b - a) as i64 > cfg.max_gap {
                    let src = if a > 0 { a - 1 } else { b };
                    if src < n {
                        for cell in filled.iter_mut().take(b).skip(a) {
                            *cell = col[src];
                        }
                    }
                    report.held_gaps.push([a as i64, b as i64, j as i64]);
                } else {
                    report.filled += b - a;
                }
            }
            for (frame, value) in p.iter_mut().zip(filled.iter()) {
                frame[j][c] = *value;
            }
        }
    }

    let w = cfg.savgol_window;
    if n >= w && w >= 3 {
        for j in 0..LANDMARKS {
            for c in 0..3 {
                let col: Vec<f64> = (0..n).map(|i| p[i][j][c]).collect();
                let smoothed = savgol_filter(&col, w, cfg.savgol_poly)?;
                for (frame, value) in p.iter_mut().zip(smoothed.iter()) {
                    frame[j][c] = *value;
                }
            }
        }
    }

    // Foot pin: height axis is -y in MediaPipe world landmarks.
    let heights: Vec<[f64; 2]> = (0..n).map(|i| [-p[i][ANK_L][1], -p[i][ANK_R][1]]).collect();
    let all_heights: Vec<f64> = heights.iter().flat_map(|h| h.iter().copied()).collect();
    let ground = percentile(&all_heights, 2.0);
    let eps = cfg.foot_contact_eps_m;
    for (k, ank) in [ANK_L, ANK_R].iter().enumerate() {
        let contact: Vec<bool> = (0..n).map(|i| heights[i][k] < ground + eps).collect();
        for (a, b) in true_runs(&contact) {
            if b - a >= cfg.foot_pin_min_frames {
                let med0 = median(&(a..b).map(|i| p[i][*ank][0]).collect::<Vec<_>>());
                let med2 = median(&(a..b).map(|i| p[i][*ank][2]).collect::<Vec<_>>());
                for frame in p[a..b].iter_mut() {
                    frame[*ank][0] = med0;
                    frame[*ank][2] = med2;
                }
                report.foot_pinned_frames += b - a;
            }
        }
    }
    Ok((p, report))
}

/// Median helper shared with the emit stage.
pub fn median_f64(values: &[f64]) -> f64 {
    median(values)
}

/// Percentile helper shared with tests.
pub fn percentile_f64(values: &[f64], q: f64) -> f64 {
    percentile(values, q)
}
