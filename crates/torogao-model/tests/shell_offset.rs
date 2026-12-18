//! Fix lane A2 acceptance tests: shell() must be a true
//! constant-thickness offset, checked against analytic values
//! and against the verification battery's DSL scripts.

use torogao_model::mesh::Mesh;
use torogao_model::ops;
use torogao_model::prims::{self, Axis};
use torogao_model::tx::Session;

fn rel_err(got: f64, want: f64) -> f64 {
    (got - want).abs() / want.abs()
}

#[test]
fn shell_box_open_top_matches_exact_inset() {
    // box(0.1, 0.06, 0.04), t = 0.003, open top. The cavity is
    // the box inset by t on every side except the open top,
    // where it reaches the top face: inner dims
    // (0.1-2t) x (0.06-2t) x (0.04-t).
    let (w, d, h, t) = (0.1_f64, 0.06_f64, 0.04_f64, 0.003_f64);
    let m = Mesh::box_at([w, d, h], [0.0, 0.0, 0.0]);
    let out = ops::shell(&m, t, true).unwrap();
    let got = out.signed_volume();
    let want = w * d * h - (w - 2.0 * t) * (d - 2.0 * t) * (h - t);
    assert!(
        rel_err(got, want) < 0.02,
        "box shell volume {got:e} vs exact inset {want:e} (rel err {:.4})",
        rel_err(got, want)
    );
}

#[test]
fn shell_cyl_open_top_matches_analytic() {
    // cyl r=0.04 h=0.095 (DSL default segs), t=0.004, open top.
    // Analytic (round) value: pi*(R^2*H - r^2*(H-t)), r = R-t.
    // The 32-gon faceting error is <0.2%, inside the 2% band.
    let (r_out, h, t) = (0.04_f64, 0.095_f64, 0.004_f64);
    let m = prims::cyl(r_out, h, 32, Axis::Z).unwrap();
    let out = ops::shell(&m, t, true).unwrap();
    let got = out.signed_volume();
    let r_in = r_out - t;
    let want = std::f64::consts::PI * (r_out * r_out * h - r_in * r_in * (h - t));
    assert!(
        rel_err(got, want) < 0.02,
        "cyl shell volume {got:e} vs analytic {want:e} (rel err {:.4})",
        rel_err(got, want)
    );
}

#[test]
fn shell_inverted_cavity_is_refused_by_name() {
    // t larger than half the smallest box dimension: the
    // offset planes cross and the cavity inverts.
    let m = Mesh::box_at([0.04, 0.04, 0.04], [0.0, 0.0, 0.0]);
    let err = ops::shell(&m, 0.03, false).unwrap_err();
    let msg = format!("{err}");
    assert!(
        msg.contains("invert") || msg.contains("cavity"),
        "refusal must name the inversion, got: {msg}"
    );
}

fn run_script(src: &str, part: &str) -> f64 {
    let mut s = Session::new();
    s.eval_script(src).unwrap();
    s.document()
        .part(part)
        .unwrap_or_else(|| panic!("part {part} not bound"))
        .signed_volume()
}

#[test]
fn t1_chain_volume_in_spec_band() {
    let src = include_str!("t1_chain.sculta");
    let v = run_script(src, "part");
    assert!(
        (4.2e-5..=5.6e-5).contains(&v),
        "T1 volume {v:e} outside SPEC band 4.2e-5..5.6e-5"
    );
}

#[test]
fn t5_mug_volume_in_spec_band() {
    let src = include_str!("t5_mug.sculta");
    let v = run_script(src, "mug");
    assert!(
        (1.12e-4..=1.42e-4).contains(&v),
        "T5 mug volume {v:e} outside SPEC band 1.12e-4..1.42e-4"
    );
}
