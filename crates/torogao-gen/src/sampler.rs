//! The samplers: DPM-Solver++(2M), Euler, Euler ancestral,
//! DPM-Solver++ SDE, DPM-Solver++(2M) SDE, and UniPC (bh1),
//! plus the two guidance modifiers that compose inside the
//! denoiser closure (CFG-rescale and APG). All are
//! transcribed from the algorithms' recurrences as ComfyUI's
//! k-diffusion port executes them (`sample_dpmpp_2m`,
//! `sample_euler`, `sample_euler_ancestral`,
//! `sample_dpmpp_sde`, `sample_dpmpp_2m_sde`, `sample_unipc`
//! — the oracle source read as spec, no code taken). The
//! denoiser closure returns the model's x0 (denoised)
//! prediction; CFG composition happens inside the closure.

use candle::Tensor;

use crate::error::{GenError, Result};

/// Which sampler walks the ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerKind {
    /// DPM-Solver++(2M) — the Stage 1/2 sampler.
    Dpmpp2m,
    /// Euler (Karras Algorithm 2, no churn) — deterministic.
    Euler,
    /// Euler ancestral (eta 1) — the D-555 recipe's
    /// sampler; needs a per-step fresh-noise source.
    EulerAncestral,
    /// DPM-Solver++ SDE (eta 1, r = 1/2) — stochastic;
    /// needs a per-step fresh-noise source (two draws per
    /// non-terminal step).
    DpmppSde,
    /// DPM-Solver++(2M) SDE (eta 1, midpoint) — the
    /// wai production graphs' sampler; needs a per-step
    /// fresh-noise source, like the ancestral sampler.
    Dpmpp2mSde,
    /// UniPC (bh1 variant, multistep predictor-corrector,
    /// order min(3, steps - 1)) — deterministic.
    Unipc,
}

impl SamplerKind {
    /// The stable name used in run records and CLI flags
    /// (the oracle's own spellings).
    pub fn name(self) -> &'static str {
        match self {
            Self::Dpmpp2m => "dpmpp_2m",
            Self::Euler => "euler",
            Self::EulerAncestral => "euler_ancestral",
            Self::DpmppSde => "dpmpp_sde",
            Self::Dpmpp2mSde => "dpmpp_2m_sde",
            Self::Unipc => "unipc",
        }
    }

    /// Parse a sampler name (the CLI/record spelling).
    ///
    /// # Errors
    /// Returns `gen_limit` on an unknown name.
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "dpmpp_2m" => Ok(Self::Dpmpp2m),
            "euler" => Ok(Self::Euler),
            "euler_ancestral" => Ok(Self::EulerAncestral),
            "dpmpp_sde" => Ok(Self::DpmppSde),
            "dpmpp_2m_sde" => Ok(Self::Dpmpp2mSde),
            "unipc" => Ok(Self::Unipc),
            other => Err(GenError::Limit {
                field: "sampler",
                detail: format!("unknown sampler {other:?}"),
            }),
        }
    }
}

/// Run DPM++ 2M over `sigmas` (descending, terminal zero
/// included), starting from `x` (already noise-scaled).
///
/// # Errors
/// Returns the first error the denoiser raises, or a tensor
/// error from the sampler algebra.
pub fn dpmpp_2m<F>(mut x: Tensor, sigmas: &[f64], mut denoise: F) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
{
    assert!(sigmas.len() >= 2, "a ladder needs at least one step");
    let mut old_denoised: Option<Tensor> = None;
    let mut prev_t = 0.0f64;
    for i in 0..sigmas.len() - 1 {
        let denoised = denoise(&x, sigmas[i])?;
        let t = -sigmas[i].ln();
        let t_next = if sigmas[i + 1] == 0.0 {
            f64::INFINITY
        } else {
            -sigmas[i + 1].ln()
        };
        let h = t_next - t;
        let sigma_ratio = if sigmas[i + 1] == 0.0 {
            0.0
        } else {
            sigmas[i + 1] / sigmas[i]
        };
        if sigmas[i + 1] == 0.0 {
            // x = (sigma_next / sigma) * x - expm1(-h) * denoised
            let coeff = (-h).exp_m1();
            x = ((x * sigma_ratio)? - (denoised.clone() * coeff)?)?;
        } else if let Some(old) = old_denoised.as_ref() {
            let h_last = t - prev_t;
            let r = h_last / h;
            let d = ((denoised.clone() * (1.0 + 1.0 / (2.0 * r)))? - (old * (1.0 / (2.0 * r)))?)?;
            let coeff = (-h).exp_m1();
            x = ((x * sigma_ratio)? - (d * coeff)?)?;
        } else {
            // First step: no previous denoised estimate yet.
            let coeff = (-h).exp_m1();
            x = ((x * sigma_ratio)? - (denoised.clone() * coeff)?)?;
        }
        prev_t = t;
        old_denoised = Some(denoised);
    }
    Ok(x)
}

/// Run DPM++ 2M SDE over `sigmas` (descending, terminal
/// zero included), starting from `x` (already
/// noise-scaled), at eta = 1 and s_noise = 1 with the
/// midpoint second-order correction — the oracle's
/// defaults for the `dpmpp_2m_sde` sampler name.
/// `fresh_noise` supplies one unit-Gaussian tensor shaped
/// like `x` per non-terminal step; the oracle draws from
/// a Brownian-tree sampler keyed on the run seed, so
/// cross-stack noise identity is not claimed, only the
/// recurrence (the pipeline's counter-based stream is the
/// caller's, exactly as for Euler ancestral).
///
/// For the estate's EPS discrete sampling the oracle's
/// half-log-SNR is lambda(sigma) = -ln sigma and
/// alpha_t = sigma_next * exp(lambda_t) = 1; the
/// transcription keeps alpha_t in its computed form so
/// the algebra reads as the oracle's. The oracle's
/// first-sigma SNR offset applies only to CONST sampling
/// and is a no-op here.
///
/// # Errors
/// Returns the first error the denoiser or the noise
/// source raises, or a tensor error from the algebra.
pub fn dpmpp_2m_sde<F, N>(
    mut x: Tensor,
    sigmas: &[f64],
    mut denoise: F,
    mut fresh_noise: N,
) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
    N: FnMut() -> Result<Tensor>,
{
    assert!(sigmas.len() >= 2, "a ladder needs at least one step");
    let eta = 1.0f64;
    let mut old_denoised: Option<Tensor> = None;
    let mut h_last = 0.0f64;
    for i in 0..sigmas.len() - 1 {
        let denoised = denoise(&x, sigmas[i])?;
        if sigmas[i + 1] == 0.0 {
            // Terminal step: land on the prediction, no
            // noise drawn (the oracle's explicit branch).
            x = denoised.clone();
        } else {
            let lambda_s = -sigmas[i].ln();
            let lambda_t = -sigmas[i + 1].ln();
            let h = lambda_t - lambda_s;
            let h_eta = h * (eta + 1.0);
            let alpha_t = sigmas[i + 1] * lambda_t.exp();
            // (-h_eta).expm1().neg() in the oracle's form.
            let phi = -(-h_eta).exp_m1();
            let x_coeff = (sigmas[i + 1] / sigmas[i]) * (-h * eta).exp();
            x = ((x * x_coeff)? + (denoised.clone() * (alpha_t * phi))?)?;
            if let Some(old) = old_denoised.as_ref() {
                let r = h_last / h;
                let corr = ((denoised.clone() - old)? * (0.5 * alpha_t * phi / r))?;
                x = (x + corr)?;
            }
            // sqrt(-expm1(-2 * h * eta)) * sigma_next,
            // s_noise = 1.
            let noise_coeff = sigmas[i + 1] * (-(-2.0 * h * eta).exp_m1()).sqrt();
            x = (x + (fresh_noise()? * noise_coeff)?)?;
            h_last = h;
        }
        old_denoised = Some(denoised);
    }
    Ok(x)
}

/// The ancestral step split (k-diffusion
/// `get_ancestral_step`, eta = 1): from `sigma_from` toward
/// `sigma_to`, returns `(sigma_down, sigma_up)` — the
/// deterministic step lands at sigma_down and fresh noise
/// at sigma_up restores the marginal. At sigma_to = 0 the
/// split is (0, 0): the step lands exactly on the
/// denoised prediction.
pub fn ancestral_step(sigma_from: f64, sigma_to: f64) -> (f64, f64) {
    assert!(sigma_from > 0.0, "ancestral step needs sigma_from > 0");
    assert!(sigma_to >= 0.0, "sigma_to cannot be negative");
    if sigma_to == 0.0 {
        return (0.0, 0.0);
    }
    let sigma_up = (sigma_to * sigma_to * (sigma_from * sigma_from - sigma_to * sigma_to)
        / (sigma_from * sigma_from))
        .sqrt()
        .min(sigma_to);
    let sigma_down = (sigma_to * sigma_to - sigma_up * sigma_up).sqrt();
    (sigma_down, sigma_up)
}

/// Run Euler ancestral over `sigmas` (descending, terminal
/// zero included), starting from `x` (already
/// noise-scaled). `fresh_noise` supplies one unit-Gaussian
/// tensor shaped like `x` per step that needs one; it is
/// called only when the step's sigma_up is positive, so
/// the noise stream's draw count is a function of the
/// ladder alone. The stream itself is the caller's (the
/// pipeline's counter-based stream, seeded from the run
/// seed — the oracle draws from its own RNG, so cross-stack
/// noise identity is not claimed, only the recurrence).
///
/// # Errors
/// Returns the first error the denoiser or the noise
/// source raises, or a tensor error from the algebra.
pub fn euler_ancestral<F, N>(
    mut x: Tensor,
    sigmas: &[f64],
    mut denoise: F,
    mut fresh_noise: N,
) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
    N: FnMut() -> Result<Tensor>,
{
    assert!(sigmas.len() >= 2, "a ladder needs at least one step");
    for i in 0..sigmas.len() - 1 {
        let denoised = denoise(&x, sigmas[i])?;
        let (sigma_down, sigma_up) = ancestral_step(sigmas[i], sigmas[i + 1]);
        if sigma_down == 0.0 {
            // Terminal step: land on the prediction, no
            // noise drawn (the oracle's explicit branch).
            x = denoised;
        } else {
            let d = ((&x - &denoised)? / sigmas[i])?;
            x = (x + (d * (sigma_down - sigmas[i]))?)?;
            if sigma_up > 0.0 {
                x = (x + (fresh_noise()? * sigma_up)?)?;
            }
        }
    }
    Ok(x)
}

/// Run Euler over `sigmas` (descending, terminal zero
/// included), starting from `x` (already noise-scaled) —
/// Karras et al. Algorithm 2 with no churn, as the oracle's
/// `sample_euler` executes it at its defaults. There is no
/// terminal special case: the final step's dt lands the
/// state on the prediction up to float rounding, exactly
/// as the oracle's arithmetic does.
///
/// # Errors
/// Returns the first error the denoiser raises, or a tensor
/// error from the sampler algebra.
pub fn euler<F>(mut x: Tensor, sigmas: &[f64], mut denoise: F) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
{
    assert!(sigmas.len() >= 2, "a ladder needs at least one step");
    for i in 0..sigmas.len() - 1 {
        let denoised = denoise(&x, sigmas[i])?;
        let d = ((&x - &denoised)? / sigmas[i])?;
        x = (x + (d * (sigmas[i + 1] - sigmas[i]))?)?;
    }
    Ok(x)
}

/// Run DPM-Solver++ SDE over `sigmas` (descending, terminal
/// zero included), starting from `x` (already noise-scaled),
/// at eta = 1, s_noise = 1, r = 1/2 — the oracle's
/// `sample_dpmpp_sde` defaults. Each non-terminal step is
/// two staged ancestral steps (to the lambda-midpoint, then
/// to the step end) with the second stage's model value
/// taken whole (fac = 1/(2r) = 1 at r = 1/2). For the
/// estate's EPS sampling lambda(sigma) = -ln sigma and
/// alpha = sigma * exp(lambda) = 1, so the alpha factors
/// the oracle carries are kept in computed form nowhere —
/// they are identically 1 and the transcription says so.
/// `fresh_noise` supplies one unit-Gaussian tensor shaped
/// like `x` per stage whose sigma_up is positive (two per
/// non-terminal step, midpoint first); the stream is the
/// caller's counter-based stream, so cross-stack noise
/// identity is not claimed, only the recurrence. The
/// terminal step lands on the prediction and draws no
/// noise (the oracle's explicit branch).
///
/// # Errors
/// Returns the first error the denoiser or the noise
/// source raises, or a tensor error from the algebra.
pub fn dpmpp_sde<F, N>(
    mut x: Tensor,
    sigmas: &[f64],
    mut denoise: F,
    mut fresh_noise: N,
) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
    N: FnMut() -> Result<Tensor>,
{
    assert!(sigmas.len() >= 2, "a ladder needs at least one step");
    let r = 0.5f64;
    for i in 0..sigmas.len() - 1 {
        let denoised = denoise(&x, sigmas[i])?;
        if sigmas[i + 1] == 0.0 {
            x = denoised;
        } else {
            let lambda_s = -sigmas[i].ln();
            let lambda_t = -sigmas[i + 1].ln();
            let h = lambda_t - lambda_s;
            let sigma_mid = (-(lambda_s + r * h)).exp();
            // Stage 1: ancestral step toward the midpoint.
            let (sd1, su1) = ancestral_step(sigmas[i], sigma_mid);
            let h1 = -sd1.ln() - lambda_s;
            let mut x2 = ((x.clone() * (-h1).exp())? - (denoised * (-h1).exp_m1())?)?;
            if su1 > 0.0 {
                x2 = (x2 + (fresh_noise()? * su1)?)?;
            }
            let denoised2 = denoise(&x2, sigma_mid)?;
            // Stage 2: ancestral step to the step end; at
            // r = 1/2 the blend factor fac = 1/(2r) is 1,
            // so the combined estimate is denoised2 whole.
            let (sd2, su2) = ancestral_step(sigmas[i], sigmas[i + 1]);
            let h2 = -sd2.ln() - lambda_s;
            x = ((x * (-h2).exp())? - (denoised2 * (-h2).exp_m1())?)?;
            if su2 > 0.0 {
                x = (x + (fresh_noise()? * su2)?)?;
            }
        }
    }
    Ok(x)
}

/// SigmaConvert alpha: (sigma^2 + 1)^(-1/2) — the
/// continuous schedule the oracle's UniPC runs on.
fn unipc_alpha(sigma: f64) -> f64 {
    (sigma * sigma + 1.0).sqrt().recip()
}

/// SigmaConvert marginal std: sigma * alpha(sigma).
fn unipc_std(sigma: f64) -> f64 {
    sigma * unipc_alpha(sigma)
}

/// Solve a small dense linear system (n in 1..=3) by
/// Gaussian elimination with partial pivoting. The UniPC
/// coefficient systems are Vandermonde in the step's rks
/// (distinct lambda spacings plus the node 1), hence
/// nonsingular for a strictly descending ladder.
///
/// # Errors
/// Returns `gen_limit` on a singular system.
fn solve_small(matrix: &[Vec<f64>], rhs: &[f64]) -> Result<Vec<f64>> {
    let n = rhs.len();
    assert!((1..=3).contains(&n), "coefficient systems are at most 3x3");
    assert_eq!(matrix.len(), n, "system must be square");
    let mut a: Vec<Vec<f64>> = matrix.to_vec();
    let mut b: Vec<f64> = rhs.to_vec();
    for col in 0..n {
        let mut pivot = col;
        for row in col + 1..n {
            if a[row][col].abs() > a[pivot][col].abs() {
                pivot = row;
            }
        }
        if a[pivot][col] == 0.0 {
            return Err(GenError::Limit {
                field: "sampler",
                detail: "unipc coefficient system is singular".to_string(),
            });
        }
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in 0..n {
            if row != col {
                let factor = a[row][col] / a[col][col];
                if factor != 0.0 {
                    for k in col..n {
                        a[row][k] -= factor * a[col][k];
                    }
                    b[row] -= factor * b[col];
                }
            }
        }
    }
    Ok((0..n).map(|i| b[i] / a[i][i]).collect())
}

/// One UniPC bh1 predictor-corrector update: from the
/// state at `t_prev_list`'s last entry toward `t`, using
/// the last `order` model values. Returns the new state
/// and the corrector's model value at `t` (None when the
/// corrector did not run). Transcribed from the oracle's
/// `multistep_uni_pc_bh_update` (predict_x0 path, bh1:
/// B_h = hh) as specification; the algebra is the lane's
/// own. All schedule quantities are SigmaConvert's.
#[allow(clippy::too_many_arguments)]
fn unipc_bh_update<F>(
    x: &Tensor,
    model_prev_list: &[Tensor],
    t_prev_list: &[f64],
    t: f64,
    order: usize,
    use_corrector: bool,
    model_fn: &mut F,
) -> Result<(Tensor, Option<Tensor>)>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
{
    assert!(order >= 1 && order <= model_prev_list.len());
    assert_eq!(model_prev_list.len(), t_prev_list.len());
    let base = model_prev_list.len() - order;
    let t_prev_0 = t_prev_list[base + order - 1];
    let lambda_prev_0 = -t_prev_0.ln();
    let lambda_t = -t.ln();
    let model_prev_0 = &model_prev_list[base + order - 1];
    let h = lambda_t - lambda_prev_0;

    // rks and divided differences D1s, oldest first.
    let mut rks: Vec<f64> = Vec::with_capacity(order);
    let mut d1s: Vec<Tensor> = Vec::with_capacity(order - 1);
    for i in 1..order {
        let lambda_prev_i = -t_prev_list[base + order - 1 - i].ln();
        let rk = (lambda_prev_i - lambda_prev_0) / h;
        rks.push(rk);
        d1s.push(((model_prev_list[base + order - 1 - i].clone() - model_prev_0)? / rk)?);
    }
    rks.push(1.0);

    // h*phi_k recursion (predict_x0: hh = -h); bh1: B_h = hh.
    let hh = -h;
    let h_phi_1 = hh.exp_m1();
    let mut h_phi_k = h_phi_1 / hh - 1.0;
    let mut factorial_i = 1.0f64;
    let mut r_matrix: Vec<Vec<f64>> = Vec::with_capacity(order);
    let mut b_vec: Vec<f64> = Vec::with_capacity(order);
    for i in 1..=order {
        r_matrix.push(rks.iter().map(|rk| rk.powi((i - 1) as i32)).collect());
        b_vec.push(h_phi_k * factorial_i / hh);
        factorial_i *= (i + 1) as f64;
        h_phi_k = h_phi_k / hh - 1.0 / factorial_i;
    }

    let alpha_t = unipc_alpha(t);
    let x_base =
        ((x * (unipc_std(t) / unipc_std(t_prev_0)))? - (model_prev_0 * (alpha_t * h_phi_1))?)?;

    // Predictor (only when history exists).
    let mut x_t = x_base.clone();
    if !d1s.is_empty() {
        let rhos_p = if order == 2 {
            vec![0.5]
        } else {
            let sub_matrix: Vec<Vec<f64>> = r_matrix[..order - 1]
                .iter()
                .map(|row| row[..order - 1].to_vec())
                .collect();
            solve_small(&sub_matrix, &b_vec[..order - 1])?
        };
        let mut pred: Option<Tensor> = None;
        for (k, d1) in d1s.iter().enumerate() {
            let term = (d1.clone() * rhos_p[k])?;
            pred = Some(match pred {
                None => term,
                Some(acc) => (acc + term)?,
            });
        }
        if let Some(pred) = pred {
            x_t = (x_base.clone() - (pred * (alpha_t * hh))?)?;
        }
    }

    // Corrector.
    let mut model_t = None;
    if use_corrector {
        let rhos_c = if order == 1 {
            vec![0.5]
        } else {
            solve_small(&r_matrix, &b_vec)?
        };
        let evaluated = model_fn(&x_t, t)?;
        let mut corr: Option<Tensor> = None;
        for (k, d1) in d1s.iter().enumerate() {
            let term = (d1.clone() * rhos_c[k])?;
            corr = Some(match corr {
                None => term,
                Some(acc) => (acc + term)?,
            });
        }
        let d1_t = (evaluated.clone() - model_prev_0)?;
        let combined = match corr {
            Some(c) => (c + (d1_t * rhos_c[order - 1])?)?,
            None => (d1_t * rhos_c[order - 1])?,
        };
        x_t = (x_base - (combined * (alpha_t * hh))?)?;
        model_t = Some(evaluated);
    }
    Ok((x_t, model_t))
}

/// Run UniPC (bh1, multistep) over `sigmas` (descending,
/// terminal zero included), starting from `x` (already
/// noise-scaled) — the oracle's `sample_unipc` at its
/// defaults. The solver runs on the SigmaConvert schedule
/// over the ladder sigmas themselves (the terminal zero
/// replaced by 0.001), its state scaled by alpha(sigma)
/// relative to the caller's; the model function converts
/// state scaling per call and returns the estate x0
/// unscaled (the update algebra absorbs alpha on the state
/// side). Order is min(3, steps - 1); warmup proceeds by
/// lower-order updates and the final steps drop order
/// (lower_order_final), the corrector off at the last
/// step — the oracle's `UniPC.sample` loop.
///
/// # Errors
/// Returns `gen_limit` when the ladder has fewer than two
/// steps (the oracle's order-0 path is a silent no-op;
/// this transcription refuses it instead), the first error
/// the denoiser raises, or a tensor error from the algebra.
pub fn unipc<F>(x: Tensor, sigmas: &[f64], mut denoise: F) -> Result<Tensor>
where
    F: FnMut(&Tensor, f64) -> Result<Tensor>,
{
    assert!(!sigmas.is_empty(), "a ladder is never empty");
    if sigmas.len() < 3 {
        return Err(GenError::Limit {
            field: "sampler",
            detail: "unipc needs at least two steps".to_string(),
        });
    }
    let mut timesteps: Vec<f64> = sigmas.to_vec();
    if timesteps[timesteps.len() - 1] == 0.0 {
        let last = timesteps.len() - 1;
        timesteps[last] = 0.001;
    }
    let steps = timesteps.len() - 1;
    let order = 3usize.min(steps - 1);
    // The model function on the solver's scaled state.
    let mut model_fn = |x_u: &Tensor, sigma: f64| -> Result<Tensor> {
        let x_estate = (x_u * (sigma * sigma + 1.0).sqrt())?;
        denoise(&x_estate, sigma)
    };
    let mut x_u = (x * unipc_alpha(timesteps[0]))?;
    let mut model_prev_list: Vec<Tensor> = vec![model_fn(&x_u, timesteps[0])?];
    let mut t_prev_list: Vec<f64> = vec![timesteps[0]];
    for step_index in 1..steps {
        if step_index < order {
            let t = timesteps[step_index];
            let (next, model_x) = unipc_bh_update(
                &x_u,
                &model_prev_list,
                &t_prev_list,
                t,
                step_index,
                true,
                &mut model_fn,
            )?;
            x_u = next;
            let model_x = match model_x {
                Some(m) => m,
                None => model_fn(&x_u, t)?,
            };
            model_prev_list.push(model_x);
            t_prev_list.push(t);
        } else {
            let extra = if step_index == steps - 1 { 1 } else { 0 };
            for step in step_index..step_index + 1 + extra {
                let t = timesteps[step];
                let step_order = order.min(steps + 1 - step);
                let use_corrector = step != steps;
                let (next, model_x) = unipc_bh_update(
                    &x_u,
                    &model_prev_list,
                    &t_prev_list,
                    t,
                    step_order,
                    use_corrector,
                    &mut model_fn,
                )?;
                x_u = next;
                model_prev_list.remove(0);
                t_prev_list.remove(0);
                t_prev_list.push(t);
                if step < steps {
                    let model_x = match model_x {
                        Some(m) => m,
                        None => model_fn(&x_u, t)?,
                    };
                    model_prev_list.push(model_x);
                }
            }
        }
    }
    Ok((x_u / unipc_alpha(timesteps[timesteps.len() - 1]))?)
}

/// The APG parameters (the oracle node's own defaults and
/// bounds): eta scales the parallel guidance component,
/// norm_threshold caps the guidance vector's L2 norm (0
/// disables the cap), momentum averages guidance across
/// steps (0 disables the average).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApgParams {
    /// Parallel-component scale (oracle default 1.0).
    pub eta: f64,
    /// Guidance norm cap (oracle default 5.0).
    pub norm_threshold: f64,
    /// Running-average momentum (oracle default 0.0).
    pub momentum: f64,
}

impl Default for ApgParams {
    fn default() -> Self {
        Self {
            eta: 1.0,
            norm_threshold: 5.0,
            momentum: 0.0,
        }
    }
}

/// APG's cross-step state: the momentum running average
/// and the previous call's sigma (a sigma increase resets
/// the average — the oracle's per-patch closure rule). One
/// state per sampling run, held by the run's denoise
/// closure.
#[derive(Debug, Default)]
pub struct ApgState {
    running_avg: Option<Tensor>,
    prev_sigma: Option<f64>,
}

/// The L2 norm of a whole tensor as an f64 (per batch item
/// in the oracle; the pipeline applies guidance per item,
/// so the whole tensor is the item).
fn tensor_l2_norm(t: &Tensor) -> Result<f64> {
    let sq = (t.sqr()?.sum_all()?).to_scalar::<f32>()?;
    Ok((sq as f64).sqrt())
}

/// APG's rewritten cond entry: given the step's x0 cond
/// and uncond predictions, return the modified cond the
/// plain CFG combination then consumes — the oracle's
/// pre_cfg rewrite, transcribed: the momentum-averaged,
/// norm-capped guidance g = cond - uncond is decomposed
/// against cond into parallel and orthogonal parts, the
/// modified guidance is orthogonal + eta * parallel, and
/// modified_cond = (uncond + modified_guidance) +
/// (cond - uncond) / cfg_scale. Composed with the plain
/// combination the executed result is cond + cfg_scale *
/// modified_guidance; at eta 1 with no cap and no momentum
/// that is cond + cfg_scale * (cond - uncond), NOT plain
/// CFG — APG's identity is its absence, recorded in the
/// lane record. Callers skip this entirely at
/// cfg_scale == 0 (the rewrite divides by it; at zero the
/// combination is uncond regardless).
///
/// # Errors
/// Returns a tensor error from the algebra.
pub fn apg_modified_cond(
    state: &mut ApgState,
    cond: &Tensor,
    uncond: &Tensor,
    sigma: f64,
    cfg_scale: f64,
    params: ApgParams,
) -> Result<Tensor> {
    if let Some(prev) = state.prev_sigma {
        if sigma > prev {
            state.running_avg = None;
        }
    }
    state.prev_sigma = Some(sigma);
    let mut guidance = (cond.clone() - uncond)?;
    if params.momentum != 0.0 {
        let avg = match state.running_avg.take() {
            None => guidance.clone(),
            Some(prev_avg) => ((prev_avg * params.momentum)? + guidance.clone())?,
        };
        guidance = avg.clone();
        state.running_avg = Some(avg);
    }
    if params.norm_threshold > 0.0 {
        let norm = tensor_l2_norm(&guidance)?;
        if norm > 0.0 {
            let scale = (params.norm_threshold / norm).min(1.0);
            if scale < 1.0 {
                guidance = (guidance * scale)?;
            }
        }
    }
    let cond_norm = tensor_l2_norm(cond)?;
    let modified_guidance = if cond_norm > 0.0 {
        let cond_hat = (cond / cond_norm)?;
        let dot = ((guidance.clone() * cond_hat.clone())?.sum_all()?).to_scalar::<f32>()? as f64;
        let parallel = (cond_hat * dot)?;
        let orthogonal = (guidance - parallel.clone())?;
        (orthogonal + (parallel * params.eta)?)?
    } else {
        guidance
    };
    let rewritten = ((uncond.clone() + modified_guidance)? + ((cond - uncond)? / cfg_scale)?)?;
    Ok(rewritten)
}

/// CFG-rescale's combination: given the step's state `x`
/// and x0 cond/uncond predictions, return the rescaled x0
/// the sampler consumes — the oracle's RescaleCFG
/// cfg_function (EPS branch) transcribed into x0 terms:
/// the predictions are carried into the oracle's
/// v-conversion (xx = x / (sigma^2 + 1);
/// v = (xx - x0) * sqrt(sigma^2 + 1) / sigma), combined at
/// cfg_scale, the combined vector's per-item std matched
/// to the cond vector's (the Bessel correction cancels in
/// the ratio), blended by `multiplier`, and converted
/// back. At multiplier 0 the algebra reduces to plain CFG
/// exactly; the pipeline short-circuits that case to the
/// untouched plain path so the identity is byte-exact.
/// A zero combined std (cond == uncond) returns the plain
/// combination — the ratio is undefined and guidance is
/// the identity there anyway.
///
/// # Errors
/// Returns a tensor error from the algebra.
pub fn cfg_rescale_combine(
    x: &Tensor,
    cond: &Tensor,
    uncond: &Tensor,
    sigma: f64,
    cfg_scale: f64,
    multiplier: f64,
) -> Result<Tensor> {
    let sq = (sigma * sigma + 1.0).sqrt();
    let xx = (x / (sigma * sigma + 1.0))?;
    let cond_v = ((xx.clone() - cond)? * (sq / sigma))?;
    let uncond_v = ((xx.clone() - uncond)? * (sq / sigma))?;
    let x_cfg = (uncond_v.clone() + ((cond_v.clone() - uncond_v)? * cfg_scale)?)?;
    let std_of = |t: &Tensor| -> Result<f64> {
        let mean = t.mean_all()?.to_scalar::<f32>()? as f64;
        let var = ((t - mean)?.sqr()?.mean_all()?).to_scalar::<f32>()? as f64;
        Ok(var.sqrt())
    };
    let ro_pos = std_of(&cond_v)?;
    let ro_cfg = std_of(&x_cfg)?;
    if ro_cfg == 0.0 {
        return Ok((xx - (x_cfg * (sigma / sq))?)?);
    }
    let x_rescaled = (x_cfg.clone() * (ro_pos / ro_cfg))?;
    let x_final = ((x_rescaled * multiplier)? + (x_cfg * (1.0 - multiplier))?)?;
    Ok((xx - (x_final * (sigma / sq))?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use candle::{DType, Device};

    // A constant denoiser makes the trajectory closed-form:
    // with denoised = c everywhere, both the single-step and
    // the multistep recursions telescope to
    // x_final = x_0 - c * (something the ladder fixes); the
    // exact invariant checked here is the terminal-step one:
    // at sigma_next = 0 the update returns denoised itself.
    #[test]
    fn terminal_step_returns_denoised() {
        let dev = Device::Cpu;
        let x = Tensor::new(vec![2.0f32; 4], &dev)
            .unwrap()
            .reshape((1, 4))
            .unwrap();
        let sigmas = vec![14.6146, 7.0, 0.0];
        let out = dpmpp_2m(x, &sigmas, |_x, _s| {
            Ok(Tensor::new(vec![0.5f32; 4], &dev)?.reshape((1, 4))?)
        })
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert!(v.iter().all(|y| (*y - 0.5).abs() < 1e-6), "{v:?}");
        let _ = DType::F32;
    }

    #[test]
    fn constant_denoiser_matches_reference_recurrence() {
        // Reference recurrence evaluated in plain f64 scalar
        // math, mirroring the implementation line for line;
        // guards against transcription slips in tensor ops.
        let dev = Device::Cpu;
        let x0 = 1.25f64;
        let c = 0.3f64;
        let sigmas = vec![14.6146f64, 9.0, 5.0, 2.5, 0.9, 0.0];
        let mut x = x0;
        let mut old: Option<f64> = None;
        let mut prev_t = 0.0;
        for i in 0..sigmas.len() - 1 {
            let t = -sigmas[i].ln();
            let t_next = if sigmas[i + 1] == 0.0 {
                f64::INFINITY
            } else {
                -sigmas[i + 1].ln()
            };
            let h = t_next - t;
            let ratio = if sigmas[i + 1] == 0.0 {
                0.0
            } else {
                sigmas[i + 1] / sigmas[i]
            };
            match (sigmas[i + 1] == 0.0, old) {
                (false, Some(old)) => {
                    let r = (t - prev_t) / h;
                    let d = (1.0 + 1.0 / (2.0 * r)) * c - (1.0 / (2.0 * r)) * old;
                    x = ratio * x - (-h).exp_m1() * d;
                }
                _ => {
                    x = ratio * x - (-h).exp_m1() * c;
                }
            }
            prev_t = t;
            old = Some(c);
        }
        let xt = Tensor::new(vec![x0 as f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let out = dpmpp_2m(xt, &sigmas, |_x, _s| {
            Ok(Tensor::new(vec![c as f32], &dev)?.reshape((1, 1))?)
        })
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - x).abs() < 1e-5, "tensor {v} vs scalar {x}");
    }

    #[test]
    fn ancestral_step_facts() {
        // Terminal: no down, no up.
        assert_eq!(ancestral_step(3.0, 0.0), (0.0, 0.0));
        // Marginal preservation: down^2 + up^2 == to^2.
        for (from, to) in [(14.6146, 9.0), (2.5, 0.9), (0.5, 0.0292)] {
            let (down, up) = ancestral_step(from, to);
            assert!(
                (down * down + up * up - to * to).abs() < 1e-12,
                "{from}->{to}"
            );
            assert!(down > 0.0 && up > 0.0 && up < to);
        }
        // Equal sigmas: no movement at all — the split
        // is (to, 0), the step is a pure re-evaluation.
        let (down, up) = ancestral_step(2.0, 2.0);
        assert!((down - 2.0).abs() < 1e-12 && up.abs() < 1e-12);
    }

    #[test]
    fn euler_terminal_step_returns_denoised() {
        // A single step straight to sigma 0: sigma_down is
        // 0, the state lands on the prediction, and the
        // noise source is never drawn from.
        let dev = Device::Cpu;
        let x = Tensor::new(vec![2.0f32; 4], &dev)
            .unwrap()
            .reshape((1, 4))
            .unwrap();
        let sigmas = vec![7.0, 0.0];
        let out = euler_ancestral(
            x,
            &sigmas,
            |_x, _s| Ok(Tensor::new(vec![0.5f32; 4], &dev)?.reshape((1, 4))?),
            || panic!("no noise may be drawn on the terminal step"),
        )
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert!(v.iter().all(|y| (*y - 0.5).abs() < 1e-6), "{v:?}");
    }

    #[test]
    fn sde_terminal_step_returns_denoised() {
        // One step straight to sigma 0: the state lands
        // on the prediction and the noise source is never
        // drawn from (the oracle's explicit branch).
        let dev = Device::Cpu;
        let x = Tensor::new(vec![2.0f32; 4], &dev)
            .unwrap()
            .reshape((1, 4))
            .unwrap();
        let sigmas = vec![7.0, 0.0];
        let out = dpmpp_2m_sde(
            x,
            &sigmas,
            |_x, _s| Ok(Tensor::new(vec![0.5f32; 4], &dev)?.reshape((1, 4))?),
            || panic!("no noise may be drawn on the terminal step"),
        )
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert!(v.iter().all(|y| (*y - 0.5).abs() < 1e-6), "{v:?}");
    }

    #[test]
    fn sde_matches_scalar_recurrence() {
        // Scalar reference of the SDE recurrence with a
        // step-varying denoiser (so the midpoint
        // correction term is exercised) and a constant
        // noise source; guards the tensor algebra line
        // by line, as with the other samplers.
        let dev = Device::Cpu;
        let (x0, c, d, n) = (1.25f64, 0.3f64, 0.11f64, 0.7f64);
        let sigmas = vec![14.6146f64, 9.0, 5.0, 2.5, 0.9, 0.0];
        let mut x = x0;
        let mut old: Option<f64> = None;
        let mut h_last = 0.0f64;
        for i in 0..sigmas.len() - 1 {
            let denoised = c + i as f64 * d;
            if sigmas[i + 1] == 0.0 {
                x = denoised;
            } else {
                let h = (-sigmas[i + 1].ln()) - (-sigmas[i].ln());
                let h_eta = h * 2.0;
                let alpha_t = sigmas[i + 1] * (-sigmas[i + 1].ln()).exp();
                let phi = -(-h_eta).exp_m1();
                x = (sigmas[i + 1] / sigmas[i]) * (-h).exp() * x + alpha_t * phi * denoised;
                if let Some(old) = old {
                    let r = h_last / h;
                    x += 0.5 * alpha_t * phi / r * (denoised - old);
                }
                x += n * sigmas[i + 1] * (-(-2.0 * h).exp_m1()).sqrt();
                h_last = h;
            }
            old = Some(denoised);
        }
        let xt = Tensor::new(vec![x0 as f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let calls = std::cell::Cell::new(0usize);
        let out = dpmpp_2m_sde(
            xt,
            &sigmas,
            |_x, _s| {
                let k = calls.get();
                calls.set(k + 1);
                Ok(Tensor::new(vec![(c + k as f64 * d) as f32], &dev)?.reshape((1, 1))?)
            },
            || Ok(Tensor::new(vec![n as f32], &dev)?.reshape((1, 1))?),
        )
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - x).abs() < 1e-5, "tensor {v} vs scalar {x}");
    }

    #[test]
    fn euler_matches_scalar_recurrence() {
        // Scalar reference of the same recurrence with a
        // constant denoiser and a constant noise source;
        // guards the tensor algebra line by line.
        let dev = Device::Cpu;
        let (x0, c, n) = (1.25f64, 0.3f64, 0.7f64);
        let sigmas = vec![14.6146f64, 9.0, 5.0, 2.5, 0.9, 0.0];
        let mut x = x0;
        for i in 0..sigmas.len() - 1 {
            let (down, up) = ancestral_step(sigmas[i], sigmas[i + 1]);
            if down == 0.0 {
                x = c;
            } else {
                let d = (x - c) / sigmas[i];
                x += d * (down - sigmas[i]);
                if up > 0.0 {
                    x += n * up;
                }
            }
        }
        let xt = Tensor::new(vec![x0 as f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let out = euler_ancestral(
            xt,
            &sigmas,
            |_x, _s| Ok(Tensor::new(vec![c as f32], &dev)?.reshape((1, 1))?),
            || Ok(Tensor::new(vec![n as f32], &dev)?.reshape((1, 1))?),
        )
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - x).abs() < 1e-5, "tensor {v} vs scalar {x}");
    }

    #[test]
    fn sampler_names_round_trip() {
        for kind in [
            SamplerKind::Dpmpp2m,
            SamplerKind::Euler,
            SamplerKind::EulerAncestral,
            SamplerKind::DpmppSde,
            SamplerKind::Dpmpp2mSde,
            SamplerKind::Unipc,
        ] {
            assert_eq!(SamplerKind::parse(kind.name()).unwrap(), kind);
        }
        assert!(SamplerKind::parse("heun").is_err());
    }

    #[test]
    fn euler_constant_denoiser_toy_trajectory() {
        // Hand-computed (lane record, Phase 1): constant
        // denoiser c = 0.5 on the ladder [4, 2, 1, 0] from
        // x0 = 3 gives d = 0.625 at every step and the
        // trajectory 3 -> 1.75 -> 1.125 -> 0.5, the
        // terminal landing exactly on c.
        let dev = Device::Cpu;
        let seen = std::cell::RefCell::new(Vec::new());
        let x = Tensor::new(vec![3.0f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let sigmas = vec![4.0, 2.0, 1.0, 0.0];
        let out = euler(x, &sigmas, |x_in, _s| {
            seen.borrow_mut()
                .push(x_in.flatten_all()?.to_vec1::<f32>()?[0] as f64);
            Ok(Tensor::new(vec![0.5f32], &dev)?.reshape((1, 1))?)
        })
        .unwrap();
        let states = seen.borrow();
        assert_eq!(states.len(), 3);
        for (got, want) in states.iter().zip([3.0, 1.75, 1.125]) {
            assert!((got - want).abs() < 1e-6, "state {got} vs {want}");
        }
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - 0.5).abs() < 1e-6, "final {v}");
    }

    #[test]
    fn dpmpp_sde_constant_toy_trajectory() {
        // Hand-computed (lane record, Phase 1): constant
        // denoiser c = 0.4, constant noise n = 0.7, ladder
        // [4, 1, 0] from x0 = 2. The midpoint split (4->2)
        // has sd = 1, su = sqrt(3); the step-end split
        // (4->1) has sd = 0.25, su = sqrt(15)/4. After the
        // one non-terminal step x = 1.1777720856; the
        // terminal step lands on c and draws no noise, so
        // exactly two noise draws happen in the whole run.
        let dev = Device::Cpu;
        let draws = std::cell::Cell::new(0usize);
        let seen = std::cell::RefCell::new(Vec::new());
        let x = Tensor::new(vec![2.0f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let sigmas = vec![4.0, 1.0, 0.0];
        let out = dpmpp_sde(
            x,
            &sigmas,
            |x_in, _s| {
                seen.borrow_mut()
                    .push(x_in.flatten_all()?.to_vec1::<f32>()?[0] as f64);
                Ok(Tensor::new(vec![0.4f32], &dev)?.reshape((1, 1))?)
            },
            || {
                draws.set(draws.get() + 1);
                Ok(Tensor::new(vec![0.7f32], &dev)?.reshape((1, 1))?)
            },
        )
        .unwrap();
        assert_eq!(draws.get(), 2, "one draw per SDE stage");
        let states = seen.borrow();
        // Denoiser calls: at sigma 4 (state 2), at the
        // midpoint sigma 2 (state x2 = 2.0124355657), at
        // sigma 1 (state 1.1777720856).
        assert_eq!(states.len(), 3);
        for (got, want) in states.iter().zip([2.0, 2.0124355657, 1.1777720856]) {
            assert!((got - want).abs() < 1e-5, "state {got} vs {want}");
        }
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - 0.4).abs() < 1e-6, "final {v}");
    }

    #[test]
    fn unipc_constant_denoiser_toy_trajectory() {
        // Hand-computed by an independent scalar evaluation
        // of the bh1 update (lane record, Phase 1):
        // constant denoiser c = 0.5, ladder [4, 2, 1, 0]
        // (timesteps [4, 2, 1, 0.001], order 2), estate
        // x0 = 3: the trajectory is 3 -> 1.6269784336 ->
        // 1.1067971811 -> 0.5006250000, the residue over c
        // being the 0.001 terminal's.
        let dev = Device::Cpu;
        let seen = std::cell::RefCell::new(Vec::new());
        let x = Tensor::new(vec![3.0f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let sigmas = vec![4.0, 2.0, 1.0, 0.0];
        let out = unipc(x, &sigmas, |x_in, _s| {
            seen.borrow_mut()
                .push(x_in.flatten_all()?.to_vec1::<f32>()?[0] as f64);
            Ok(Tensor::new(vec![0.5f32], &dev)?.reshape((1, 1))?)
        })
        .unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap()[0] as f64;
        assert!((v - 0.500625).abs() < 1e-4, "final {v} vs 0.500625");
        // The denoiser sees estate-scaled states; only the
        // count is pinned here: initial evaluation + the
        // warmup update's corrector + the step-2 update's
        // corrector = 3 (the final step's corrector is
        // off, and no fallback evaluations occur).
        assert_eq!(seen.borrow().len(), 3);
    }

    #[test]
    fn unipc_refuses_one_step_ladders() {
        let dev = Device::Cpu;
        let x = Tensor::new(vec![1.0f32], &dev)
            .unwrap()
            .reshape((1, 1))
            .unwrap();
        let sigmas = vec![4.0, 0.0];
        let err = unipc(x, &sigmas, |_x, _s| {
            Ok(Tensor::new(vec![0.5f32], &dev)?.reshape((1, 1))?)
        })
        .unwrap_err();
        assert_eq!(err.code(), "gen_limit");
    }

    #[test]
    fn cfg_rescale_toy_case() {
        // Hand-computed (lane record, Phase 1): sigma = 2,
        // x = [4, 0], eps_cond = [1, 3], eps_uncond = [0, 1]
        // (so x0_cond = [2, -6], x0_uncond = [4, -2]),
        // cfg 3: plain CFG gives [-2, -14]; the rescale at
        // multiplier 0.7 gives exactly [-1.3, -10.5] (the
        // std ratio is 9/14), and multiplier 0 reduces to
        // plain CFG (checked against the closed form here;
        // the pipeline's byte-exact identity rides on its
        // short-circuit).
        let dev = Device::Cpu;
        let x = Tensor::new(vec![4.0f32, 0.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let cond = Tensor::new(vec![2.0f32, -6.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let uncond = Tensor::new(vec![4.0f32, -2.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let out = cfg_rescale_combine(&x, &cond, &uncond, 2.0, 3.0, 0.7).unwrap();
        let v = out.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert!((v[0] - -1.3).abs() < 1e-4, "{v:?}");
        assert!((v[1] - -10.5).abs() < 1e-4, "{v:?}");
        let out0 = cfg_rescale_combine(&x, &cond, &uncond, 2.0, 3.0, 0.0).unwrap();
        let v0 = out0.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert!((v0[0] - -2.0).abs() < 1e-4, "{v0:?}");
        assert!((v0[1] - -14.0).abs() < 1e-4, "{v0:?}");
    }

    #[test]
    fn apg_toy_cases() {
        // Hand-computed (lane record, Phase 1): cond =
        // [3, 4], uncond = [1, 1], cfg 2, eta 0.5, no cap,
        // no momentum: the rewritten cond composed with
        // plain CFG (uncond + 2*(rewritten - uncond)) is
        // [4.84, 7.12]. With norm_threshold 2 the composed
        // result is [4.0206483611, 5.7306646122].
        let dev = Device::Cpu;
        let cond = Tensor::new(vec![3.0f32, 4.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let uncond = Tensor::new(vec![1.0f32, 1.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let compose = |rewritten: &Tensor| -> Vec<f32> {
            (uncond.clone() + ((rewritten - uncond.clone()).unwrap() * 2.0).unwrap())
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<f32>()
                .unwrap()
        };
        let mut state = ApgState::default();
        let params = ApgParams {
            eta: 0.5,
            norm_threshold: 0.0,
            momentum: 0.0,
        };
        let rewritten = apg_modified_cond(&mut state, &cond, &uncond, 2.0, 2.0, params).unwrap();
        let v = compose(&rewritten);
        assert!((v[0] - 4.84).abs() < 1e-4, "{v:?}");
        assert!((v[1] - 7.12).abs() < 1e-4, "{v:?}");
        let mut state2 = ApgState::default();
        let params2 = ApgParams {
            norm_threshold: 2.0,
            ..params
        };
        let rewritten2 = apg_modified_cond(&mut state2, &cond, &uncond, 2.0, 2.0, params2).unwrap();
        let v2 = compose(&rewritten2);
        assert!((v2[0] - 4.0206484).abs() < 1e-4, "{v2:?}");
        assert!((v2[1] - 5.7306646).abs() < 1e-4, "{v2:?}");
    }

    #[test]
    fn apg_momentum_averages_and_resets_on_sigma_increase() {
        // With momentum -0.5 the second call's guidance is
        // -0.5 * g1 + g2; a later sigma increase wipes the
        // average, so the third call sees its own guidance
        // alone. eta 1, no cap: the composed result is
        // cond + cfg * guidance.
        let dev = Device::Cpu;
        let cond = Tensor::new(vec![3.0f32, 4.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let uncond = Tensor::new(vec![1.0f32, 1.0], &dev)
            .unwrap()
            .reshape((1, 2))
            .unwrap();
        let params = ApgParams {
            eta: 1.0,
            norm_threshold: 0.0,
            momentum: -0.5,
        };
        let mut state = ApgState::default();
        let composed = |state: &mut ApgState, sigma: f64| -> Vec<f32> {
            let rewritten = apg_modified_cond(state, &cond, &uncond, sigma, 2.0, params).unwrap();
            (uncond.clone() + ((rewritten - uncond.clone()).unwrap() * 2.0).unwrap())
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<f32>()
                .unwrap()
        };
        // g = [2, 3]; first call: average = g.
        let v1 = composed(&mut state, 4.0);
        assert!(
            (v1[0] - 7.0).abs() < 1e-4 && (v1[1] - 10.0).abs() < 1e-4,
            "{v1:?}"
        );
        // Second call: average = -0.5*[2,3] + [2,3] = [1, 1.5].
        let v2 = composed(&mut state, 2.0);
        assert!(
            (v2[0] - 5.0).abs() < 1e-4 && (v2[1] - 7.0).abs() < 1e-4,
            "{v2:?}"
        );
        // Sigma increases (new run): average resets to g.
        let v3 = composed(&mut state, 9.0);
        assert!(
            (v3[0] - 7.0).abs() < 1e-4 && (v3[1] - 10.0).abs() < 1e-4,
            "{v3:?}"
        );
    }
}
