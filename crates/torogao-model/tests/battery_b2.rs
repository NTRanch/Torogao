//! Fix Lane B2 battery integration: the comparison-battery
//! scripts T2 (house), T3 (robot), T5 (mug) and flange,
//! embedded verbatim from
//! `sculta-verification-20261215/battery/sculta/`, driven
//! through the DSL as one transaction each. Before this lane
//! T2 refused on partial coincidence, T3 failed invariants on
//! the final near-tangent union, and all three scripts took
//! seconds in the T-junction resolver.

use torogao_model::mesh::check_invariants;
use torogao_model::tx::Session;

fn run(src: &str, part: &str) -> f64 {
    let mut session = Session::new();
    session
        .eval_script(src)
        .unwrap_or_else(|e| panic!("script should evaluate: {e}"));
    let mesh = session
        .document()
        .part(part)
        .unwrap_or_else(|| panic!("part {part} should exist"));
    let report = check_invariants(&mesh);
    assert!(report.ok(), "{part} invariants: {:?}", report.failures);
    mesh.signed_volume()
}

#[test]
fn battery_t2_house() {
    let src = "\
walls = box(0.12, 0.10, 0.07, at=(0, 0, 0.035))
roof = extrude2d([(-0.065, 0.0), (0.065, 0.0), (0.0, 0.045)], 0.0, 0.11) | rot(90, 0, 0) | move(0, 0.055, 0.07)
door = box(0.024, 0.03, 0.05, at=(0, -0.045, 0.025))
win1 = box(0.02, 0.03, 0.02, at=(-0.035, -0.045, 0.038))
win2 = box(0.02, 0.03, 0.02, at=(0.035, -0.045, 0.038))
chimney = box(0.018, 0.018, 0.055, at=(0.032, 0, 0.1175))
house = walls | add(roof) | add(chimney) | cut(door) | cut(win1) | cut(win2)
";
    let vol = run(src, "house");
    // Analytic: walls 0.00084 + roof prism (0.13*0.045/2*0.11)
    // + chimney, minus door/window cuts and the small
    // chimney-inside-roof overlap: approx 0.001139.
    let expected = 0.001139;
    assert!(
        (vol - expected).abs() / expected < 0.01,
        "house volume {vol} vs analytic ~{expected}"
    );
}

#[test]
fn battery_t3_robot() {
    let src = "\
leg_l = cyl(0.011, 0.05, at=(-0.018, 0, 0.025))
leg_r = cyl(0.011, 0.05, at=(0.018, 0, 0.025))
body = box(0.07, 0.045, 0.085, at=(0, 0, 0.09)) | bevel(all, 0.006, segs=2)
arm_l = cyl(0.009, 0.075, at=(-0.042, 0, 0.095))
arm_r = cyl(0.009, 0.075, at=(0.042, 0, 0.095))
head = box(0.05, 0.045, 0.045, at=(0, 0, 0.1535)) | bevel(all, 0.008, segs=2)
antenna = cyl(0.002, 0.03, at=(0, 0, 0.189))
tip = sphere(0.005, at=(0, 0, 0.206))
robot = leg_l | add(leg_r) | add(body) | add(arm_l) | add(arm_r) | add(head) | add(antenna) | add(tip)
";
    let vol = run(src, "robot");
    // Analytic sum of the parts (prism/box volumes, bevel
    // trims) minus pairwise overlaps: approx 0.000401.
    assert!(
        (0.00038..0.00042).contains(&vol),
        "robot volume {vol} outside analytic range"
    );
}

#[test]
fn battery_t5_mug() {
    let src = "\
body = cyl(0.04, 0.095, at=(0, 0, 0.0475)) | shell(0.004)
handle = torus(0.026, 0.0065, segs=48) | rot(0, 90, 0) | move(0.044, 0, 0.05)
mug = body | add(handle)
";
    let vol = run(src, "mug");
    // Analytic: true-offset shell of the 32-gon cup (outer
    // prism minus the 0.004-inset cavity) approx 0.0001068,
    // plus the torus handle (2 pi^2 R r^2) approx 0.0000217,
    // minus the small handle/body overlap: approx 0.000128.
    assert!(
        (0.00012..0.000135).contains(&vol),
        "mug volume {vol} outside analytic range"
    );
}

#[test]
fn battery_flange() {
    let src = "\
flange = box(4, 2, 0.4)
  | mat(\"brushed_steel\", color=(0.55, 0.68, 0.85), metallic=0.9, roughness=0.25)
  | cut(cyl(0.5, 1))
  | cut(cyl(0.25, 1), at=[(-1.4,-0.5,0), (-1.4,0.5,0), (1.4,-0.5,0), (1.4,0.5,0)])
section(flange, 0.0)
";
    let vol = run(src, "flange");
    // Analytic: plate 3.2 minus five 32-gon prism holes
    // through 0.4 (one r=0.5, four r=0.25):
    // prism area = 0.5 * 32 * r^2 * sin(2pi/32).
    let prism = |r: f64| 0.5 * 32.0 * r * r * (2.0 * std::f64::consts::PI / 32.0).sin();
    let expected = 3.2 - (prism(0.5) + 4.0 * prism(0.25)) * 0.4;
    assert!(
        (vol - expected).abs() / expected < 0.01,
        "flange volume {vol} vs analytic {expected}"
    );
}
