//! Rung R2 population gate for the registered conversions.
//!
//! Usage: `secondary_conversion_gate <magica-population.json>`
//!
//! The JSON is the D7 MagicaCloth census population re-read in
//! full at R2 build time (80 objects, decode=exact; every
//! schema-relevant authored field per object). Gate fragments
//! are constructed from the reads in schema terms:
//!
//! - `damping` {value, useCurve, curve} → the schema curve
//!   (constant unless useCurve; false on all 80);
//! - `distance` = (tetherConstraint.distanceCompression,
//!   distanceConstraint.stiffness.value) — the design §3
//!   "distance / tether" grouping of the two blocks;
//! - `bending_stiffness` = triangleBendingConstraint.stiffness
//!   (a scalar on all 80: {1.0 ×49, 0.5 ×22, 0.241 ×9});
//! - `angle_restoration` = the angleRestorationConstraint
//!   stiffness curve as authored (design §3), when used
//!   (all 80); since rung R3 magica-v1 converts it by identity
//!   into the solver block (the strand2d profile this gate
//!   evaluates carries the field unapplied — it has no angle
//!   constraint);
//! - `angle_limit` is omitted: the read carries one
//!   limitAngle value, which does not determine the schema's
//!   (min, max) pair, and the field does not enter the
//!   conversion or the converted evaluation;
//! - `spring` = the springConstraint tuple as read;
//! - `motion_max_distance` = motionConstraint.maxDistance when
//!   useMaxDistance (false on all 80 → none);
//! - `wind` direction is a construction placeholder [1, 0, 0]:
//!   the production wind block carries no direction (it is
//!   zone-driven; no zone was found), and magica-v1 does not
//!   convert wind, so the value cannot affect the gate.
//!
//! The gate converts every population member through
//! `magica-v1`, evaluates a driven strand built from each
//! converted parameter set, and checks the derived parameters
//! and the behaviour against envelopes stated here, before any
//! run:
//!
//! **Parameter envelopes** (anchor: ASTRA Phase 08's admitted
//! single-particle fits span ω ∈ [6.83, 33.59] rad/s over the
//! DynamicBone population):
//! - all 80 population members convert without refusal;
//! - every ω ∈ [5, 35] rad/s — Phase 08's band widened ~30% at
//!   the low end, because cloth's authored restoring scales
//!   (springPower ≤ 0.06) are softer than DynamicBone's
//!   elasticity (up to 0.90), so a lower ω floor is entailed by
//!   the reads, not fitted after the fact;
//! - every ζ ∈ (0, 1] — the equivalence's full range; the
//!   (0.3, 0.03) population pair is genuinely overdamped.
//!
//! **Behavioural envelopes** (anchor: the design §6 measured
//! references — rendered ZZZ idle hair+hips: lag +0.025 s,
//! corr 0.411, activity 0.798; planted spring control C3: lag
//! +0.067 s): each population set drives an 8-node hanging
//! strand (segment 0.05) whose root follows `x(t) =
//! 0.05·sin(2π·0.8·t) + 0.03·sin(2π·1.943·t + 1.0) +
//! 0.02·sin(2π·0.317·t + 2.0)` for 12 s at 60 Hz; Q-SECO is
//! measured tip-vs-root in its **position form** (the form
//! the fluidity reference-anchors lane derived for rendered
//! references), with the activity share in the energy form.
//!
//! Two instrument defects were found and cured on the way
//! (evidence in the R2 record; the envelopes below did not
//! move either time):
//! - the first driver tried (0.8 + 2.3 Hz) has a
//!   velocity-envelope beat period of 1/1.5 Hz = 0.6667 s
//!   inside the ±0.5 s lag search, and the envelope form's
//!   |corr| peak-picking aliased sets to negative lags
//!   exactly one beat below plausible positives (−0.3667 +
//!   0.6667 = +0.3000; −0.4500 + 0.6667 = +0.2167) — hence
//!   the aperiodic driver;
//! - the envelope form itself is ill-posed for the softest
//!   population group: its tip is a resonant pendulum
//!   response (tip |x| 0.207 vs root 0.084), whose velocity
//!   envelope is dominated by the resonance's own amplitude
//!   modulation — envelope-corr peaks at −0.4833 s (0.795)
//!   while the position form reads a clean +0.2167 s (0.878)
//!   on the same series. The position form measures the
//!   gate's claim (a follower's lag) directly; the envelope
//!   form's median is still printed, as a diagnostic.
//!
//! The behavioural leg runs on the 48 population sets with
//! gravity > 0. The 32 gravity-0 sets are parameter-checked
//! (above) but not behaviour-checked, for a mechanism-level
//! reason: a root-pinned constraint chain has a rotational
//! zero-mode (rigid rotation about the pin preserves every
//! distance and second-neighbour distance), and with no
//! gravity field nothing lifts it — the tip's motion is then
//! a free wander, not a property of the converted parameters
//! (probe evidence in the R2 record: position-corr −0.851 at
//! the envelope's own +0.1667 s peak for the (0.1, 0.04, g=0)
//! group). Production lifts the mode with the animated pose
//! field (blendWeight 1 on all 80 reads — every particle is
//! skinned to the animated mesh); the R1 strand profile
//! deliberately models the root stream plus gravity/wind
//! only, so a root-only fixture cannot represent gravity-0
//! cloth. Naming that boundary is part of this gate's job.
//! - median lag ∈ [+0.015, +0.200] s, and ≥ 90% of the
//!   behavioural leg's sets lag positive — converted
//!   parameters must produce the rendered-reference
//!   direction (positive lag), not the zero-lag of the
//!   co-authored keyframe corpus;
//! - median corr ≥ 0.35 (the rendered reference reads 0.411);
//! - median activity share ≥ 0.05 (a collapse detector, an
//!   order below the driver-coupled expectation).
//!
//! **Phase 08 anchor leg**: the four distinct admitted groups
//! convert through `dynamicbone-v1` and must reproduce the
//! fit file's known (ω_n, ζ) within 1e-6 relative.
//!
//! Exit code 0 iff every envelope holds.

use std::process::ExitCode;

use motion_scene_core::secondary::{
    AuthoredBlock, CONVERSION_DYNAMICBONE_V1, CONVERSION_MAGICA_V1, Chain, ChainNode, DepthCurve,
    DynamicBoneAuthored, InitialState, LoopMode, MagicaAuthored, SecondaryFragment,
    SolverProfileRef, WindAuthored,
};
use motion_scene_core::secondary_solve::{effective_solver_params, evaluate_strand2d_chain};
use serde_json::Value;

const TAU: f64 = 2.0 * std::f64::consts::PI;

fn node(name: &str, depth: f64, rest: [f64; 3]) -> ChainNode {
    ChainNode {
        name: name.into(),
        depth,
        rest,
        radius: 0.02,
    }
}

fn strand_nodes() -> Vec<ChainNode> {
    (0..8)
        .map(|i| {
            node(
                &format!("n{i}"),
                f64::from(i) / 7.0,
                [0.0, -0.05 * f64::from(i), 0.0],
            )
        })
        .collect()
}

fn strand_fragment(conversion: &str, authored: AuthoredBlock) -> (SecondaryFragment, Chain) {
    let chain = Chain {
        name: "gate_strand".into(),
        driver: "Root".into(),
        blend_weight: 1.0,
        nodes: strand_nodes(),
        authored: Some(authored),
        solver: None,
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    };
    let frag = SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "strand2d".into(),
            version: 1,
        },
        frame_rate_hz: 60.0,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some(conversion.into()),
        chains: vec![chain.clone()],
        anticipation: Vec::new(),
    };
    (frag, chain)
}

// --- Q-SECO (envelope form), ported from the corpus gate. ---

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

/// Q-SECO, position form: (activity share, peak corr, lag)
/// from the z-normalised position cross-correlation (signed
/// peak — a follower's best alignment is positively
/// correlated), with the activity share in the energy form
/// the envelope measure also uses.
fn seco_position(driver: &[f64], secondary: &[f64], fs: f64) -> Option<(f64, f64, f64)> {
    let d_energy: f64 = gradient(driver, 1.0 / fs).iter().map(|v| v * v).sum();
    let s_energy: f64 = gradient(secondary, 1.0 / fs).iter().map(|v| v * v).sum();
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

// --- Population loading (the R2 full re-read, JSON). ---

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

/// A {value, useCurve, curve} read parameter in schema terms.
fn param_curve(v: &Value, path: &[&str]) -> Result<DepthCurve, String> {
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

// --- Gate legs. ---

fn phase08_leg(failures: &mut Vec<String>) {
    // (damping, elasticity, stiffness, inert, known ω, known ζ)
    let groups: [(&str, f64, f64, f64, f64, f64, f64); 4] = [
        (
            "g0",
            0.10000000149011612,
            0.10000000149011612,
            0.9,
            0.0,
            20.074951530527837,
            0.3149014347156651,
        ),
        (
            "g2",
            0.5,
            0.20000000298023224,
            0.7,
            0.0,
            33.59038795834661,
            0.8183508360210202,
        ),
        (
            "g3",
            0.3499999940395355,
            0.10000000149011612,
            0.85,
            0.0,
            21.68314423744792,
            0.7417883011312613,
        ),
        (
            "g5-depth1",
            0.007350341811161343,
            0.012827025853766827,
            0.015250977012328804,
            0.33899998664855957,
            6.833574767900016,
            0.08906388755233656,
        ),
    ];
    for (name, d, e, stiff, inert, want_w, want_z) in groups {
        let authored = AuthoredBlock::DynamicBone(DynamicBoneAuthored {
            damping: DepthCurve::Constant(d),
            elasticity: DepthCurve::Constant(e),
            stiffness: DepthCurve::Constant(stiff),
            inert,
            radius: 0.05,
            update_rate_hz: 60.0,
        });
        let (frag, chain) = strand_fragment(CONVERSION_DYNAMICBONE_V1, authored);
        match effective_solver_params(&frag, &chain) {
            Ok(params) => {
                let w = params.omega.sample(0.0);
                let z = params.zeta.sample(0.0);
                let ew = (w - want_w).abs() / want_w;
                let ez = (z - want_z).abs() / want_z;
                println!(
                    "phase08 {name}: ω {w:.6} (known {want_w:.6}, rel err {ew:.2e})  ζ {z:.6} (known {want_z:.6}, rel err {ez:.2e})"
                );
                if ew > 1e-6 || ez > 1e-6 {
                    failures.push(format!(
                        "phase08 {name}: rel err (ω {ew:.2e}, ζ {ez:.2e}) exceeds 1e-6"
                    ));
                }
            }
            Err(err) => failures.push(format!("phase08 {name}: conversion refused: {err}")),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: secondary_conversion_gate <magica-population.json>");
        return ExitCode::from(2);
    }
    let mut failures: Vec<String> = Vec::new();

    phase08_leg(&mut failures);

    let text = match std::fs::read_to_string(&args[1]) {
        Ok(t) => t,
        Err(e) => {
            println!("FAIL: population read: {e}");
            return ExitCode::FAILURE;
        }
    };
    let population: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            println!("FAIL: population parse: {e}");
            return ExitCode::FAILURE;
        }
    };
    let rows = match population.as_array() {
        Some(r) => r.clone(),
        None => {
            println!("FAIL: population is not an array");
            return ExitCode::FAILURE;
        }
    };
    println!("population: {} rows", rows.len());
    if rows.len() != 80 {
        failures.push(format!("population has {} rows, want 80", rows.len()));
    }

    // The stated synthetic driver (module docs): aperiodic,
    // so the envelope-corr lag search has no beat alias inside
    // its ±0.5 s window.
    let frames = 720usize;
    let roots: Vec<[f64; 2]> = (0..frames)
        .map(|i| {
            let t = f64::from(i as u32) / 60.0;
            [
                0.05 * (TAU * 0.8 * t).sin()
                    + 0.03 * (TAU * 1.943 * t + 1.0).sin()
                    + 0.02 * (TAU * 0.317 * t + 2.0).sin(),
                0.0,
            ]
        })
        .collect();
    let root_x: Vec<f64> = roots.iter().map(|r| r[0]).collect();

    let mut omegas: Vec<f64> = Vec::new();
    let mut zetas: Vec<f64> = Vec::new();
    let mut activities: Vec<f64> = Vec::new();
    let mut corrs: Vec<f64> = Vec::new();
    let mut lags: Vec<f64> = Vec::new();
    let mut env_lags: Vec<f64> = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        let authored = match magica_from_read(row) {
            Ok(a) => a,
            Err(e) => {
                failures.push(format!("row {idx}: construction failed: {e}"));
                continue;
            }
        };
        let label = format!(
            "damping {} spring_power {} gravity {}",
            authored.damping.sample(0.0),
            authored.spring_power.sample(0.0),
            authored.gravity_scale
        );
        let (frag, chain) = strand_fragment(CONVERSION_MAGICA_V1, AuthoredBlock::Magica(authored));
        let params = match effective_solver_params(&frag, &chain) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("row {idx} ({label}): conversion refused: {e}"));
                continue;
            }
        };
        let omega = params.omega.sample(0.0);
        let zeta = params.zeta.sample(0.0);
        omegas.push(omega);
        zetas.push(zeta);
        if !(5.0..=35.0).contains(&omega) {
            failures.push(format!("row {idx}: ω {omega} outside [5, 35]"));
        }
        if !(zeta > 0.0 && zeta <= 1.0) {
            failures.push(format!("row {idx}: ζ {zeta} outside (0, 1]"));
        }
        if params.gravity == [0.0, 0.0, 0.0] {
            // Behavioural-leg scope (module docs): gravity-0
            // sets are parameter-checked only.
            continue;
        }
        let out = match evaluate_strand2d_chain(&frag, &chain, &roots) {
            Ok(o) => o,
            Err(e) => {
                failures.push(format!("row {idx}: evaluation refused: {e}"));
                continue;
            }
        };
        let tip_x: Vec<f64> = out.iter().map(|frame| frame[7][0]).collect();
        if let Some((_, _, env_lag)) = seco_envelope(
            std::slice::from_ref(&root_x),
            std::slice::from_ref(&tip_x),
            60.0,
        ) {
            env_lags.push(env_lag);
        }
        match seco_position(&root_x, &tip_x, 60.0) {
            Some((activity, corr, lag)) => {
                if lag <= 0.0 {
                    println!(
                        "  non-positive lag: row {idx} ({label}) lag {:+.4} corr {:.4} activity {:.4} bending {:.3} distance_weight {:.3}",
                        lag, corr, activity, params.bending_weight, params.distance_weight
                    );
                }
                activities.push(activity);
                corrs.push(corr);
                lags.push(lag);
            }
            None => failures.push(format!("row {idx}: Q-SECO unmeasurable")),
        }
    }

    if omegas.len() == rows.len() && !omegas.is_empty() {
        println!(
            "converted ω: min {:.4}  median {:.4}  max {:.4}",
            omegas.iter().fold(f64::INFINITY, |a, &b| a.min(b)),
            median(&omegas),
            omegas.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b))
        );
        println!(
            "converted ζ: min {:.4}  median {:.4}  max {:.4}",
            zetas.iter().fold(f64::INFINITY, |a, &b| a.min(b)),
            median(&zetas),
            zetas.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b))
        );
    }
    if lags.len() != 48 {
        failures.push(format!(
            "behavioural leg covered {} sets, want 48 (the gravity > 0 population)",
            lags.len()
        ));
    }
    if !lags.is_empty() {
        let med_lag = median(&lags);
        let med_corr = median(&corrs);
        let med_act = median(&activities);
        let positive = lags.iter().filter(|l| **l > 0.0).count();
        let frac_positive = positive as f64 / lags.len() as f64;
        println!(
            "behaviour ({} sets, position form): lag median {:+.4} s  corr median {:.4}  activity median {:.4}  positive-lag fraction {:.3}",
            lags.len(),
            med_lag,
            med_corr,
            med_act,
            frac_positive
        );
        if !env_lags.is_empty() {
            println!(
                "diagnostic (not gated): envelope-form lag median {:+.4} s — ill-posed for resonant tips, see module docs",
                median(&env_lags)
            );
        }
        if !(0.015..=0.200).contains(&med_lag) {
            failures.push(format!(
                "median lag {med_lag:+.4} s outside [+0.015, +0.200]"
            ));
        }
        if frac_positive < 0.90 {
            failures.push(format!(
                "positive-lag fraction {frac_positive:.3} below 0.90"
            ));
        }
        if med_corr < 0.35 {
            failures.push(format!("median corr {med_corr:.4} below 0.35"));
        }
        if med_act < 0.05 {
            failures.push(format!("median activity {med_act:.4} below 0.05"));
        }
    }

    if failures.is_empty() {
        println!("PASS: R2 population gate — all envelopes hold");
        ExitCode::SUCCESS
    } else {
        for f in &failures {
            println!("FAIL: {f}");
        }
        ExitCode::FAILURE
    }
}
