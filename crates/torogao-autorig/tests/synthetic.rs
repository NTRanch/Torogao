//! Gate battery over a synthetic proportioned humanoid built in
//! code (rings/cylinders/spheres — no estate factory involved),
//! plus the planted controls for the L-157/L-160 census gates.

use torogao_autorig::census::{census_glb_bytes, census_in_memory};
use torogao_autorig::clips::clip_min_foot_y;
use torogao_autorig::mesh::Mesh;
use torogao_autorig::skeleton::*;
use torogao_autorig::skin::{Pose, skin_all, skin_matrices};
use torogao_autorig::{AutoRigError, rig_mesh};

// ---------- synthetic humanoid builder ----------

#[allow(clippy::too_many_arguments)]
fn ring(
    pos: &mut Vec<[f32; 3]>,
    idx: &mut Vec<u32>,
    center: [f32; 3],
    u: [f32; 3],
    v: [f32; 3],
    r: f32,
    n: usize,
    prev: &mut Option<Vec<u32>>,
) {
    let mut cur = Vec::new();
    for k in 0..n {
        let a = std::f32::consts::TAU * k as f32 / n as f32;
        let p = [
            center[0] + r * (a.cos() * u[0] + a.sin() * v[0]),
            center[1] + r * (a.cos() * u[1] + a.sin() * v[1]),
            center[2] + r * (a.cos() * u[2] + a.sin() * v[2]),
        ];
        cur.push(pos.len() as u32);
        pos.push(p);
    }
    if let Some(pv) = prev.take() {
        for k in 0..n {
            let k2 = (k + 1) % n;
            idx.extend_from_slice(&[pv[k], cur[k], cur[k2], pv[k], cur[k2], pv[k2]]);
        }
    }
    *prev = Some(cur);
}

fn tube(pos: &mut Vec<[f32; 3]>, idx: &mut Vec<u32>, a: [f32; 3], b: [f32; 3], r: f32, n: usize) {
    let axis = torogao_autorig::math::norm(torogao_autorig::math::sub(b, a));
    let helper = if axis[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = torogao_autorig::math::norm([
        axis[1] * helper[2] - axis[2] * helper[1],
        axis[2] * helper[0] - axis[0] * helper[2],
        axis[0] * helper[1] - axis[1] * helper[0],
    ]);
    let v = [
        axis[1] * u[2] - axis[2] * u[1],
        axis[2] * u[0] - axis[0] * u[2],
        axis[0] * u[1] - axis[1] * u[0],
    ];
    let mut prev = None;
    for s in 0..=2 {
        let t = s as f32 / 2.0;
        let c = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        ring(pos, idx, c, u, v, r, n, &mut prev);
    }
}

fn sphere(pos: &mut Vec<[f32; 3]>, idx: &mut Vec<u32>, c: [f32; 3], r: f32) {
    let mut prev = None;
    for s in 0..=4 {
        let phi = std::f32::consts::PI * s as f32 / 4.0;
        let y = c[1] + r * phi.cos();
        let rr = (r * phi.sin()).max(0.012);
        ring(
            pos,
            idx,
            [c[0], y, c[2]],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            rr,
            12,
            &mut prev,
        );
    }
}

fn box3(pos: &mut Vec<[f32; 3]>, idx: &mut Vec<u32>, lo: [f32; 3], hi: [f32; 3]) {
    // Subdivided box (2 per edge) so bands see interior verts.
    let base = pos.len() as u32;
    for sy in 0..=2 {
        for sz in 0..=2 {
            for sx in 0..=2 {
                pos.push([
                    lo[0] + (hi[0] - lo[0]) * sx as f32 / 2.0,
                    lo[1] + (hi[1] - lo[1]) * sy as f32 / 2.0,
                    lo[2] + (hi[2] - lo[2]) * sz as f32 / 2.0,
                ]);
            }
        }
    }
    let at = |x: u32, y: u32, z: u32| base + y * 9 + z * 3 + x;
    // Only skin faces (bottom + sides + top outline) — indices over
    // the surface grid points.
    for a in 0..2 {
        for b in 0..2 {
            // bottom (y=0) and top (y=2)
            for y in [0u32, 2] {
                idx.extend_from_slice(&[
                    at(a, y, b),
                    at(a + 1, y, b),
                    at(a + 1, y, b + 1),
                    at(a, y, b),
                    at(a + 1, y, b + 1),
                    at(a, y, b + 1),
                ]);
            }
            // front (z=2) and back (z=0)
            for z in [0u32, 2] {
                idx.extend_from_slice(&[
                    at(a, b, z),
                    at(a + 1, b, z),
                    at(a + 1, b + 1, z),
                    at(a, b, z),
                    at(a + 1, b + 1, z),
                    at(a, b + 1, z),
                ]);
            }
            // sides (x=0, x=2)
            for x in [0u32, 2] {
                idx.extend_from_slice(&[
                    at(x, a, b),
                    at(x, a + 1, b),
                    at(x, a + 1, b + 1),
                    at(x, a, b),
                    at(x, a + 1, b + 1),
                    at(x, a, b + 1),
                ]);
            }
        }
    }
}

pub fn synthetic_humanoid() -> Mesh {
    let (mut pos, mut idx) = (Vec::new(), Vec::new());
    // Legs + feet
    for s in [-1.0f32, 1.0] {
        tube(
            &mut pos,
            &mut idx,
            [0.10 * s, 0.86, 0.0],
            [0.10 * s, 0.10, 0.0],
            0.068,
            12,
        );
        box3(
            &mut pos,
            &mut idx,
            [0.10 * s - 0.05, 0.0, -0.045],
            [0.10 * s + 0.05, 0.07, 0.165],
        );
    }
    // Torso: tapered rings
    let mut prev = None;
    for (y, r) in [
        (0.84f32, 0.150f32),
        (0.95, 0.155),
        (1.08, 0.135),
        (1.20, 0.150),
        (1.30, 0.165),
        (1.36, 0.120),
    ] {
        ring(
            &mut pos,
            &mut idx,
            [0.0, y, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            r,
            14,
            &mut prev,
        );
    }
    // Neck + head
    tube(
        &mut pos,
        &mut idx,
        [0.0, 1.36, 0.0],
        [0.0, 1.46, 0.0],
        0.05,
        10,
    );
    sphere(&mut pos, &mut idx, [0.0, 1.575, 0.0], 0.115);
    // Arms: shoulder -> elbow -> wrist, slight A-pose; hand sphere.
    for s in [-1.0f32, 1.0] {
        let sh = [0.185 * s, 1.325, 0.0];
        let el = [0.295 * s, 1.06, 0.01];
        let wr = [0.375 * s, 0.815, 0.02];
        tube(&mut pos, &mut idx, sh, el, 0.052, 10);
        tube(&mut pos, &mut idx, el, wr, 0.044, 10);
        sphere(&mut pos, &mut idx, [0.40 * s, 0.765, 0.025], 0.048);
    }
    Mesh {
        positions: pos,
        indices: idx,
    }
}

// ---------- tests ----------

#[test]
fn placement_on_synthetic_humanoid() {
    let rigged = rig_mesh(&synthetic_humanoid()).expect("synthetic humanoid must rig");
    let sk = &rigged.skeleton;
    assert!((sk.hip_y - 0.84).abs() < 0.10, "hip_y {}", sk.hip_y);
    assert!((sk.neck_y - 1.41).abs() < 0.10, "neck_y {}", sk.neck_y);
    assert!(
        sk.joints[L_HAND][0] < -0.28,
        "left hand {:?}",
        sk.joints[L_HAND]
    );
    assert!(
        sk.joints[R_HAND][0] > 0.28,
        "right hand {:?}",
        sk.joints[R_HAND]
    );
    assert!(sk.joints[HEAD][1] > sk.neck_y, "head above neck");
    assert!(
        sk.joints[L_TOES][2] > sk.joints[L_FOOT][2],
        "toes forward of foot"
    );
    // Grounded + normalized: min y == 0, height == 1.68.
    let (lo, hi) = rigged.mesh.bounds();
    assert!(lo[1].abs() < 1e-5, "min y {}", lo[1]);
    assert!(
        ((hi[1] - lo[1]) - TARGET_HEIGHT).abs() < 1e-4,
        "height {}",
        hi[1] - lo[1]
    );
}

#[test]
fn weight_census_full_coverage_and_hand_mass() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    let c = census_in_memory(&rigged.skin, rigged.mesh.positions.len());
    assert_eq!(c.zero_weight_vertices, 0);
    assert_eq!(c.bad_sum_vertices, 0);
    let (hl, hr) = c.hand_masses();
    assert!(hl > 0.0 && hr > 0.0, "hand masses {hl} {hr}");
    c.assert_gate().expect("census gate");
}

#[test]
fn planted_zero_weight_vertex_is_caught() {
    // L-157 (1) control: plant the exact failure (a vertex weighted
    // to nothing) and prove the census counts it.
    let mut rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    rigged.skin.weights[7] = [0.0; 4];
    let c = census_in_memory(&rigged.skin, rigged.mesh.positions.len());
    assert_eq!(
        c.zero_weight_vertices, 1,
        "planted zero-weight vertex must be counted"
    );
    assert!(c.assert_gate().is_err());
}

#[test]
fn pose_battery_bounded_and_local() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    let sk = &rigged.skeleton;
    // Locality (the L-157 (2) structural check): every influencing
    // bone's capsule must pass near the vertex it weights.
    for i in 0..rigged.mesh.positions.len() {
        for k in 0..4 {
            if rigged.skin.weights[i][k] > 0.01 {
                let b = rigged.skin.joints[i][k] as usize;
                let d = torogao_autorig::math::segment_distance(
                    rigged.mesh.positions[i],
                    sk.joints[b],
                    sk.segment_end[b],
                );
                assert!(
                    d < 0.35,
                    "vertex {i} weighted by far bone {} at {d:.3} m",
                    BONE_NAMES[b]
                );
            }
        }
    }
    // Battery: rotate each deform joint ±30° about X and Z, one at
    // a time; output finite and displacement bounded.
    for b in 1..22 {
        for axis in [[1.0f32, 0.0, 0.0], [0.0, 0.0, 1.0]] {
            for sign in [1.0f32, -1.0] {
                let mut pose = Pose::rest(22);
                pose.rotations[b] =
                    torogao_autorig::math::Quat::axis_angle(axis, sign * 30.0f32.to_radians());
                let mats = skin_matrices(sk, &pose);
                let out = skin_all(&mats, &rigged.skin, &rigged.mesh.positions);
                for (i, p) in out.iter().enumerate() {
                    assert!(p.iter().all(|x| x.is_finite()), "non-finite at vertex {i}");
                    let d = torogao_autorig::math::len(torogao_autorig::math::sub(
                        *p,
                        rigged.mesh.positions[i],
                    ));
                    assert!(
                        d < 1.2,
                        "vertex {i} displaced {d:.3} m by bone {}",
                        BONE_NAMES[b]
                    );
                }
            }
        }
    }
}

#[test]
fn clips_certify_ground_contact() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    assert_eq!(rigged.clips.len(), 3);
    for clip in &rigged.clips {
        let min_y = clip_min_foot_y(clip, &rigged.skeleton, &rigged.skin, &rigged.mesh.positions);
        assert!(min_y >= -1e-4, "clip {} min foot y {min_y}", clip.name);
    }
}

#[test]
fn determinism_twin_run_byte_identical() {
    let mesh = synthetic_humanoid();
    let (_, a) = torogao_autorig::rig_file_bytes(&mesh).unwrap();
    let (_, b) = torogao_autorig::rig_file_bytes(&mesh).unwrap();
    assert_eq!(a, b, "twin runs must be byte-identical");
    // Exported census (L-160 pair of signals) on the twin output.
    let c = census_glb_bytes(&a).unwrap();
    assert_eq!(c.joint_names.len(), 22);
    c.assert_gate().expect("exported census gate");
}

#[test]
fn unsegmentable_input_fails_closed() {
    // A lone sphere: no legs, no arms — must refuse by name.
    let (mut pos, mut idx) = (Vec::new(), Vec::new());
    sphere(&mut pos, &mut idx, [0.0, 0.5, 0.0], 0.5);
    // Pad past the 100-vertex floor with a denser sphere cloud.
    for k in 0..6 {
        sphere(&mut pos, &mut idx, [0.0, 0.5, 0.0], 0.5 - 0.01 * k as f32);
    }
    let mesh = Mesh {
        positions: pos,
        indices: idx,
    };
    match rig_mesh(&mesh) {
        Err(AutoRigError::Unsegmentable(reason)) => {
            assert!(!reason.is_empty());
        }
        Err(e) => panic!("wrong error: {e}"),
        Ok(_) => panic!("sphere must not rig"),
    }
}

#[test]
fn obj_input_rigs() {
    let mesh = synthetic_humanoid();
    let mut text = String::new();
    for p in &mesh.positions {
        text.push_str(&format!("v {} {} {}\n", p[0], p[1], p[2]));
    }
    for t in mesh.indices.chunks_exact(3) {
        text.push_str(&format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1));
    }
    let parsed = torogao_autorig::mesh::parse_obj(&text).unwrap();
    rig_mesh(&parsed).expect("OBJ-parsed humanoid must rig");
}
