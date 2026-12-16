//! Corpus gate for rung R1 (secondary-motion layer).
//!
//! Runs the crate's `osc1d` solver over the fluidity lane's
//! extracted JinkakuHaisetsu clip store (500 clips, 69 eligible:
//! torso driver + at least one moving hair channel), staged into
//! a compact binary by the lane's `dump_gate_input.py` (which
//! reuses the design prototype's own clip loading — the series
//! here are the prototype's series, not a re-extraction).
//!
//! The measurement ports (Q-SECO envelope form, Q-JERK) replicate
//! the fluidity lane's definitions as the design prototype
//! implemented them (`secondary_prototype.py`), so the numbers
//! compare against the prototype's `results.json` of record:
//!
//! - baseline hair lag median +0.067 s; layered (f=2 Hz, ζ=0.1)
//!   +0.117 s — the layered lag must land in the same class and
//!   above baseline;
//! - hair jerk median 20,207 → 2,264 (ratio ≈ 0.11) — the layered
//!   median must fall below 0.35× baseline without being erased;
//! - determinism: the layered pass over the first eligible clip,
//!   run twice, byte-identical (SHA-256 compared).
//!
//! Usage: secondary_corpus_gate <gate_input.bin>
//! Exit code 0 iff every gate assertion holds; a JSON summary is
//! printed either way.

use std::io::Read;

use motion_scene_core::secondary_solve::{Osc1dParams, Osc1dState, osc1d_track};
use sha2::{Digest, Sha256};

struct Clip {
    name: String,
    fs: f64,
    driver: Vec<Vec<f64>>,
    hair: Vec<Vec<f64>>,
}

struct Reader {
    buf: Vec<u8>,
    pos: usize,
}

impl Reader {
    fn u32(&mut self) -> u32 {
        let b = &self.buf[self.pos..self.pos + 4];
        self.pos += 4;
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
    fn f64(&mut self) -> f64 {
        let b = &self.buf[self.pos..self.pos + 8];
        self.pos += 8;
        f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }
    fn series(&mut self) -> Vec<Vec<f64>> {
        let n = self.u32() as usize;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let len = self.u32() as usize;
            let mut s = Vec::with_capacity(len);
            for _ in 0..len {
                s.push(self.f64());
            }
            out.push(s);
        }
        out
    }
}

fn load(path: &str) -> Vec<Clip> {
    let mut raw = Vec::new();
    std::fs::File::open(path)
        .expect("gate input opens")
        .read_to_end(&mut raw)
        .expect("gate input reads");
    assert_eq!(&raw[..8], b"SMGATE01", "bad gate input magic");
    let mut r = Reader { buf: raw, pos: 8 };
    let n = r.u32() as usize;
    let mut clips = Vec::with_capacity(n);
    for _ in 0..n {
        let name_len = r.u32() as usize;
        let name = String::from_utf8(r.buf[r.pos..r.pos + name_len].to_vec()).expect("clip name");
        r.pos += name_len;
        let fs = r.f64();
        let driver = r.series();
        let hair = r.series();
        clips.push(Clip {
            name,
            fs,
            driver,
            hair,
        });
    }
    clips
}

/// np.gradient with unit spacing scaled by 1/h (edge_order=1).
fn gradient(x: &[f64], h: f64) -> Vec<f64> {
    let n = x.len();
    let mut out = vec![0.0; n];
    if n < 2 {
        return out;
    }
    out[0] = (x[1] - x[0]) / h;
    out[n - 1] = (x[n - 1] - x[n - 2]) / h;
    for i in 1..n - 1 {
        out[i] = (x[i + 1] - x[i - 1]) / (2.0 * h);
    }
    out
}

fn ptp(x: &[f64]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in x {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    hi - lo
}

fn q_jerk(x: &[f64], fs: f64) -> Option<f64> {
    if ptp(x) <= 0.0 || x.len() < 8 {
        return None;
    }
    let h = 1.0 / fs;
    let v = gradient(x, h);
    let a = gradient(&v, h);
    let j = gradient(&a, h);
    let t = (x.len() - 1) as f64 / fs;
    let amp = ptp(x);
    let mean_j2 = j.iter().map(|v| v * v).sum::<f64>() / j.len() as f64;
    Some((t.powi(5) / (amp * amp) * mean_j2).sqrt())
}

fn envelope(series_list: &[Vec<f64>], fs: f64) -> Vec<f64> {
    let n = series_list[0].len();
    let mut acc = vec![0.0; n];
    for s in series_list {
        let v = gradient(s, 1.0 / fs);
        for i in 0..n {
            acc[i] += v[i] * v[i];
        }
    }
    let m = series_list.len() as f64;
    let env: Vec<f64> = acc.iter().map(|a| (a / m).sqrt()).collect();
    // Boxcar smoothing, np.convolve(..., 'same') alignment.
    let k = ((0.1 * fs) as usize).max(1);
    let w = 1.0 / k as f64;
    let start = (k - 1) / 2;
    let mut out = vec![0.0; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let mut s = 0.0;
        for mm in 0..k {
            let idx = i as isize + start as isize - mm as isize;
            if idx >= 0 && (idx as usize) < n {
                s += env[idx as usize] * w;
            }
        }
        *slot = s;
    }
    out
}

fn mean_std(x: &[f64]) -> (f64, f64) {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / x.len() as f64;
    (mean, var.sqrt())
}

/// Q-SECO, envelope form: (activity_share, peak_corr, lag_s) with
/// per-secondary medians taken by the caller over the returned
/// per-secondary values — here returned already aggregated per
/// clip exactly as the prototype aggregates (median of corrs,
/// median of lags).
fn seco_envelope(driver: &[Vec<f64>], secondary: &[Vec<f64>], fs: f64) -> Option<(f64, f64, f64)> {
    if driver.is_empty() || secondary.is_empty() {
        return None;
    }
    let d_env = envelope(driver, fs);
    let d_energy: f64 = driver
        .iter()
        .map(|s| gradient(s, 1.0 / fs).iter().map(|v| v * v).sum::<f64>())
        .sum();
    let (dm, ds) = mean_std(&d_env);
    let dn: Vec<f64> = d_env.iter().map(|v| (v - dm) / (ds + 1e-12)).collect();
    let maxlag = (0.5 * fs) as i32;
    let mut s_energy = 0.0;
    let mut corrs = Vec::new();
    let mut lags = Vec::new();
    for s in secondary {
        s_energy += gradient(s, 1.0 / fs).iter().map(|v| v * v).sum::<f64>();
        let e = envelope(std::slice::from_ref(s), fs);
        let (em, es) = mean_std(&e);
        let sn: Vec<f64> = e.iter().map(|v| (v - em) / (es + 1e-12)).collect();
        let (mut best, mut best_lag) = (0.0f64, 0i32);
        for lag in -maxlag..=maxlag {
            let (a, b): (&[f64], &[f64]) = if lag >= 0 {
                let l = lag as usize;
                if l >= dn.len() {
                    continue;
                }
                (&dn[..dn.len() - l], &sn[l..])
            } else {
                let l = (-lag) as usize;
                if l >= dn.len() {
                    continue;
                }
                (&dn[l..], &sn[..sn.len() - l])
            };
            if a.len() < 16 {
                continue;
            }
            let c = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f64>() / a.len() as f64;
            if c.abs() > best.abs() {
                best = c;
                best_lag = lag;
            }
        }
        corrs.push(best.abs());
        lags.push(f64::from(best_lag) / fs);
    }
    if d_energy + s_energy <= 0.0 {
        return None;
    }
    Some((
        s_energy / (d_energy + s_energy),
        median(&corrs),
        median(&lags),
    ))
}

fn median(vals: &[f64]) -> f64 {
    percentile(vals, 50.0)
}

fn percentile(vals: &[f64], p: f64) -> f64 {
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.len() == 1 {
        return v[0];
    }
    let rank = p / 100.0 * (v.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(v.len() - 1);
    let frac = rank - lo as f64;
    v[lo] + (v[hi] - v[lo]) * frac
}

fn dist(vals: &[f64]) -> (f64, f64, f64) {
    (median(vals), percentile(vals, 25.0), percentile(vals, 75.0))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: secondary_corpus_gate <bin>");
    let clips = load(&path);
    println!("clips loaded: {}", clips.len());

    let (mut b_act, mut b_corr, mut b_lag) = (Vec::new(), Vec::new(), Vec::new());
    let (mut l_act, mut l_corr, mut l_lag) = (Vec::new(), Vec::new(), Vec::new());
    let (mut jerk_b, mut jerk_l) = (Vec::new(), Vec::new());
    let mut det: Option<(String, String, bool)> = None;

    for clip in &clips {
        let fs = clip.fs;
        if let Some((a, c, l)) = seco_envelope(&clip.driver, &clip.hair, fs) {
            b_act.push(a);
            b_corr.push(c);
            b_lag.push(l);
        }
        let layered: Vec<Vec<f64>> = clip
            .hair
            .iter()
            .map(|h| {
                osc1d_track(
                    h,
                    &Osc1dParams {
                        frame_dt: 1.0 / fs,
                        omega: 2.0 * std::f64::consts::PI * 2.0,
                        zeta: 0.1,
                        substeps: 4,
                    },
                    Osc1dState {
                        value: h[0],
                        velocity: 0.0,
                    },
                )
            })
            .collect();
        if let Some((a, c, l)) = seco_envelope(&clip.driver, &layered, fs) {
            l_act.push(a);
            l_corr.push(c);
            l_lag.push(l);
        }
        if det.is_none() {
            let h = &clip.hair[0];
            let run = |h: &[f64]| {
                osc1d_track(
                    h,
                    &Osc1dParams {
                        frame_dt: 1.0 / fs,
                        omega: 2.0 * std::f64::consts::PI * 2.0,
                        zeta: 0.1,
                        substeps: 4,
                    },
                    Osc1dState {
                        value: h[0],
                        velocity: 0.0,
                    },
                )
            };
            let a = run(h);
            let b = run(h);
            let bytes = |v: &[f64]| {
                let mut out = Vec::with_capacity(v.len() * 8);
                for x in v {
                    out.extend_from_slice(&x.to_le_bytes());
                }
                out
            };
            let (ha, hb) = (sha256_hex(&bytes(&a)), sha256_hex(&bytes(&b)));
            det = Some((clip.name.clone(), ha.clone(), ha == hb));
            println!(
                "determinism clip {}: {} == {} -> {}",
                clip.name,
                ha,
                hb,
                ha == hb
            );
        }
        let jb: Vec<f64> = clip.hair.iter().filter_map(|h| q_jerk(h, fs)).collect();
        let jl: Vec<f64> = layered.iter().filter_map(|h| q_jerk(h, fs)).collect();
        if !jb.is_empty() {
            jerk_b.push(median(&jb));
        }
        if !jl.is_empty() {
            jerk_l.push(median(&jl));
        }
    }

    let (ba, bc, bl) = (dist(&b_act), dist(&b_corr), dist(&b_lag));
    let (la, lc, ll) = (dist(&l_act), dist(&l_corr), dist(&l_lag));
    let (jb_m, jl_m) = (median(&jerk_b), median(&jerk_l));
    println!(
        "baseline seco: activity {:.4} corr {:.4} lag {:+.4}",
        ba.0, bc.0, bl.0
    );
    println!(
        "layered  seco: activity {:.4} corr {:.4} lag {:+.4}",
        la.0, lc.0, ll.0
    );
    println!(
        "hair jerk: baseline {:.1} layered {:.1} ratio {:.4}",
        jb_m,
        jl_m,
        jl_m / jb_m
    );
    println!(
        "{{\"clips\":{},\"baseline_seco\":{{\"activity\":{},\"corr\":{},\"lag\":{}}},\"layered_seco\":{{\"activity\":{},\"corr\":{},\"lag\":{}}},\"jerk_baseline\":{},\"jerk_layered\":{},\"jerk_ratio\":{}}}",
        clips.len(),
        ba.0,
        bc.0,
        bl.0,
        la.0,
        lc.0,
        ll.0,
        jb_m,
        jl_m,
        jl_m / jb_m
    );

    let mut ok = true;
    let mut check = |cond: bool, label: &str| {
        println!("{}: {}", if cond { "PASS" } else { "FAIL" }, label);
        ok &= cond;
    };
    check(
        clips.len() == 69,
        "eligible clip count is the prototype's 69",
    );
    check(
        det.as_ref().map(|d| d.2).unwrap_or(false),
        "twin evaluation byte-identical",
    );
    check(
        (0.07..=0.17).contains(&ll.0) && ll.0 > bl.0,
        "layered lag in the prototype's class (+0.117 s) and above baseline",
    );
    check(
        jl_m < 0.35 * jb_m && jl_m > 100.0,
        "jerk reduction present (ratio < 0.35) and not erased",
    );
    check(
        (0.03..=0.35).contains(&la.0) && (0.45..=0.75).contains(&lc.0),
        "layered activity/corr in the prototype's bands",
    );
    if !ok {
        std::process::exit(1);
    }
}
