//! Laplace reference-check signal functions. Port of the pure
//! functions in the Python `validate/laplace_check.py` (cycle period
//! and lower-band lag over cleaned landmarks); the video cutting and
//! estimation in that script ride the named estimator residue.

use crate::V3;

/// Landmark indices of the core band (shoulders/elbows/wrists/hips).
pub const CORE: [usize; 8] = [11, 12, 13, 14, 15, 16, 23, 24];
/// Landmark indices of the lower band (ankles/toes).
pub const LOWER: [usize; 4] = [27, 28, 31, 32];

/// Mean per-frame landmark speed over the given index set.
pub fn motion_signal(p: &[Vec<V3>], idx: &[usize]) -> Vec<f64> {
    if p.len() < 2 {
        return Vec::new();
    }
    (0..p.len() - 1)
        .map(|i| {
            let s: f64 = idx
                .iter()
                .map(|&j| crate::pose_math::norm(crate::pose_math::sub(p[i + 1][j], p[i][j])))
                .sum();
            s / idx.len() as f64
        })
        .collect()
}

/// Dominant autocorrelation period in seconds, with its correlation.
pub fn autocorr_period(x: &[f64], fps: f64, lo: f64, hi: f64) -> (f64, f64) {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let xc: Vec<f64> = x.iter().map(|v| v - mean).collect();
    let n = xc.len();
    let mut ac = vec![0.0; n];
    for (k, cell) in ac.iter_mut().enumerate() {
        *cell = (0..n - k).map(|i| xc[i] * xc[i + k]).sum();
    }
    let ac0 = ac[0];
    for v in ac.iter_mut() {
        *v /= ac0;
    }
    let a = (lo * fps) as usize;
    let b = ((hi * fps) as usize).min(n);
    let mut k_best = a;
    for k in a + 1..b {
        if ac[k] > ac[k_best] {
            k_best = k;
        }
    }
    (k_best as f64 / fps, ac[k_best])
}

/// Lag of `b` behind `a` (seconds) at peak normalised correlation,
/// with the correlation value.
pub fn xcorr_lag(a_in: &[f64], b_in: &[f64], fps: f64, max_lag: f64) -> (f64, f64) {
    let n = a_in.len().min(b_in.len());
    let ma = a_in[..n].iter().sum::<f64>() / n as f64;
    let mb = b_in[..n].iter().sum::<f64>() / n as f64;
    let a: Vec<f64> = a_in[..n].iter().map(|v| v - ma).collect();
    let b: Vec<f64> = b_in[..n].iter().map(|v| v - mb).collect();
    let mut best = (0.0, -2.0);
    let m = (max_lag * fps) as i64;
    for k in -m..=m {
        let (x, y): (&[f64], &[f64]) = if k >= 0 {
            let ku = k as usize;
            if ku >= n {
                continue;
            }
            (&a[..n - ku], &b[ku..])
        } else {
            let ku = (-k) as usize;
            if ku >= n {
                continue;
            }
            (&a[ku..], &b[..n - ku])
        };
        if x.len() < 10 {
            continue;
        }
        let dot: f64 = x.iter().zip(y.iter()).map(|(u, v)| u * v).sum();
        let nx = x.iter().map(|u| u * u).sum::<f64>().sqrt();
        let ny = y.iter().map(|u| u * u).sum::<f64>().sqrt();
        let r = dot / (nx * ny);
        if r > best.1 {
            best = (k as f64 / fps, r);
        }
    }
    best
}
