//! Savitzky-Golay smoothing with scipy `mode="interp"` semantics,
//! re-implemented deterministically: for every output sample, fit a
//! polynomial of degree `poly` by least squares to the clamped window
//! around the sample and evaluate it at the sample. That is exactly
//! what scipy's interp mode computes (interior samples reduce to the
//! fixed FIR coefficients; edge samples use the window fit).
//!
//! The least-squares solve uses normal equations with Gaussian
//! elimination and partial pivoting — deterministic operation order,
//! float64 throughout, matching the Python oracle to ~1e-12.

use crate::{Result, invalid};

/// Maximum smoothing window (named bound; the pipeline uses 5 and 31).
pub const WINDOW_MAX: usize = 1025;

/// Smooth `data` with a Savitzky-Golay filter. Caller guarantees
/// `data.len() >= window` (the Python stages skip otherwise).
pub fn savgol_filter(data: &[f64], window: usize, poly: usize) -> Result<Vec<f64>> {
    if window < 3 || window % 2 == 0 || window > WINDOW_MAX {
        return invalid(format!("savgol window {window} out of contract"));
    }
    if poly >= window {
        return invalid(format!("savgol poly {poly} >= window {window}"));
    }
    if data.len() < window {
        return invalid("savgol input shorter than window");
    }
    let n = data.len();
    let half = window / 2;
    let mut out = vec![0.0; n];
    for (i, cell) in out.iter_mut().enumerate() {
        let start = i.saturating_sub(half).min(n - window);
        // Local coordinates centred on i keep the Vandermonde conditioned.
        let mut ata = vec![vec![0.0; poly + 1]; poly + 1];
        let mut atb = vec![0.0; poly + 1];
        for (k, &y) in data.iter().enumerate().take(start + window).skip(start) {
            let x = k as f64 - i as f64;
            let mut xp = vec![1.0; poly + 1];
            for p in 1..=poly {
                xp[p] = xp[p - 1] * x;
            }
            for r in 0..=poly {
                atb[r] += xp[r] * y;
                for c in 0..=poly {
                    ata[r][c] += xp[r] * xp[c];
                }
            }
        }
        let coef = solve(&mut ata, &mut atb)?;
        *cell = coef[0]; // evaluate at x = 0
    }
    Ok(out)
}

fn solve(a: &mut [Vec<f64>], b: &mut [f64]) -> Result<Vec<f64>> {
    let n = b.len();
    for col in 0..n {
        // partial pivot
        let mut piv = col;
        for r in col + 1..n {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return invalid("savgol normal equations are singular");
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let d = a[col][col];
        let pivot_row: Vec<f64> = a[col][col..].to_vec();
        for r in 0..n {
            if r != col && a[r][col] != 0.0 {
                let factor = a[r][col] / d;
                for (off, cell) in a[r][col..].iter_mut().enumerate() {
                    *cell -= factor * pivot_row[off];
                }
                let v = factor * b[col];
                b[r] -= v;
            }
        }
    }
    Ok((0..n).map(|i| b[i] / a[i][i]).collect())
}

#[cfg(test)]
mod tests {
    use super::savgol_filter;

    #[test]
    fn window5_poly2_matches_scipy_coefficients() {
        // scipy savgol_coeffs(5, 2) = [-3, 12, 17, 12, -3] / 35 for the
        // interior; a linear ramp is preserved exactly by a poly-2 fit.
        let ramp: Vec<f64> = (0..9).map(|i| i as f64 * 0.5 - 1.0).collect();
        let out = savgol_filter(&ramp, 5, 2).expect("ramp smooths");
        for (a, b) in out.iter().zip(ramp.iter()) {
            assert!((a - b).abs() < 1e-12, "ramp changed: {a} vs {b}");
        }
        // Impulse response at the centre equals the centre coefficient.
        let mut imp = vec![0.0; 9];
        imp[4] = 35.0;
        let out = savgol_filter(&imp, 5, 2).expect("impulse smooths");
        assert!((out[4] - 17.0).abs() < 1e-9, "centre {}", out[4]);
        assert!((out[3] - 12.0).abs() < 1e-9, "left {}", out[3]);
        assert!((out[2] + 3.0).abs() < 1e-9, "far {}", out[2]);
    }
}
