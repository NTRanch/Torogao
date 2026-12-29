//! Port of the Python `tests/test_hips_translation.py` battery
//! (validation + adversarial halves), minus V5, which needs the real
//! ayaka estimator stage (an .npz in tools/motion-matching) — that
//! check stays with the Python battery, which the lane ran against
//! the originals; the Rust differential covers the same code path on
//! synthetic ground truth. Rest hips are a fixed synthetic value
//! here: the battery measures displacements, which are rest-invariant.

use torogao_mocap::V3;
use torogao_mocap::emit::hips_translation_diag;
use torogao_mocap::retarget::{ANK_L, ANK_R, HIP_L, HIP_R, NOSE, SHO_L, SHO_R};

const REST: V3 = [0.0, 0.95, 0.0];
const W: f64 = 1920.0;
const H: f64 = 1080.0;

fn run(img: &[Vec<[f64; 2]>], world: Option<&[Vec<V3>]>) -> (Vec<f64>, Vec<V3>, bool) {
    let (tr, diag) = hips_translation_diag(
        img,
        W,
        H,
        1.55,
        2,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        REST,
        world,
    )
    .expect("hips translation");
    let z: Vec<f64> = tr.iter().map(|t| t[2] - tr[0][2]).collect();
    (z, tr, diag.depth_fallback)
}

fn rmse(a: &[f64], b: &[f64]) -> f64 {
    (a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f64>()
        / a.len() as f64)
        .sqrt()
}

fn range(v: &[f64]) -> f64 {
    v.iter().fold(f64::NEG_INFINITY, |m, x| m.max(*x))
        - v.iter().fold(f64::INFINITY, |m, x| m.min(*x))
}

/// Pinhole subject, D: d0 -> d1 with lateral travel. Mirrors the
/// Python `synth`.
fn synth(n: usize, d0: f64, d1: f64, x_travel: f64) -> (Vec<Vec<[f64; 2]>>, Vec<f64>) {
    let mut img = vec![vec![[0.0; 2]; 33]; n];
    let mut truth = Vec::with_capacity(n);
    for (i, frame) in img.iter_mut().enumerate() {
        let t = i as f64 / (n - 1) as f64;
        let x = x_travel * t;
        let d = d0 + (d1 - d0) * t;
        truth.push(d0 - d);
        let hipx = 0.5 + x / d * (H / W);
        let hipy = 0.55;
        let torso = 0.55 / d;
        let span = 1.55 / d;
        for cell in frame.iter_mut() {
            *cell = [hipx, hipy];
        }
        for (idx, s) in [(HIP_L, 1.0), (HIP_R, -1.0)] {
            frame[idx] = [hipx + (0.09 / d) * s, hipy];
        }
        for (idx, s) in [(SHO_L, 1.0), (SHO_R, -1.0)] {
            frame[idx] = [hipx + (0.20 / d) * s, hipy - torso];
        }
        frame[NOSE] = [hipx, hipy - 0.93 * span];
        for (idx, s) in [(ANK_L, 1.0), (ANK_R, -1.0)] {
            frame[idx] = [hipx + (0.10 / d) * s, hipy + 0.07 * span];
        }
    }
    (img, truth)
}

#[test]
fn v1_exact_approach() {
    let (img, truth) = synth(90, 6.5, 4.5, 0.6);
    let (z, _, _) = run(&img, None);
    assert!(rmse(&z, &truth) <= 0.10, "rmse {}", rmse(&z, &truth));
    assert!((z[89] - truth[89]).abs() <= 0.15 && range(&z) >= 1.9);
}

#[test]
fn v4_lateral_only() {
    let (img, _) = synth(90, 5.5, 5.5, 0.6);
    let (z, tr, _) = run(&img, None);
    let x_end = tr[89][0] - tr[0][0];
    assert!((x_end - 0.6).abs() <= 0.10, "x_end {x_end}");
    assert!(range(&z) <= 0.02, "z range {}", range(&z));
}

#[test]
fn a1_in_place_no_invented_depth() {
    let (img, _) = synth(90, 5.5, 5.5, 0.0);
    let (z, _, _) = run(&img, None);
    assert!(range(&z) <= 0.02, "range {}", range(&z));
}

#[test]
fn a2_receding() {
    let (img, truth) = synth(90, 4.5, 6.5, 0.0);
    let (z, _, _) = run(&img, None);
    assert!(rmse(&z, &truth) <= 0.10 && z[89] < -1.9, "end {}", z[89]);
}

#[test]
fn a3_torso_unmeasurable_fallback() {
    let (mut img, _) = synth(90, 6.5, 4.5, 0.6);
    for f in img.iter_mut() {
        f[SHO_L] = [f64::NAN, f64::NAN];
        f[SHO_R] = [f64::NAN, f64::NAN];
    }
    let (z, tr, fallback) = run(&img, None);
    assert!(fallback, "named fallback must fire");
    assert_eq!(range(&z), 0.0);
    assert!(tr.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn a5_half_frame_dropouts_finite() {
    let (mut img, _) = synth(90, 6.5, 4.5, 0.6);
    for (i, f) in img.iter_mut().enumerate() {
        if i % 2 == 0 {
            f[SHO_L] = [f64::NAN, f64::NAN];
            f[SHO_R] = [f64::NAN, f64::NAN];
        }
    }
    let (_, tr, _) = run(&img, None);
    assert!(tr.iter().flatten().all(|v| v.is_finite()));
}
