//! Rung R3 planted controls for the `chain3d` profile
//! (secondary_chain3d): driver-coupled 3D chains over the
//! animated pose field.
//!
//! The controls plant the behaviours the design (§6/§8) and
//! the R2 record demand of a driver-coupled layer:
//! - lag that is positive and grows with ζ (the follower
//!   signature osc1d showed for its own scope);
//! - step overshoot at low ζ, none at ζ = 1 (physical
//!   overshoot, kept separate from authored shaping);
//! - inertial tilt under a constantly accelerating root,
//!   growing with the acceleration (energy from the driver,
//!   not from the chain's own curve);
//! - collider floors in 3D, including a z-axis capsule (the
//!   direction strand2d cannot project);
//! - the gravity-0 zero-mode of the R2 record, lifted by the
//!   pose field (gravity-0 sets are behaviourally in scope
//!   here — that is the profile's reason to exist);
//! - a held driver settles (Q-MICRO's shape);
//! - angle restoration converging segment directions toward
//!   the animated ones, and the angle limit binding exactly
//!   where the control without it exceeds;
//! - determinism twin-evaluation, loop reset/carry, and the
//!   named refusals (TG-SECM-016 wrong-solver, TG-SECM-002
//!   malformed pose stream, TG-SECM-003 out-of-domain angle
//!   fields).

use motion_scene_core::secondary::{
    AuthoredBlock, Chain, ChainNode, Collider, DepthCurve, InitialState, LoopMode, MagicaAuthored,
    SecondaryFragment, SolverBlock, SolverProfileRef, TG_SECM_PROFILE_UNIMPLEMENTED, TG_SECM_RANGE,
    TG_SECM_STRUCTURE,
};
use motion_scene_core::secondary_chain3d::{evaluate_chain3d_chain, evaluate_chain3d_chain_cycles};
use motion_scene_core::secondary_solve::{evaluate_osc1d_chain, evaluate_strand2d_chain};

const TAU: f64 = 2.0 * std::f64::consts::PI;
const FS: f64 = 60.0;

fn node(name: &str, depth: f64, rest: [f64; 3]) -> ChainNode {
    ChainNode {
        name: name.into(),
        depth,
        rest,
        radius: 0.02,
    }
}

/// A chain of `n` nodes hanging straight down from the origin,
/// segment length `seg`.
fn hang_chain(n: usize, seg: f64) -> Chain {
    let nodes: Vec<ChainNode> = (0..n)
        .map(|i| {
            node(
                &format!("n{i}"),
                i as f64 / (n - 1) as f64,
                [0.0, -seg * i as f64, 0.0],
            )
        })
        .collect();
    Chain {
        name: "chain".into(),
        driver: "Root".into(),
        blend_weight: 1.0,
        nodes,
        authored: None,
        solver: None,
        colliders: Vec::new(),
        surface_thickness: 0.005,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn block(omega: f64, zeta: f64, gravity: [f64; 3]) -> SolverBlock {
    SolverBlock {
        omega: DepthCurve::Constant(omega),
        zeta: DepthCurve::Constant(zeta),
        gravity,
        wind: None,
        distance_weight: 1.0,
        bending_weight: 0.0,
        friction: 0.0,
        motion_max_distance: None,
        angle_restoration: None,
        angle_limit: None,
    }
}

fn frag(chain: Chain) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "chain3d".into(),
            version: 1,
        },
        frame_rate_hz: FS,
        substeps: 4,
        constraint_iterations: 8,
        conversion: Some("direct".into()),
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

/// Animated stream: the rest shape rigidly translated by a
/// root path.
fn translated(chain: &Chain, root_path: &[[f64; 3]]) -> Vec<Vec<[f64; 3]>> {
    root_path
        .iter()
        .map(|r| {
            chain
                .nodes
                .iter()
                .map(|n| [n.rest[0] + r[0], n.rest[1] + r[1], n.rest[2] + r[2]])
                .collect()
        })
        .collect()
}

/// Animated stream: the rest shape rotated about the z axis
/// through the root by `theta` per frame.
fn rotated_z(chain: &Chain, thetas: &[f64]) -> Vec<Vec<[f64; 3]>> {
    thetas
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
        .collect()
}

/// The tip node's angle about the root, from straight down.
fn tip_angle(frame: &[[f64; 3]]) -> f64 {
    let root = frame[0];
    let tip = frame[frame.len() - 1];
    (tip[0] - root[0]).atan2(-(tip[1] - root[1]))
}

/// Q-SECO position form for one pair: (signed peak corr, lag
/// in seconds), the R2 gate's measure.
fn position_corr_lag(driver: &[f64], secondary: &[f64], fs: f64) -> (f64, f64) {
    let znorm = |x: &[f64]| -> Vec<f64> {
        let mean = x.iter().sum::<f64>() / x.len() as f64;
        let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / x.len() as f64;
        let sd = var.sqrt();
        x.iter().map(|v| (v - mean) / (sd + 1e-12)).collect()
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
    (best, f64::from(best_lag) / fs)
}

fn bend_angles(frame: &[[f64; 3]]) -> Vec<f64> {
    let mut out = Vec::new();
    for i in 1..frame.len() - 1 {
        let a = [
            frame[i][0] - frame[i - 1][0],
            frame[i][1] - frame[i - 1][1],
            frame[i][2] - frame[i - 1][2],
        ];
        let b = [
            frame[i + 1][0] - frame[i][0],
            frame[i + 1][1] - frame[i][1],
            frame[i + 1][2] - frame[i][2],
        ];
        let la = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let lb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
        if la <= 1e-12 || lb <= 1e-12 {
            continue;
        }
        let c = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb);
        out.push(c.clamp(-1.0, 1.0).acos());
    }
    out
}

#[test]
fn r3_pose_field_follow_lag_positive_and_monotone_in_zeta() {
    // The lag witness for this profile, planted where the
    // mechanism lives. Investigation (r3 probes, first battery
    // run): on a translating root the per-node pose targets
    // make the follow stiff (tip-position lag ~0 at production
    // stiffness — the skinning tie is direct, there is no
    // propagation path to delay), and on a multi-node chain
    // the deviation's energy sits at the chain's own modes, so
    // corr-lag of the deviation against the driver is modal
    // mush. The single-pendulum form — a two-node chain under
    // a rotating pose field, gravity off — is the C3-shaped
    // control: the deviation delta = phi - theta is the
    // layer's own response, and its position-form lag against
    // theta is positive and grows with zeta (probe-measured
    // +2 frames at zeta 0.1, +6 frames at zeta 0.3, corr
    // 0.85 / 0.98). The drive sits in the dynamic band
    // (0.5 Hz against omega = 2pi*0.8, r = 0.625).
    let frames = 360;
    let thetas: Vec<f64> = (0..frames)
        .map(|i| 0.4 * (TAU * 0.5 * (i as f64 / FS)).sin())
        .collect();
    let mut lags = Vec::new();
    for zeta in [0.1, 0.3] {
        let mut chain = hang_chain(2, 0.5);
        chain.solver = Some(block(TAU * 0.8, zeta, [0.0, 0.0, 0.0]));
        let f = frag(chain.clone());
        let animated = rotated_z(&chain, &thetas);
        let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
        let delta: Vec<f64> = out[60..]
            .iter()
            .zip(thetas[60..].iter())
            .map(|(fr, th)| tip_angle(fr) - th)
            .collect();
        let (corr, lag) = position_corr_lag(&thetas[60..], &delta, FS);
        assert!(corr > 0.5, "zeta {zeta}: deviation corr {corr} too low");
        assert!(
            lag > 0.0 && lag <= 0.2,
            "zeta {zeta}: deviation lag {lag} outside (0, 0.2]"
        );
        lags.push(lag);
    }
    assert!(
        lags[1] > lags[0] + 0.03,
        "lag must grow with zeta: {} vs {}",
        lags[0],
        lags[1]
    );
}

#[test]
fn r3_root_step_overshoot_at_low_zeta_none_at_critical() {
    let frames = 360;
    let mut roots = vec![[0.0, 0.0, 0.0]; 30];
    roots.extend(vec![[0.15, 0.0, 0.0]; frames - 30]);
    let run = |zeta: f64| -> Vec<f64> {
        let mut chain = hang_chain(6, 0.1);
        chain.solver = Some(block(TAU * 2.0, zeta, [0.0, -9.81, 0.0]));
        let f = frag(chain.clone());
        let animated = translated(&chain, &roots);
        let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
        out.iter().map(|fr| tip_angle(fr)).collect()
    };
    let phi = run(0.1);
    let after = &phi[30..];
    let peak = after.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
    let trail = after.iter().fold(f64::INFINITY, |a, &b| a.min(b));
    assert!(peak > 0.02, "tip never swung through: peak {peak}");
    assert!(
        peak > 0.25 * trail.abs(),
        "overshoot {peak} is not a quarter of the trail {}",
        trail.abs()
    );
    // Ring-back: after the first peak the angle crosses back
    // below zero materially, then settles.
    let peak_idx = after.iter().position(|v| *v == peak).unwrap();
    let ringback = after[peak_idx..]
        .iter()
        .fold(f64::INFINITY, |a, &b| a.min(b));
    assert!(
        ringback < -0.2 * peak,
        "no ring-back: {ringback} vs peak {peak}"
    );
    let settle: f64 = phi[frames - 30..].iter().map(|v| v.abs()).sum::<f64>() / 30.0;
    assert!(settle < 0.1 * peak, "did not settle: {settle} vs {peak}");
    // ζ = 1: no material overshoot past the target.
    let phi1 = run(1.0);
    let peak1 = phi1[30..].iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
    assert!(
        peak1 < 0.2 * peak,
        "critical damping overshot: {peak1} vs low-zeta peak {peak}"
    );
}

#[test]
fn r3_translating_root_inertial_tilt_grows_with_acceleration() {
    let frames = 180;
    let run = |a: f64| -> f64 {
        let roots: Vec<[f64; 3]> = (0..frames)
            .map(|i| {
                let t = i as f64 / FS;
                [0.5 * a * t * t, 0.0, 0.0]
            })
            .collect();
        let mut chain = hang_chain(6, 0.1);
        chain.solver = Some(block(TAU * 1.5, 0.3, [0.0, -9.81, 0.0]));
        let f = frag(chain.clone());
        let animated = translated(&chain, &roots);
        let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
        // The transient window (0.5-1.5 s after onset): the
        // physical tilt is the spring deflection under the
        // pseudo-force, and it lives here. Probe finding: the
        // long-time state under perpetual acceleration is a
        // bounded constraint-projection residual (millimetre
        // scale), because the interpolated-target follower's
        // own steady-state ramp error is ~0 — the tilt decays
        // as the follow catches up. Measured means over this
        // window: -0.0105 rad at a=1, -0.0206 rad at a=2.
        out[30..90].iter().map(|fr| tip_angle(fr)).sum::<f64>() / 60.0
    };
    let phi1 = run(1.0);
    let phi2 = run(2.0);
    assert!(phi1 < -0.005, "no inertial trail at a=1: {phi1}");
    assert!(
        phi2 < phi1,
        "tilt did not grow with acceleration: {phi1} vs {phi2}"
    );
    let ratio = phi2.abs() / phi1.abs();
    assert!(
        (1.4..=2.6).contains(&ratio),
        "tilt ratio {ratio} not ~proportional to acceleration"
    );
}

#[test]
fn r3_collider_floors_sphere_and_z_capsule() {
    let mut chain = hang_chain(6, 0.1);
    chain.solver = Some(block(TAU * 2.0, 0.2, [0.0, -9.81, 0.0]));
    chain.colliders = vec![
        Collider::Sphere {
            center: [0.0, -0.55, 0.0],
            radius: 0.2,
        },
        Collider::Capsule {
            center: [0.18, -0.25, 0.0],
            radius: 0.1,
            height: 0.4,
            direction: 2,
        },
    ];
    // Start swung toward +x so the chain falls across both
    // colliders.
    let (c, s) = ((0.5f64).cos(), (0.5f64).sin());
    let positions: Vec<[f64; 3]> = chain
        .nodes
        .iter()
        .map(|n| {
            [
                n.rest[0] * c - n.rest[1] * s,
                n.rest[0] * s + n.rest[1] * c,
                0.0,
            ]
        })
        .collect();
    chain.initial_state = InitialState::Explicit {
        positions,
        velocities: vec![[0.0, 0.0, 0.0]; 6],
    };
    let f = frag(chain.clone());
    let animated = translated(&chain, &vec![[0.0, 0.0, 0.0]; 240]);
    let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
    let seg_dist = |p: [f64; 3]| -> f64 {
        // Distance to the capsule's z-axis segment.
        let z = p[2].clamp(-0.2, 0.2);
        let d = [p[0] - 0.18, p[1] + 0.25, p[2] - z];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    for (fi, frame) in out.iter().enumerate() {
        for (ni, p) in frame.iter().enumerate() {
            let d = ((p[0]).powi(2) + (p[1] + 0.55).powi(2) + p[2].powi(2)).sqrt();
            assert!(
                d >= 0.22 - 1e-6,
                "frame {fi} node {ni}: sphere floor violated: {d}"
            );
            assert!(
                seg_dist(*p) >= 0.12 - 1e-6,
                "frame {fi} node {ni}: capsule floor violated: {}",
                seg_dist(*p)
            );
        }
    }
}

#[test]
fn r3_gravity_zero_pose_field_lifts_zero_mode() {
    // The R2 record's boundary, planted as a control: with no
    // gravity field a root-only chain wanders (rotational
    // zero-mode); driven by the animated pose field the chain
    // follows with positive lag.
    let frames = 360;
    let thetas: Vec<f64> = (0..frames)
        .map(|i| 0.4 * (TAU * 0.5 * (i as f64 / FS)).sin())
        .collect();
    let mut chain = hang_chain(6, 0.1);
    chain.solver = Some(block(TAU * 0.8, 0.1, [0.0, 0.0, 0.0]));
    let f = frag(chain.clone());
    let animated = rotated_z(&chain, &thetas);
    let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
    let phi: Vec<f64> = out[60..].iter().map(|fr| tip_angle(fr)).collect();
    let (corr, lag) = position_corr_lag(&thetas[60..], &phi, FS);
    assert!(corr > 0.8, "gravity-0 follow corr {corr} too low");
    assert!(
        (0.0..=0.5).contains(&lag),
        "gravity-0 follow lag {lag} outside (0, 0.5]"
    );
}

#[test]
fn r3_held_driver_settles() {
    let frames = 240;
    let roots: Vec<[f64; 3]> = (0..frames)
        .map(|i| {
            let t = i as f64 / FS;
            if i < 60 {
                [0.2 * (TAU * t).sin(), 0.0, 0.0]
            } else {
                [0.2 * (TAU * (59.0 / FS)).sin(), 0.0, 0.0]
            }
        })
        .collect();
    let mut chain = hang_chain(6, 0.1);
    chain.solver = Some(block(TAU * 2.0, 0.2, [0.0, -9.81, 0.0]));
    let f = frag(chain.clone());
    let animated = translated(&chain, &roots);
    let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
    let dev = |fr: &Vec<[f64; 3]>, an: &Vec<[f64; 3]>| -> f64 {
        fr.iter()
            .zip(an.iter())
            .map(|(p, a)| {
                let d = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            })
            .fold(0.0f64, f64::max)
    };
    let early = (60..90)
        .map(|i| dev(&out[i], &animated[i]))
        .fold(0.0, f64::max);
    let late = (210..240)
        .map(|i| dev(&out[i], &animated[i]))
        .fold(0.0, f64::max);
    assert!(early > 0.01, "hold never excited the chain: {early}");
    assert!(
        late < 0.25 * early,
        "held chain wanders: late {late} vs early {early}"
    );
}

#[test]
fn r3_angle_restoration_converges_segment_directions() {
    // Animated pose: a progressively bent chain, held constant.
    let chain = hang_chain(6, 0.1);
    let bent: Vec<[f64; 3]> = {
        let mut pos = vec![[0.0, 0.0, 0.0]];
        let mut p = [0.0, 0.0, 0.0];
        for i in 1..6 {
            let a = 0.12 * i as f64;
            p = [p[0] + 0.1 * a.sin(), p[1] - 0.1 * a.cos(), 0.0];
            pos.push(p);
        }
        pos
    };
    let animated: Vec<Vec<[f64; 3]>> = vec![bent.clone(); 240];
    let deviation = |out: &Vec<Vec<[f64; 3]>>, fi: usize| -> f64 {
        let mut acc = 0.0;
        for i in 1..6 {
            let s = [
                out[fi][i][0] - out[fi][i - 1][0],
                out[fi][i][1] - out[fi][i - 1][1],
            ];
            let a = [bent[i][0] - bent[i - 1][0], bent[i][1] - bent[i - 1][1]];
            let ls = (s[0] * s[0] + s[1] * s[1]).sqrt();
            let la = (a[0] * a[0] + a[1] * a[1]).sqrt();
            let c = (s[0] * a[0] + s[1] * a[1]) / (ls * la);
            acc += c.clamp(-1.0, 1.0).acos();
        }
        acc / 5.0
    };
    let run = |restoration: Option<DepthCurve>| -> Vec<Vec<[f64; 3]>> {
        let mut ch = chain.clone();
        let mut b = block(TAU * 0.5, 0.3, [0.0, 0.0, 0.0]);
        b.angle_restoration = restoration;
        ch.solver = Some(b);
        ch.initial_state = InitialState::Explicit {
            positions: ch.nodes.iter().map(|n| n.rest).collect(),
            velocities: vec![[0.0, 0.0, 0.0]; 6],
        };
        let f = frag(ch.clone());
        evaluate_chain3d_chain(&f, &ch, &animated).expect("evaluates")
    };
    let with = run(Some(DepthCurve::Constant(1.0)));
    let without = run(None);
    let d_with_30 = deviation(&with, 30);
    let d_without_30 = deviation(&without, 30);
    assert!(
        d_with_30 < 0.5 * d_without_30,
        "restoration did not converge faster: {d_with_30} vs {d_without_30}"
    );
    assert!(
        deviation(&with, 239) < 0.05,
        "restoration did not converge: {}",
        deviation(&with, 239)
    );
}

#[test]
fn r3_angle_limit_binds_where_control_exceeds() {
    let frames = 240;
    let roots: Vec<[f64; 3]> = (0..frames)
        .map(|i| {
            let t = i as f64 / FS;
            [0.3 * (TAU * 1.2 * t).sin(), 0.0, 0.0]
        })
        .collect();
    let run = |limit: Option<(f64, f64)>| -> f64 {
        let mut chain = hang_chain(6, 0.1);
        let mut b = block(TAU * 2.0, 0.05, [0.0, -9.81, 0.0]);
        b.angle_limit = limit;
        chain.solver = Some(b);
        let f = frag(chain.clone());
        let animated = translated(&chain, &roots);
        let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
        out.iter()
            .flat_map(|fr| bend_angles(fr))
            .fold(0.0f64, f64::max)
    };
    let control_max = run(None);
    assert!(
        control_max > 0.25,
        "control never exceeded the limit: {control_max}"
    );
    let limited_max = run(Some((0.0, 0.2)));
    assert!(
        limited_max <= 0.2 + 1e-6,
        "angle limit did not bind: {limited_max}"
    );
}

#[test]
fn r3_determinism_twin_evaluation() {
    let frames = 120;
    let roots: Vec<[f64; 3]> = (0..frames)
        .map(|i| {
            let t = i as f64 / FS;
            [
                0.15 * (TAU * 0.7 * t).sin(),
                0.0,
                0.05 * (TAU * 1.1 * t).sin(),
            ]
        })
        .collect();
    let mut chain = hang_chain(6, 0.1);
    let mut b = block(TAU * 2.0, 0.15, [0.0, -9.81, 0.0]);
    b.angle_restoration = Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.1)]));
    b.angle_limit = Some((0.0, 0.9));
    b.motion_max_distance = Some(0.4);
    chain.solver = Some(b);
    chain.colliders = vec![Collider::Sphere {
        center: [0.0, -0.45, 0.0],
        radius: 0.15,
    }];
    let f = frag(chain.clone());
    let animated = translated(&chain, &roots);
    let a = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
    let b2 = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
    assert_eq!(a, b2, "twin evaluation diverged");
}

#[test]
fn r3_loop_reset_repeats_carry_continues() {
    // A loopable stream (two full periods in 120 frames), so
    // the carry boundary tests the solver's state threading,
    // not a discontinuity in the driver itself — the first
    // version of this control used a ramped stream whose own
    // wrap jump was the boundary step it measured.
    let frames = 120;
    let roots: Vec<[f64; 3]> = (0..frames)
        .map(|i| {
            let t = i as f64 / FS;
            [0.1 * (TAU * 1.0 * t).sin(), 0.0, 0.0]
        })
        .collect();
    let build = |mode: LoopMode| {
        let mut chain = hang_chain(6, 0.1);
        chain.solver = Some(block(TAU * 2.0, 0.2, [0.0, -9.81, 0.0]));
        chain.loop_mode = mode;
        let f = frag(chain.clone());
        let animated = translated(&chain, &roots);
        evaluate_chain3d_chain_cycles(&f, &chain, &animated, 2).expect("evaluates")
    };
    let reset = build(LoopMode::Reset);
    assert_eq!(
        reset[..frames],
        reset[frames..],
        "reset cycles must repeat exactly"
    );
    let carry = build(LoopMode::Carry);
    assert_ne!(
        carry[frames], carry[0],
        "carry must thread state across the boundary"
    );
    // Continuity: the boundary step is no larger than three
    // ordinary in-cycle steps.
    let step = |a: [f64; 3], b: [f64; 3]| -> f64 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    let tip = 5;
    let mut max_step = 0.0f64;
    for i in 1..frames {
        max_step = max_step.max(step(carry[i][tip], carry[i - 1][tip]));
    }
    let boundary = step(carry[frames][tip], carry[frames - 1][tip]);
    assert!(
        boundary <= 3.0 * max_step + 1e-12,
        "carry boundary jumped: {boundary} vs max in-cycle {max_step}"
    );
}

#[test]
fn r3_refusals_are_named() {
    // Wrong solver, both directions.
    let mut chain = hang_chain(4, 0.1);
    chain.solver = Some(block(10.0, 0.2, [0.0, -9.81, 0.0]));
    let f = frag(chain.clone());
    let err = evaluate_strand2d_chain(&f, &chain, &[[0.0, 0.0]; 4]).unwrap_err();
    assert_eq!(err.code, TG_SECM_PROFILE_UNIMPLEMENTED, "{err}");
    let err = evaluate_osc1d_chain(&f, &chain, &[0.0; 4]).unwrap_err();
    assert_eq!(err.code, TG_SECM_PROFILE_UNIMPLEMENTED, "{err}");
    let mut strand_frag = frag(chain.clone());
    strand_frag.solver_profile.id = "strand2d".into();
    let animated = translated(&chain, &[[0.0, 0.0, 0.0]; 4]);
    let err = evaluate_chain3d_chain(&strand_frag, &chain, &animated).unwrap_err();
    assert_eq!(err.code, TG_SECM_PROFILE_UNIMPLEMENTED, "{err}");
    // A pose stream frame with the wrong node count.
    let mut bad = animated.clone();
    bad[1].pop();
    let err = evaluate_chain3d_chain(&f, &chain, &bad).unwrap_err();
    assert_eq!(err.code, TG_SECM_STRUCTURE, "{err}");
    // Solver angle fields out of domain refuse at validation.
    let mut ch = hang_chain(4, 0.1);
    let mut b = block(10.0, 0.2, [0.0, 0.0, 0.0]);
    b.angle_restoration = Some(DepthCurve::Constant(1.2));
    ch.solver = Some(b);
    let doc = frag(ch).canonical_bytes();
    let err = SecondaryFragment::from_bytes(&doc).unwrap_err();
    assert_eq!(err.code, TG_SECM_RANGE, "{err}");
    let mut ch = hang_chain(4, 0.1);
    let mut b = block(10.0, 0.2, [0.0, 0.0, 0.0]);
    b.angle_limit = Some((0.5, 0.2));
    ch.solver = Some(b);
    let doc = frag(ch).canonical_bytes();
    let err = SecondaryFragment::from_bytes(&doc).unwrap_err();
    assert_eq!(err.code, TG_SECM_RANGE, "{err}");
}

#[test]
fn r3_magica_v1_converts_and_evaluates_end_to_end() {
    // Population-form authored values (the D7 modes): damping
    // 0.1, springPower 0.03, gravity 5 down, tether 0.5/0.5,
    // bending 0.5, the sample restoration curve.
    let authored = AuthoredBlock::Magica(MagicaAuthored {
        damping: DepthCurve::Constant(0.1),
        spring_power: DepthCurve::Constant(0.03),
        radius: 0.02,
        gravity_scale: 5.0,
        gravity_direction: [0.0, -1.0, 0.0],
        wind: None,
        distance: Some((0.5, 0.5)),
        bending_stiffness: Some(DepthCurve::Constant(0.5)),
        angle_restoration: Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.0973)])),
        angle_limit: Some((0.0, 0.8)),
        spring: None,
        motion_max_distance: None,
        update_mode: 10,
    });
    let mut chain = hang_chain(6, 0.1);
    chain.authored = Some(authored);
    let mut f = frag(chain.clone());
    f.conversion = Some("magica-v1".into());
    // The authored angle_limit warns as unconverted (its read
    // form does not determine the pair); evaluation proceeds.
    let report = SecondaryFragment::from_bytes(&f.canonical_bytes()).expect("validates");
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("does not convert the authored angle_limit")),
        "warnings: {:?}",
        report.warnings
    );
    let frames = 180;
    let roots: Vec<[f64; 3]> = (0..frames)
        .map(|i| {
            let t = i as f64 / FS;
            [0.12 * (TAU * 0.9 * t).sin(), 0.0, 0.0]
        })
        .collect();
    let animated = translated(&chain, &roots);
    let out = evaluate_chain3d_chain(&report.fragment, &report.fragment.chains[0], &animated)
        .expect("evaluates");
    assert_eq!(out.len(), frames);
    // The layer is dynamic, not glued to the pose field: the
    // tip leaves its animated position materially.
    let dev = out
        .iter()
        .zip(animated.iter())
        .map(|(fr, an)| {
            let tip = fr[5];
            let atip = an[5];
            ((tip[0] - atip[0]).powi(2) + (tip[1] - atip[1]).powi(2)).sqrt()
        })
        .fold(0.0f64, f64::max);
    assert!(
        dev > 0.001 && dev < 0.05,
        "tip deviation from the animated pose out of band: {dev}"
    );
    let out2 = evaluate_chain3d_chain(&report.fragment, &report.fragment.chains[0], &animated)
        .expect("evaluates");
    assert_eq!(out, out2, "converted evaluation diverged on twin run");
}

#[test]
fn r3_blend_weights_are_frame_totals_not_per_application() {
    // The corpus gate's first run, planted as a control: with
    // restoration applied per relaxation application, a
    // population-typical weight (0.2) compounded over 32
    // applications per frame into a near-total projection and
    // the tip deviation collapsed to ~0.005 rad. As per-frame
    // totals the same weight leaves material deviation, and
    // the deviation does not materially depend on the
    // fragment's iteration budget.
    let frames = 360;
    let thetas: Vec<f64> = (0..frames)
        .map(|i| 0.4 * (TAU * 0.5 * (i as f64 / FS)).sin())
        .collect();
    let run = |iterations: u32| -> f64 {
        let mut chain = hang_chain(6, 0.1);
        let mut b = block(TAU * 1.5, 0.3, [0.0, -9.81, 0.0]);
        b.angle_restoration = Some(DepthCurve::Constant(0.2));
        chain.solver = Some(b);
        let mut f = frag(chain.clone());
        f.constraint_iterations = iterations;
        let animated = rotated_z(&chain, &thetas);
        let out = evaluate_chain3d_chain(&f, &chain, &animated).expect("evaluates");
        out[120..]
            .iter()
            .zip(thetas[120..].iter())
            .map(|(fr, th)| (tip_angle(fr) - th).abs())
            .fold(0.0f64, f64::max)
    };
    let dev8 = run(8);
    let dev2 = run(2);
    // Per-application compounding would retain only
    // (1 - 0.2)^32 ~= 0.0008 of the unrestored deviation
    // (~0.3 rad here), leaving ~0.0002 rad. The frame-total
    // reading must clear that residue by an order of
    // magnitude; it measures 0.0105 rad.
    assert!(
        dev8 > 0.005,
        "restoration 0.2 as a frame total must leave material deviation: {dev8}"
    );
    let ratio = dev2 / dev8;
    assert!(
        (0.5..=2.0).contains(&ratio),
        "deviation must not hinge on the iteration budget: {dev2} vs {dev8}"
    );
}

#[test]
fn r3_solver_angle_fields_round_trip() {
    let mut chain = hang_chain(4, 0.1);
    let mut b = block(10.0, 0.3, [0.0, -9.81, 0.0]);
    b.angle_restoration = Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.0973)]));
    b.angle_limit = Some((0.0, 0.5));
    chain.solver = Some(b);
    let f = frag(chain);
    let report = SecondaryFragment::from_bytes(&f.canonical_bytes()).expect("validates");
    assert_eq!(report.fragment, f);
    assert_eq!(report.sha256, f.sha256_hex());
    assert_eq!(report.fragment.canonical_bytes(), f.canonical_bytes());
}
