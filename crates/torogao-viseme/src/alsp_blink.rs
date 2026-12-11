//! The synthetic blink overlay, re-authored from the
//! add-on's settled Python specification (`blink.py`,
//! Audio Lip Sync Pro 0.1.3, MIT © 2024 Nick Fisher).
//!
//! The predictor's eye channels are structurally zero
//! — the model articulates mouth, brow, cheek, nose and
//! tongue only — so the add-on synthesises blinks: a
//! log-normal cadence (median `mean_interval_s`) whose
//! targets snap to peaks in the audio's 500–4000 Hz
//! band energy, each blink a raised-cosine envelope
//! (fast close, slower open) max-composited onto both
//! EyeBlink channels.
//!
//! Provenance discipline: the trial edition gates this
//! overlay behind the native binary's edition check, so
//! its behaviour is **not observable from the oracle**.
//! This module is spec-derived, not oracle-verified,
//! and is marked so wherever the conversion reports it.
//! One honest divergence from the reference: numpy's
//! exact PCG64 stream (SeedSequence expansion plus the
//! ziggurat log-normal) is not bit-replicated. The
//! estate implements the same algorithm — same cadence
//! law, same snap and refractory rules, same envelope
//! construction, same jitter draw order — with its own
//! deterministic PCG64 and a Box–Muller normal, so the
//! overlay is distribution-identical and twin-run
//! byte-identical, but not stream-identical to numpy's.
//! Everywhere the reference rounds, this module rounds
//! half-even, as Python's `round` does.

use crate::error::{VisemeError, VisemeResult};

/// The STFT frame length in samples, of record.
pub const BLINK_FRAME_SAMPLES: usize = 400;
/// The STFT hop in samples, of record.
pub const BLINK_HOP_SAMPLES: usize = 160;
/// The envelope threshold a local maximum must exceed
/// to be a snap candidate, of record.
pub const BLINK_PEAK_THRESHOLD: f64 = 0.25;
/// How far either side of a cadence target a blink may
/// snap to a candidate peak, in seconds, of record.
pub const BLINK_SNAP_WINDOW_S: f64 = 0.4;

/// Blink parameters, mirroring the reference
/// `BlinkParams`. The defaults are the reference
/// defaults. In the add-on, the operator's scene
/// properties override all but `close_frac` and
/// `jitter`, which always take these defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlinkParams {
    /// Band-pass low edge, Hz.
    pub band_lo_hz: u32,
    /// Band-pass high edge, Hz.
    pub band_hi_hz: u32,
    /// Median seconds between blinks (log-normal).
    pub mean_interval_s: f64,
    /// Log-normal sigma.
    pub spread: f64,
    /// Total blink duration, seconds.
    pub duration_s: f64,
    /// Fraction of the blink spent closing.
    pub close_frac: f64,
    /// Blink value at full closure.
    pub peak_value: f64,
    /// Relative jitter applied to duration, close and
    /// peak.
    pub jitter: f64,
    /// Cadence seed.
    pub seed: i64,
}

impl Default for BlinkParams {
    fn default() -> Self {
        BlinkParams {
            band_lo_hz: 500,
            band_hi_hz: 4000,
            mean_interval_s: 4.0,
            spread: 0.5,
            duration_s: 0.200,
            close_frac: 0.4,
            peak_value: 1.0,
            jitter: 0.10,
            seed: 0,
        }
    }
}

impl BlinkParams {
    /// Validates the parameters the cadence and envelope
    /// laws divide or exponentiate by.
    pub fn validate(&self) -> VisemeResult<()> {
        let bad = |message: &str| VisemeError::new("TA-BLINK-INVALID", message.to_string());
        if self.band_hi_hz <= self.band_lo_hz {
            return Err(bad("blink band edges must satisfy lo < hi"));
        }
        if !self.mean_interval_s.is_finite() || self.mean_interval_s <= 0.0 {
            return Err(bad("blink mean interval must be finite and positive"));
        }
        if !self.spread.is_finite() || self.spread < 0.0 {
            return Err(bad("blink spread must be finite and non-negative"));
        }
        if !self.duration_s.is_finite() || self.duration_s <= 0.0 {
            return Err(bad("blink duration must be finite and positive"));
        }
        if !self.close_frac.is_finite() || !(0.0..=1.0).contains(&self.close_frac) {
            return Err(bad("blink close fraction must lie in [0, 1]"));
        }
        if !self.peak_value.is_finite() || !(0.0..=1.0).contains(&self.peak_value) {
            return Err(bad("blink peak value must lie in [0, 1]"));
        }
        if !self.jitter.is_finite() || !(0.0..1.0).contains(&self.jitter) {
            return Err(bad("blink jitter must lie in [0, 1)"));
        }
        Ok(())
    }
}

/// Rounds half to even, as Python's `round` does.
pub(crate) fn round_half_even(x: f64) -> f64 {
    x.round_ties_even()
}

/// A deterministic PCG64 (XSL RR 128/64) with a
/// Box–Muller normal. Estate construction: the seed is
/// expanded by SplitMix64, not by numpy's SeedSequence
/// — see the module docs for the stated divergence.
pub(crate) struct Pcg64 {
    state: u128,
    inc: u128,
    spare: Option<f64>,
}

const PCG_MULT: u128 = 0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645;

impl Pcg64 {
    pub(crate) fn new(seed: i64) -> Pcg64 {
        let mut z = (seed as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut splitmix = move || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        };
        let state = ((splitmix() as u128) << 64) | splitmix() as u128;
        let inc = (((splitmix() as u128) << 64) | splitmix() as u128) | 1;
        Pcg64 {
            state,
            inc,
            spare: None,
        }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        let old = self.state;
        self.state = old.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
        let xored = ((old >> 64) ^ old) as u64;
        let rot = (old >> 122) as u32;
        xored.rotate_right(rot)
    }

    /// Uniform on [0, 1), 53-bit — the construction
    /// numpy's own double generation uses.
    pub(crate) fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    pub(crate) fn uniform_range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.uniform()
    }

    /// Standard normal by Box–Muller, with the pair's
    /// second value cached — deterministic by
    /// construction.
    pub(crate) fn normal(&mut self) -> f64 {
        if let Some(value) = self.spare.take() {
            return value;
        }
        let u1 = 1.0 - self.uniform();
        let u2 = self.uniform();
        let radius = (-2.0 * u1.ln()).sqrt();
        let theta = 2.0 * std::f64::consts::PI * u2;
        self.spare = Some(radius * theta.sin());
        radius * theta.cos()
    }

    pub(crate) fn lognormal(&mut self, mu: f64, sigma: f64) -> f64 {
        (mu + sigma * self.normal()).exp()
    }
}

/// The smoothed, normalised band-energy envelope of the
/// audio, with the hop duration in seconds. Mirrors the
/// reference `_band_energy_envelope`: Hann-windowed
/// STFT power summed over the band bins, a 3-hop
/// moving-average smoothing, then min-max
/// normalisation (a flat envelope normalises to zeros).
/// Audio shorter than one frame yields an empty
/// envelope.
pub fn band_energy_envelope(
    audio: &[f64],
    sample_rate: u32,
    params: &BlinkParams,
) -> (Vec<f64>, f64) {
    let hop_s = BLINK_HOP_SAMPLES as f64 / sample_rate as f64;
    if audio.len() < BLINK_FRAME_SAMPLES {
        return (Vec::new(), hop_s);
    }
    let frame = BLINK_FRAME_SAMPLES;
    let nyquist = frame / 2;
    let bin = |hz: u32| -> usize {
        let raw = round_half_even(hz as f64 * frame as f64 / sample_rate as f64);
        (raw as i64).clamp(0, nyquist as i64) as usize
    };
    let (k_lo, k_hi) = (bin(params.band_lo_hz), bin(params.band_hi_hz));
    // Hann window (numpy.hanning: denominator M - 1).
    let window: Vec<f64> = (0..frame)
        .map(|n| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (frame - 1) as f64).cos())
        .collect();
    // Twiddle tables for the band bins only.
    let bins = k_hi.saturating_sub(k_lo);
    let mut cos_t: Vec<Vec<f64>> = Vec::with_capacity(bins);
    let mut sin_t: Vec<Vec<f64>> = Vec::with_capacity(bins);
    for k in k_lo..k_hi {
        let mut crow = Vec::with_capacity(frame);
        let mut srow = Vec::with_capacity(frame);
        for n in 0..frame {
            let angle = -2.0 * std::f64::consts::PI * (k * n) as f64 / frame as f64;
            crow.push(angle.cos());
            srow.push(angle.sin());
        }
        cos_t.push(crow);
        sin_t.push(srow);
    }
    let num_frames = 1 + (audio.len() - frame) / BLINK_HOP_SAMPLES;
    let mut energy: Vec<f64> = Vec::with_capacity(num_frames);
    for i in 0..num_frames {
        let start = i * BLINK_HOP_SAMPLES;
        let mut sum = 0.0;
        for b in 0..bins {
            let mut re = 0.0;
            let mut im = 0.0;
            for n in 0..frame {
                let x = audio[start + n] * window[n];
                re += x * cos_t[b][n];
                im += x * sin_t[b][n];
            }
            sum += re * re + im * im;
        }
        energy.push(sum);
    }
    // 3-hop moving average, zero-padded edges
    // (np.convolve 'same' with a symmetric kernel).
    let mut smoothed = vec![0.0; num_frames];
    for (i, slot) in smoothed.iter_mut().enumerate() {
        let mut acc = energy[i];
        if i > 0 {
            acc += energy[i - 1];
        }
        if i + 1 < num_frames {
            acc += energy[i + 1];
        }
        *slot = acc / 3.0;
    }
    let min = smoothed.iter().copied().fold(f64::INFINITY, f64::min);
    let max = smoothed.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if max - min < 1e-12 {
        return (vec![0.0; num_frames], hop_s);
    }
    let span = max - min;
    (smoothed.iter().map(|v| (v - min) / span).collect(), hop_s)
}

/// Candidate snap peaks: local maxima of the envelope
/// above the threshold, as (time_seconds, energy). The
/// reference keeps a frame whose energy is >= both
/// neighbours' — plateau frames each qualify, exactly
/// as there.
pub fn candidate_peaks(envelope: &[f64], hop_s: f64) -> Vec<(f64, f64)> {
    let mut peaks = Vec::new();
    if envelope.len() < 3 {
        return peaks;
    }
    for i in 1..envelope.len() - 1 {
        let e = envelope[i];
        if e > BLINK_PEAK_THRESHOLD && e >= envelope[i - 1] && e >= envelope[i + 1] {
            peaks.push((i as f64 * hop_s, e));
        }
    }
    peaks
}

/// Detects blink times from 16 kHz mono audio: the
/// log-normal renewal cadence snapped to candidate
/// peaks, mirroring the reference `detect_blink_times`.
pub fn detect_blink_times(audio: &[f64], sample_rate: u32, params: &BlinkParams) -> Vec<f64> {
    if audio.len() < BLINK_FRAME_SAMPLES {
        return Vec::new();
    }
    let duration = audio.len() as f64 / sample_rate as f64;
    let (envelope, hop_s) = band_energy_envelope(audio, sample_rate, params);
    let peaks = candidate_peaks(&envelope, hop_s);
    let mut rng = Pcg64::new(params.seed);
    let mu = params.mean_interval_s.ln();
    let refractory = 0.15f64.max(params.duration_s);
    let mut times: Vec<f64> = Vec::new();
    let mut t_last = -refractory;
    let mut target = rng.lognormal(mu, params.spread);
    while target < duration {
        let earliest = t_last + refractory;
        let lo = earliest.max(target - BLINK_SNAP_WINDOW_S);
        let hi = target + BLINK_SNAP_WINDOW_S;
        let mut best: Option<(f64, f64)> = None;
        for &(t, e) in &peaks {
            if t >= lo && t <= hi && best.is_none_or(|(_, be)| e > be) {
                best = Some((t, e));
            }
        }
        let blink_t = match best {
            Some((t, _)) => t,
            None => target.max(earliest),
        };
        times.push(blink_t);
        t_last = blink_t;
        target = t_last + rng.lognormal(mu, params.spread);
    }
    times
}

/// Renders the blink envelope over `num_frames` frames
/// at `fps`: one raised-cosine blink per peak time,
/// max-composited. Mirrors the reference
/// `generate_blink_curves` for one eye — the reference
/// writes the identical curve to both eyes, and so
/// does the converter. The jitter stream is a fresh
/// generator on `params.seed`, as in the reference.
pub fn generate_blink_curves(
    peak_times: &[f64],
    num_frames: usize,
    fps: f64,
    params: &BlinkParams,
) -> Vec<f64> {
    let mut env = vec![0.0f64; num_frames];
    let half_base = round_half_even(params.duration_s / 2.0 * fps) as i64;
    if half_base <= 0 {
        return env;
    }
    let close_frames =
        ((round_half_even(half_base as f64 * 2.0 * params.close_frac) as i64).max(1)) as f64;
    let mut rng = Pcg64::new(params.seed);
    for &t in peak_times {
        let center = round_half_even(t * fps) as i64;
        if center < 0 || center as usize >= num_frames {
            continue;
        }
        let center = center as usize;
        let half = ((round_half_even(
            half_base as f64 * (1.0 + rng.uniform_range(-params.jitter, params.jitter)),
        ) as i64)
            .max(1)) as f64;
        let close_n = ((round_half_even(
            close_frames * (1.0 + rng.uniform_range(-params.jitter, params.jitter)),
        ) as i64)
            .max(1)) as f64;
        let twice_half_minus_close = half * 2.0 - close_n;
        let open_n = if twice_half_minus_close > 0.0 {
            twice_half_minus_close
        } else {
            half
        };
        let peak =
            (params.peak_value * rng.uniform_range(1.0 - params.jitter, 1.0)).clamp(0.0, 1.0);
        // Closing ramp: raised cosine up to the peak.
        let c_start = (center as f64 - close_n).max(0.0) as usize;
        let c_len = center - c_start;
        if c_len > 0 {
            for j in 0..c_len {
                let x = j as f64 / c_len as f64;
                let v = 0.5 * (1.0 - (std::f64::consts::PI * x).cos()) * peak;
                let slot = &mut env[c_start + j];
                if v > *slot {
                    *slot = v;
                }
            }
        }
        if peak > env[center] {
            env[center] = peak;
        }
        // Opening ramp: raised cosine down from the peak.
        let o_end = ((center as f64 + open_n + 1.0).min(num_frames as f64)) as usize;
        let o_len = o_end.saturating_sub(center + 1);
        if o_len > 0 {
            for j in 0..o_len {
                let x = j as f64 / o_len as f64;
                let v = 0.5 * (1.0 + (std::f64::consts::PI * x).cos()) * peak;
                let slot = &mut env[center + 1 + j];
                if v > *slot {
                    *slot = v;
                }
            }
        }
    }
    env
}

#[cfg(test)]
mod tests {
    use super::{BlinkParams, Pcg64, band_energy_envelope, candidate_peaks, generate_blink_curves};

    #[test]
    fn pcg_is_deterministic_per_seed() {
        let mut a = Pcg64::new(7);
        let mut b = Pcg64::new(7);
        let mut c = Pcg64::new(8);
        let seq_a: Vec<u64> = (0..8).map(|_| a.next_u64()).collect();
        let seq_b: Vec<u64> = (0..8).map(|_| b.next_u64()).collect();
        let seq_c: Vec<u64> = (0..8).map(|_| c.next_u64()).collect();
        assert_eq!(seq_a, seq_b);
        assert_ne!(seq_a, seq_c);
    }

    #[test]
    fn uniform_stays_in_unit_interval() {
        let mut rng = Pcg64::new(0);
        for _ in 0..10_000 {
            let v = rng.uniform();
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn silence_envelope_is_all_zeros() {
        let audio = vec![0.0; 16_000];
        let (env, hop) = band_energy_envelope(&audio, 16_000, &BlinkParams::default());
        assert!((hop - 0.01).abs() < 1e-12);
        assert!(env.iter().all(|v| *v == 0.0));
        assert!(candidate_peaks(&env, hop).is_empty());
    }

    #[test]
    fn single_blink_curve_shape() {
        let params = BlinkParams::default();
        let env = generate_blink_curves(&[1.0], 180, 60.0, &params);
        let (peak_at, peak) =
            env.iter().enumerate().fold(
                (0usize, 0.0f64),
                |(bi, bv), (i, v)| {
                    if *v > bv { (i, *v) } else { (bi, bv) }
                },
            );
        assert_eq!(peak_at, 60);
        assert!((0.9..=1.0).contains(&peak));
        // The close side (frames 55..60) is shorter than
        // the open side: value at center-5 is still low
        // while center+5 is already well down the ramp.
        assert!(env[59] > 0.5);
        assert_eq!(env[0], 0.0);
    }

    #[test]
    fn curves_are_twin_run_identical() {
        let params = BlinkParams::default();
        let a = generate_blink_curves(&[0.5, 1.7], 180, 60.0, &params);
        let b = generate_blink_curves(&[0.5, 1.7], 180, 60.0, &params);
        assert_eq!(a, b);
    }
}
