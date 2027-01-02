//! Parity and invariant gates for mammory.
//!
//! The anchor is the upstream NatuPy Python reference: the
//! expected values below are the reference outputs of the FEM
//! reduction (carried from the openoppai port's e2e evidence,
//! programme openoppai-adapt-20270101 Phase 1/2 records). The
//! estate implementation must reproduce them to 1e-12 — the
//! same bound the port itself is held to — so the mechanism,
//! not just its shape, is what landed.

use std::f64::consts::PI;

use mammory::{
    AT_REST, BreastSide, CONDITIONS, Condition, POINTS, SwayError, SwayModel, VOLUMES_ML,
    arm_swing, drive_from_poses, mesh_for_level,
};

fn assert_near(actual: f64, expected: f64, tol: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{what}: actual {actual}, expected {expected}, tol {tol}"
    );
}

#[test]
fn adult_guard_and_volume_validation() {
    assert!(matches!(
        SwayModel::new(400.0, Condition::Bra, false, BreastSide::L, 1.0, 1.0),
        Err(SwayError::NotAdult(_))
    ));
    assert!(matches!(
        SwayModel::new(450.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0),
        Err(SwayError::InvalidArgument(_))
    ));
    assert!(matches!(
        SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 2.5, 1.0),
        Err(SwayError::InvalidArgument(_))
    ));
}

#[test]
fn all_36_models_load_and_rest_step_is_finite() {
    for &vol in &VOLUMES_ML {
        for &cond_str in &CONDITIONS {
            let cond = Condition::parse(cond_str).expect("valid condition");
            let mut model = SwayModel::new(vol, cond, true, BreastSide::L, 1.0, 1.0)
                .unwrap_or_else(|e| panic!("failed loading {vol}_{cond_str}: {e}"));
            let rest = model.rest();
            assert_eq!(rest.len(), POINTS.len());
            let disp = model.step(1.0 / 60.0, AT_REST, 0.0).expect("step at rest");
            for pt in disp {
                assert!(pt.x.is_finite() && pt.y.is_finite() && pt.z.is_finite());
            }
        }
    }
}

#[test]
fn rest_is_exactly_zero() {
    // The rest invariant: AT_REST drive from a cold start must
    // produce exactly zero displacement at every step (the
    // oracle recorded the same invariant; Phase 2 record).
    let mut model =
        SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0).expect("model");
    for _ in 0..120 {
        let (disp, _) = model.step_coords(1.0 / 60.0, AT_REST, 0.0).expect("step");
        for p in disp.iter().flatten() {
            assert_eq!(*p, 0.0);
        }
    }
}

#[test]
fn double_run_is_bit_identical() {
    let drives = parity_drives();
    let run = |side: BreastSide| -> Vec<u64> {
        let mut model = SwayModel::new(400.0, Condition::Bra, true, side, 1.0, 1.0).expect("model");
        let mut bits = Vec::new();
        for _ in 0..4 {
            for (i, &d) in drives.iter().enumerate() {
                let phase = 2.0 * PI * (i as f64) / (drives.len() as f64);
                let arm = arm_swing(25.0 * phase.sin(), -25.0 * phase.sin());
                let (disp, _) = model.step_coords(1.0 / 60.0, d, arm).expect("step");
                for p in disp.iter().flatten() {
                    bits.push(p.to_bits());
                }
            }
        }
        bits
    };
    assert_eq!(run(BreastSide::L), run(BreastSide::L));
    assert_eq!(run(BreastSide::R), run(BreastSide::R));
}

/// The parity scenario pose sequence (30 frames at 60 fps),
/// shared by the drive and displacement anchors.
fn parity_drives() -> Vec<[f64; 9]> {
    let n = 30usize;
    let mut positions = Vec::with_capacity(n);
    let mut rotations = Vec::with_capacity(n);
    for i in 0..n {
        let phase = 2.0 * PI * (i as f64) / (n as f64);
        positions.push([
            0.01 * phase.sin(),
            0.04 * (2.0 * phase).sin(),
            0.015 * phase.cos(),
        ]);
        let yaw = 0.08 * phase.sin();
        let pitch = 0.04 * (2.0 * phase).cos();
        let (cy, sy) = (yaw.cos(), yaw.sin());
        let (cp, sp) = (pitch.cos(), pitch.sin());
        rotations.push([
            [cy, sy * sp, sy * cp],
            [0.0, cp, -sp],
            [-sy, cy * sp, cy * cp],
        ]);
    }
    drive_from_poses(&positions, &rotations, 60.0, true).expect("loop drives")
}

#[test]
fn drive_frame_zero_matches_upstream() {
    let n = 30usize;
    let mut positions = Vec::with_capacity(n);
    let mut rotations = Vec::with_capacity(n);
    for i in 0..n {
        let phase = 2.0 * PI * (i as f64) / (n as f64);
        positions.push([
            0.01 * phase.sin(),
            0.04 * (2.0 * phase).sin(),
            0.015 * phase.cos(),
        ]);
        let yaw = 0.08 * phase.sin();
        let pitch = 0.04 * (2.0 * phase).cos();
        let (cy, sy) = (yaw.cos(), yaw.sin());
        let (cp, sp) = (pitch.cos(), pitch.sin());
        rotations.push([
            [cy, sy * sp, sy * cp],
            [0.0, cp, -sp],
            [-sy, cy * sp, cy * cp],
        ]);
    }
    let drives_open = drive_from_poses(&positions, &rotations, 60.0, false).expect("open drives");
    let drives_loop = drive_from_poses(&positions, &rotations, 60.0, true).expect("loop drives");

    let expected_open_0 = [
        0.3295228766390899,
        0.7391279957628829,
        2.935231551681643,
        -0.207486118025542,
        0.9972458529455912,
        -0.03818414955886185,
        -22.745829452249136,
        -2.601621091952828,
        0.47881357839278105,
    ];
    for i in 0..9 {
        assert_near(
            drives_open[0][i],
            expected_open_0[i],
            1e-11,
            "drive_open[0]",
        );
    }
    let expected_loop_0 = [
        1.2760117198973298e-7,
        -9.703739359365112,
        2.7676363991889987,
        -4.163336342344337e-16,
        0.9972458529455903,
        -0.03818414955886183,
        -24.89833416306499,
        9.992007221626409e-14,
        -2.914335439641036e-15,
    ];
    for i in 0..9 {
        assert_near(
            drives_loop[0][i],
            expected_loop_0[i],
            1e-11,
            "drive_loop[0]",
        );
    }
}

#[test]
fn upstream_parity_five_cases() {
    let drives_loop = parity_drives();
    type ParityCase = (
        f64,
        Condition,
        BreastSide,
        f64,
        f64,
        [f64; 3],
        [f64; 3],
        [f64; 3],
    );
    let cases: &[ParityCase] = &[
        (
            400.0,
            Condition::Bra,
            BreastSide::L,
            1.0,
            1.0,
            [
                0.005564305859027101,
                -0.014469703300828897,
                -0.00036638578548635337,
            ],
            [
                0.0010722988838451257,
                -0.004212912308198723,
                0.001276911861746438,
            ],
            [
                0.00151784495861858,
                -0.008263502827951597,
                -0.0004136377323913996,
            ],
        ),
        (
            400.0,
            Condition::Bra,
            BreastSide::R,
            1.35,
            0.6,
            [
                -0.006612989148241318,
                -0.015479343784322813,
                -0.002596799773210879,
            ],
            [
                -0.00034001376682162704,
                -0.004620300216769437,
                0.0016537052437984162,
            ],
            [
                -0.0008241482020683538,
                -0.009093994362286093,
                -2.275200186466512e-5,
            ],
        ),
        (
            743.54,
            Condition::None,
            BreastSide::L,
            1.0,
            1.0,
            [
                0.02949655259378057,
                -0.005742400226951956,
                -0.022370787023570933,
            ],
            [
                0.005614839379369458,
                -0.004880648647421037,
                0.0015604945011438729,
            ],
            [
                0.02250471924422007,
                -0.009147848284786929,
                -0.01615649835673453,
            ],
        ),
        (
            100.0,
            Condition::Sports,
            BreastSide::L,
            1.5,
            0.5,
            [
                -0.00010627288294307475,
                -0.005650232009556785,
                0.000743556921967534,
            ],
            [
                -7.971934283548322e-5,
                -0.004504510150501371,
                0.0011961565441178871,
            ],
            [
                0.0003450108169257264,
                -0.004561929320199045,
                0.0005299852188048647,
            ],
        ),
        (
            984.55,
            Condition::Bikini,
            BreastSide::R,
            1.0,
            1.0,
            [
                -0.00982613449749603,
                -0.0037174617244568084,
                -0.007312104821902876,
            ],
            [
                -0.002653749241691588,
                -0.002023215289334035,
                0.0005417421868716325,
            ],
            [
                -0.005439728190991006,
                -0.010527938355205952,
                -0.0071133662505515685,
            ],
        ),
    ];

    let idx_t1 = POINTS.iter().position(|&p| p == "T1").unwrap();
    let idx_n3 = POINTS.iter().position(|&p| p == "N3").unwrap();
    let idx_b3 = POINTS.iter().position(|&p| p == "B3").unwrap();

    for &(vol, cond, side, soft, damp, exp_n3, exp_t1, exp_b3) in cases {
        let mut model = SwayModel::new(vol, cond, true, side, soft, damp).expect("model");
        let mut last = model.rest();
        for (i, &d) in drives_loop.iter().enumerate() {
            let phase = 2.0 * PI * (i as f64) / (drives_loop.len() as f64);
            let arm = arm_swing(25.0 * phase.sin(), -25.0 * phase.sin());
            last = model.step(1.0 / 60.0, d, arm).expect("step");
        }
        let tag = format!("{vol}_{}_{}", cond.as_str(), side.as_str());
        assert_near(last[idx_n3].x, exp_n3[0], 1e-12, &format!("{tag} N3.x"));
        assert_near(last[idx_n3].y, exp_n3[1], 1e-12, &format!("{tag} N3.y"));
        assert_near(last[idx_n3].z, exp_n3[2], 1e-12, &format!("{tag} N3.z"));
        assert_near(last[idx_t1].x, exp_t1[0], 1e-12, &format!("{tag} T1.x"));
        assert_near(last[idx_t1].y, exp_t1[1], 1e-12, &format!("{tag} T1.y"));
        assert_near(last[idx_t1].z, exp_t1[2], 1e-12, &format!("{tag} T1.z"));
        assert_near(last[idx_b3].x, exp_b3[0], 1e-12, &format!("{tag} B3.x"));
        assert_near(last[idx_b3].y, exp_b3[1], 1e-12, &format!("{tag} B3.y"));
        assert_near(last[idx_b3].z, exp_b3[2], 1e-12, &format!("{tag} B3.z"));

        let pos = model.positions(&last);
        let rest = model.rest();
        assert_near(
            pos[idx_n3].y,
            rest[idx_n3].y + last[idx_n3].y,
            1e-15,
            "positions N3.y",
        );
    }
}

#[test]
fn subdivision_interpolates_all_19_keypoints() {
    let model =
        SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0).expect("model");
    let rest = model.rest_coords();
    let disp = [5.0; 19];
    let mut sub_pos = Vec::new();
    let mut sub_disp = Vec::new();

    for (level, expected_tris) in [(0, 26), (1, 104), (2, 416), (3, 1664)] {
        let mesh = mesh_for_level(level);
        assert_eq!(mesh.triangles.len(), expected_tris);
        assert!(mesh.unique_edges.len() < mesh.triangles.len() * 3);
        mesh.evaluate_into(&rest, &disp, &mut sub_pos, &mut sub_disp);
        for i in 0..19 {
            for axis in 0..3 {
                assert_near(sub_pos[i][axis], rest[i][axis], 1e-12, "subdiv keypoint");
            }
        }
    }
}
