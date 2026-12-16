//! Corpus gate for rung R3 (secondary-motion layer): the
//! driver-coupled `chain3d` profile over the R1 slice of the
//! fluidity lane's extracted JinkakuHaisetsu clip store (500
//! clips, 69 eligible), the same `SMGATE01` staging the R1
//! corpus gate reads.
//!
//! ## Construction (stated before any run)
//!
//! The R1/R2 gates measured per-channel oscillators and a
//! root-dragged strand. This gate measures the production
//! formulation the design §6 finding demands: a chain whose
//! **animated pose field** is generated from the clip's
//! driver, evaluated by `chain3d`, and read back in curve
//! space.
//!
//! - Driver scalar: `D` = the clip's driver series with the
//!   largest peak-to-peak range (first on ties). Pose angle
//!   `theta(t) = (D(t) - D(0)) * (0.5 / ptp(D))` — the
//!   driver's own excursion, scaled to a half-radian full
//!   swing, so the pose field's energy is the driver's, not
//!   an invented amplitude.
//! - Animated pose: an 8-node chain hanging from the origin
//!   (segment 1/7, total length 1), every node's target
//!   rotated about the root by `theta(t)`. In curve terms
//!   the chain's animated local curves are the identity —
//!   the hair bones of a real clip are near-static in parent
//!   space and the layer supplies their motion — so the
//!   layered secondary series are the deviations the layer
//!   adds: `delta_i(t) = phi_i(t) - theta(t)`, with `phi_i`
//!   the evaluated node's angle about the root.
//! - Parameter set: ONE real D7 MagicaCloth read, chosen by
//!   a stated rule — among the 80 population objects, the
//!   one whose `magica-v1`-converted omega at depth 0 is
//!   closest to the population median converted omega (ties
//!   keep file order). No parameter is tuned to this gate;
//!   the conversion is the rung's own shipped conversion.
//! - Baseline: the keyframed hair, position-form Q-SECO
//!   against `D` (per-clip corr/lag = medians over hair
//!   channels), activity by the prototype's full-list energy
//!   share (gradient energies over every driver and hair
//!   series). Layered activity per clip =
//!   `sum E(delta_i) / (E(theta) + sum E(delta_i))` — in the
//!   fixture theta is the layered system's single driver
//!   channel, where the baseline's denominator spans the
//!   clip's full driver list; both are the shared gradient-
//!   energy form.
//!
//! ## Bars (the brief's R3 envelopes, stated before the run)
//!
//! 1. eligible clips == 69;
//! 2. baseline sanity: position-form baseline activity in
//!    [0.24, 0.32] and corr in [0.60, 0.78] — the record's
//!    envelope-form class (0.2800 / 0.6922), re-derived in
//!    the position form this gate is specified in;
//! 3. layered activity share median >= baseline activity
//!    median (the design §8 R3 gate: a driver-coupled chain
//!    that only subtracts motion has failed as a layer);
//! 4. layered coherence (peak-corr median) >= baseline;
//! 5. layered lag median in [+0.025, +0.117] s (the
//!    production band: ZZZ idle rendered +0.025 s; the
//!    corpus keyframed baseline +0.0667 s envelope-form; the
//!    Phase 09 live-bar coupling +0.117 s);
//! 6. determinism: the first clip's layered evaluation, run
//!    twice, byte-identical (SHA-256 over the f64 bits).
//!
//! Usage: secondary_chain3d_gate <gate_input.bin> <population.json>
//! Exit code 0 iff every bar holds; a JSON summary is printed
//! either way, and every bar is reported PASS/FAIL by name.

use std::io::Read;

use motion_scene_core::secondary::{
    AuthoredBlock, Chain, ChainNode, InitialState, LoopMode, MagicaAuthored, SecondaryFragment,
    SolverProfileRef, WindAuthored,
};
use motion_scene_core::secondary_chain3d::evaluate_chain3d_chain;
use motion_scene_core::secondary_convert::convert_chain;
use serde_json::Value;
use sha2::{Digest, Sha256};

// --- Clip loading (ported from the R1 corpus gate). ---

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

// --- Measures (ported: gradient / mean_std / seco_position /
// median / percentile, the fluidity definitions as the R2
// conversion gate implements them). ---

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

fn mean_std(x: &[f64]) -> (f64, f64) {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / x.len() as f64;
    (mean, var.sqrt())
}

fn energy(x: &[f64], fs: f64) -> f64 {
    gradient(x, 1.0 / fs).iter().map(|v| v * v).sum()
}

/// Q-SECO position form for one driver/secondary pair:
/// (activity share of the pair, peak signed corr, lag s).
fn seco_position(driver: &[f64], secondary: &[f64], fs: f64) -> Option<(f64, f64, f64)> {
    let d_energy = energy(driver, fs);
    let s_energy = energy(secondary, fs);
    if d_energy + s_energy <= 0.0 {
        return None;
    }
    let znorm = |x: &[f64]| -> Vec<f64> {
        let (m, s) = mean_std(x);
        x.iter().map(|v| (v - m) / (s + 1e-12)).collect()
    };
    let dn = znorm(driver);
    let sn = znorm(secondary);
    let maxlag = (0.5 * fs) as i32;
    let (mut best, mut best_lag) = (f64::NEG_INFINITY, 0i32);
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
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    Some((
        s_energy / (d_energy + s_energy),
        best,
        f64::from(best_lag) / fs,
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

fn ptp(x: &[f64]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in x {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    hi - lo
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// --- Population loading (ported from the R2 conversion
// gate's read mapping). ---

fn f64_at(v: &Value, path: &[&str]) -> Result<f64, String> {
    let mut cur = v;
    for p in path {
        cur = cur.get(p).ok_or_else(|| format!("missing {path:?}"))?;
    }
    cur.as_f64()
        .ok_or_else(|| format!("{path:?} is not a number"))
}

fn curve_at(v: &Value, path: &[&str]) -> Vec<(f64, f64)> {
    let mut cur = v;
    for p in path {
        match cur.get(p) {
            Some(next) => cur = next,
            None => return Vec::new(),
        }
    }
    let mut keys: Vec<(f64, f64)> = Vec::new();
    if let Some(arr) = cur.as_array() {
        for pair in arr {
            if let (Some(t), Some(val)) = (
                pair.get(0).and_then(Value::as_f64),
                pair.get(1).and_then(Value::as_f64),
            ) {
                keys.push((t, val));
            }
        }
    }
    keys
}

fn param_curve(
    v: &Value,
    path: &[&str],
) -> Result<motion_scene_core::secondary::DepthCurve, String> {
    use motion_scene_core::secondary::DepthCurve;
    let value = f64_at(v, path)?;
    let mut base = v;
    for p in &path[..path.len() - 1] {
        base = base.get(p).ok_or_else(|| format!("missing {path:?}"))?;
    }
    let use_curve = base
        .get("use_curve")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if use_curve {
        let mut curve_path: Vec<&str> = path[..path.len() - 1].to_vec();
        curve_path.push("curve");
        let keys = curve_at(v, &curve_path);
        if keys.len() >= 2 {
            return Ok(DepthCurve::Keys(keys));
        }
    }
    Ok(DepthCurve::Constant(value))
}

fn magica_from_read(row: &Value) -> Result<MagicaAuthored, String> {
    use motion_scene_core::secondary::DepthCurve;
    let damping = param_curve(row, &["damping", "value"])?;
    let spring_power = DepthCurve::Constant(f64_at(row, &["spring", "power"])?);
    let gravity_scale = f64_at(row, &["gravity"])?;
    let gd = row
        .get("gravity_direction")
        .and_then(Value::as_array)
        .ok_or("gravity_direction missing")?;
    let gravity_direction = [
        gd.first().and_then(Value::as_f64).unwrap_or(0.0),
        gd.get(1).and_then(Value::as_f64).unwrap_or(0.0),
        gd.get(2).and_then(Value::as_f64).unwrap_or(0.0),
    ];
    let distance = Some((
        f64_at(row, &["tether_compression"])?,
        f64_at(row, &["distance_stiffness", "value"])?,
    ));
    let bending_stiffness = Some(DepthCurve::Constant(f64_at(row, &["triangle_bending"])?));
    let angle_restoration = if row
        .get("angle_restoration")
        .and_then(|a| a.get("use"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let keys = curve_at(row, &["angle_restoration", "stiffness", "curve"]);
        if keys.len() >= 2 {
            Some(DepthCurve::Keys(keys))
        } else {
            Some(DepthCurve::Constant(f64_at(
                row,
                &["angle_restoration", "stiffness", "value"],
            )?))
        }
    } else {
        None
    };
    let spring = if row
        .get("spring")
        .and_then(|s| s.get("use"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some((
            f64_at(row, &["spring", "limit_distance"])?,
            f64_at(row, &["spring", "normal_limit_ratio"])?,
            f64_at(row, &["spring", "noise"])?,
        ))
    } else {
        None
    };
    let motion_max_distance = if row
        .get("motion")
        .and_then(|m| m.get("use_max_distance"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Some(f64_at(row, &["motion", "max_distance"])?)
    } else {
        None
    };
    let wind = Some(WindAuthored {
        influence: f64_at(row, &["wind", "influence"])?,
        frequency: f64_at(row, &["wind", "frequency"])?,
        turbulence: f64_at(row, &["wind", "turbulence"])?,
        direction: [1.0, 0.0, 0.0],
    });
    let update_mode = row.get("update_mode").and_then(Value::as_u64).unwrap_or(0) as u32;
    Ok(MagicaAuthored {
        damping,
        spring_power,
        radius: f64_at(row, &["radius", "value"])?,
        gravity_scale,
        gravity_direction,
        wind,
        distance,
        bending_stiffness,
        angle_restoration,
        angle_limit: None,
        spring,
        motion_max_distance,
        update_mode,
    })
}

// --- The gate fixture. ---

const NODES: usize = 8;

fn gate_chain(authored: MagicaAuthored) -> Chain {
    let nodes: Vec<ChainNode> = (0..NODES)
        .map(|i| ChainNode {
            name: format!("n{i}"),
            depth: i as f64 / (NODES - 1) as f64,
            rest: [0.0, -(i as f64) / (NODES - 1) as f64, 0.0],
            radius: 0.02,
        })
        .collect();
    Chain {
        name: "gate-chain".into(),
        driver: "Driver".into(),
        blend_weight: 1.0,
        nodes,
        authored: Some(AuthoredBlock::Magica(authored)),
        solver: None,
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn gate_fragment(chain: Chain, fs: f64) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "chain3d".into(),
            version: 1,
        },
        frame_rate_hz: fs,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some("magica-v1".into()),
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let bin_path = args
        .next()
        .expect("usage: secondary_chain3d_gate <bin> <population.json>");
    let pop_path = args
        .next()
        .expect("usage: secondary_chain3d_gate <bin> <population.json>");
    let clips = load(&bin_path);
    println!("clips loaded: {}", clips.len());

    // Representative population set by the stated rule.
    let pop_raw = std::fs::read_to_string(&pop_path).expect("population reads");
    let pop: Value = serde_json::from_str(&pop_raw).expect("population parses");
    let rows = pop.as_array().expect("population is a list");
    let mut converted: Vec<(usize, f64, f64)> = Vec::new(); // (row, omega@0, zeta@0)
    for (idx, row) in rows.iter().enumerate() {
        let authored = magica_from_read(row).expect("population row maps");
        let chain = gate_chain(authored);
        let frag = gate_fragment(chain.clone(), 60.0);
        let block = convert_chain(&frag, &chain)
            .expect("population row converts")
            .expect("magica-v1 derives a block");
        converted.push((idx, block.omega.sample(0.0), block.zeta.sample(0.0)));
    }
    let omegas: Vec<f64> = converted.iter().map(|c| c.1).collect();
    let omega_median = median(&omegas);
    let rep = converted
        .iter()
        .min_by(|a, b| {
            (a.1 - omega_median)
                .abs()
                .partial_cmp(&(b.1 - omega_median).abs())
                .unwrap()
        })
        .unwrap();
    let rep_row = &rows[rep.0];
    let rep_bundle = rep_row.get("bundle").and_then(Value::as_str).unwrap_or("?");
    let rep_pathid = rep_row.get("pathid").and_then(Value::as_str).unwrap_or("?");
    println!(
        "representative set: row {} bundle {} pathid {} -> omega {:.4} zeta {:.4} (population median omega {:.4} over {} sets)",
        rep.0,
        rep_bundle,
        rep_pathid,
        rep.1,
        rep.2,
        omega_median,
        rows.len()
    );
    let rep_authored = magica_from_read(rep_row).expect("representative row maps");

    let (mut b_act, mut b_corr, mut b_lag) = (Vec::new(), Vec::new(), Vec::new());
    let (mut l_act, mut l_corr, mut l_lag) = (Vec::new(), Vec::new(), Vec::new());
    let mut det: Option<(String, String, bool)> = None;

    for clip in &clips {
        let fs = clip.fs;
        // Driver scalar D: max-ptp driver series, first on ties.
        let mut d_idx = 0usize;
        let mut d_ptp = f64::NEG_INFINITY;
        for (i, s) in clip.driver.iter().enumerate() {
            let p = ptp(s);
            if p > d_ptp {
                d_ptp = p;
                d_idx = i;
            }
        }
        let d = &clip.driver[d_idx];
        let range = ptp(d);
        if range <= 0.0 {
            continue;
        }
        // Baseline, position form.
        {
            let d_energy: f64 = clip.driver.iter().map(|s| energy(s, fs)).sum();
            let h_energy: f64 = clip.hair.iter().map(|s| energy(s, fs)).sum();
            if d_energy + h_energy > 0.0 {
                b_act.push(h_energy / (d_energy + h_energy));
            }
            let mut corrs = Vec::new();
            let mut lags = Vec::new();
            for h in &clip.hair {
                if let Some((_, c, l)) = seco_position(d, h, fs) {
                    corrs.push(c);
                    lags.push(l);
                }
            }
            if !corrs.is_empty() {
                b_corr.push(median(&corrs));
                b_lag.push(median(&lags));
            }
        }
        // Layered: pose field from D, chain3d evaluation.
        let theta: Vec<f64> = d.iter().map(|v| (v - d[0]) * (0.5 / range)).collect();
        let chain = gate_chain(rep_authored.clone());
        let frag = gate_fragment(chain.clone(), fs);
        let animated: Vec<Vec<[f64; 3]>> = theta
            .iter()
            .map(|t| {
                let (c, s) = (t.cos(), t.sin());
                chain
                    .nodes
                    .iter()
                    .map(|n| {
                        [
                            n.rest[0] * c - n.rest[1] * s,
                            n.rest[0] * s + n.rest[1] * c,
                            n.rest[2],
                        ]
                    })
                    .collect()
            })
            .collect();
        let out = evaluate_chain3d_chain(&frag, &chain, &animated).expect("chain evaluates");
        if det.is_none() {
            let out2 = evaluate_chain3d_chain(&frag, &chain, &animated).expect("twin evaluates");
            let bytes = |o: &Vec<Vec<[f64; 3]>>| {
                let mut v = Vec::new();
                for frame in o {
                    for p in frame {
                        for x in p {
                            v.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                }
                v
            };
            let (ha, hb) = (sha256_hex(&bytes(&out)), sha256_hex(&bytes(&out2)));
            let same = ha == hb;
            println!(
                "determinism clip {}: {} == {} -> {}",
                clip.name, ha, hb, same
            );
            det = Some((clip.name.clone(), ha, same));
        }
        let mut corrs = Vec::new();
        let mut lags = Vec::new();
        let mut s_energy = 0.0;
        for i in 1..NODES {
            let delta: Vec<f64> = out
                .iter()
                .zip(theta.iter())
                .map(|(fr, th)| {
                    let p = fr[i];
                    let root = fr[0];
                    (p[0] - root[0]).atan2(-(p[1] - root[1])) - th
                })
                .collect();
            s_energy += energy(&delta, fs);
            if let Some((_, c, l)) = seco_position(&theta, &delta, fs) {
                corrs.push(c);
                lags.push(l);
            }
        }
        let d_energy = energy(&theta, fs);
        if d_energy + s_energy > 0.0 {
            l_act.push(s_energy / (d_energy + s_energy));
        }
        if !corrs.is_empty() {
            l_corr.push(median(&corrs));
            l_lag.push(median(&lags));
        }
    }

    let (ba, bc, bl) = (median(&b_act), median(&b_corr), median(&b_lag));
    let (la, lc, ll) = (median(&l_act), median(&l_corr), median(&l_lag));
    println!(
        "baseline seco (position): activity {ba:.4} corr {bc:.4} lag {bl:+.4} (clips {} / {} / {})",
        b_act.len(),
        b_corr.len(),
        b_lag.len()
    );
    println!(
        "layered  seco (position): activity {la:.4} corr {lc:.4} lag {ll:+.4} (clips {} / {} / {})",
        l_act.len(),
        l_corr.len(),
        l_lag.len()
    );
    println!(
        "{{\"clips\":{},\"baseline_seco\":{{\"activity\":{},\"corr\":{},\"lag\":{}}},\"layered_seco\":{{\"activity\":{},\"corr\":{},\"lag\":{}}},\"representative\":{{\"row\":{},\"omega\":{},\"zeta\":{}}}}}",
        clips.len(),
        ba,
        bc,
        bl,
        la,
        lc,
        ll,
        rep.0,
        rep.1,
        rep.2
    );

    let mut ok = true;
    let mut check = |cond: bool, label: &str| {
        println!("{}: {}", if cond { "PASS" } else { "FAIL" }, label);
        ok &= cond;
    };
    check(clips.len() == 69, "eligible clip count is 69");
    check(
        det.as_ref().map(|d| d.2).unwrap_or(false),
        "twin evaluation byte-identical",
    );
    check(
        (0.24..=0.32).contains(&ba) && (0.60..=0.78).contains(&bc),
        "baseline position-form activity/corr reproduce the record class",
    );
    check(la >= ba, "layered activity share at or above baseline");
    check(lc >= bc, "layered coherence at or above baseline");
    check(
        (0.025..=0.117).contains(&ll),
        "layered lag median in the production band [+0.025, +0.117] s",
    );
    if !ok {
        std::process::exit(1);
    }
}
