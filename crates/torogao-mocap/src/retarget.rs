//! Retarget BlazePose world landmarks onto the canonical 162-joint
//! hierarchy by analytic frame construction. Port of the Python
//! `mocap/retarget.py`; the method, the fixed distribution rules and
//! the named losses are unchanged (see the Python docstring, carried
//! in `tools/mocap/README.md`).

use std::collections::BTreeMap;

use crate::pose_math as pm;
use crate::rig::Rig;
use crate::{Mat3, Quat, V3};

// BlazePose landmark indices (Python constant names in comments).
pub const NOSE: usize = 0;
pub const L_EYE: usize = 2;
pub const R_EYE: usize = 5;
pub const L_EAR: usize = 7;
pub const R_EAR: usize = 8;
pub const MOUTH_L: usize = 9;
pub const MOUTH_R: usize = 10;
pub const SHO_L: usize = 11;
pub const SHO_R: usize = 12;
pub const ELB_L: usize = 13;
pub const ELB_R: usize = 14;
pub const WRI_L: usize = 15;
pub const WRI_R: usize = 16;
pub const PIN_L: usize = 17;
pub const PIN_R: usize = 18;
pub const IDX_L: usize = 19;
pub const IDX_R: usize = 20;
pub const HIP_L: usize = 23;
pub const HIP_R: usize = 24;
pub const KNE_L: usize = 25;
pub const KNE_R: usize = 26;
pub const ANK_L: usize = 27;
pub const ANK_R: usize = 28;
pub const HEE_L: usize = 29;
pub const HEE_R: usize = 30;
pub const TOE_L: usize = 31;
pub const TOE_R: usize = 32;

/// Spine distribution stops: cumulative share of the hips->chest delta.
pub const SPINE_STOPS: [(&str, f64); 3] = [
    ("mixamorig:Spine", 0.30),
    ("mixamorig:Spine1", 0.62),
    ("mixamorig:Spine2", 1.00),
];
/// Neck takes this share of the chest->head delta.
pub const NECK_SHARE: f64 = 0.45;

/// The driven joint names, in the Python `DRIVEN` order.
pub fn driven() -> Vec<String> {
    let mut out: Vec<String> = [
        "mixamorig:Hips",
        "mixamorig:Spine",
        "mixamorig:Spine1",
        "mixamorig:Spine2",
        "mixamorig:Neck",
        "mixamorig:Head",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for side in ["Left", "Right"] {
        for joint in ["Shoulder", "Arm", "ForeArm", "Hand", "UpLeg", "Leg", "Foot"] {
            out.push(format!("mixamorig:{side}{joint}"));
        }
    }
    out
}

/// BlazePose-shaped (33,3) landmark set synthesised from the rig's
/// rest pose, through the identical construction as live landmarks.
pub fn synth_rest_landmarks(rig: &Rig) -> Vec<V3> {
    let g = |name: &str| -> V3 {
        rig.rest_pos
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("rig rest pose missing joint {name}"))
    };
    let mut p = vec![[0.0; 3]; 33];
    let head = g("mixamorig:Head");
    let eye_l = g("mixamorig:LeftEye");
    let eye_r = g("mixamorig:RightEye");
    let left = pm::normalize(pm::sub(g("mixamorig:LeftArm"), g("mixamorig:RightArm")));
    let up = pm::normalize(pm::sub(g("mixamorig:Spine2"), g("mixamorig:Hips")));
    let mut fwd = pm::normalize(pm::cross(up, left));
    let eye_mid = pm::scale(pm::add(eye_l, eye_r), 0.5);
    if pm::dot(pm::sub(eye_mid, head), fwd) < 0.0 {
        fwd = pm::scale(fwd, -1.0);
    }
    p[NOSE] = pm::add(pm::add(head, pm::scale(fwd, 0.105)), pm::scale(up, 0.01));
    p[L_EYE] = eye_l;
    p[R_EYE] = eye_r;
    p[L_EAR] = pm::sub(pm::add(head, pm::scale(left, 0.085)), pm::scale(fwd, 0.005));
    p[R_EAR] = pm::sub(pm::sub(head, pm::scale(left, 0.085)), pm::scale(fwd, 0.005));
    p[MOUTH_L] = pm::add(
        pm::sub(pm::add(head, pm::scale(fwd, 0.09)), pm::scale(up, 0.05)),
        pm::scale(left, 0.028),
    );
    p[MOUTH_R] = pm::sub(
        pm::sub(pm::add(head, pm::scale(fwd, 0.09)), pm::scale(up, 0.05)),
        pm::scale(left, 0.028),
    );
    let pairs: [(usize, &str); 18] = [
        (SHO_L, "mixamorig:LeftArm"),
        (SHO_R, "mixamorig:RightArm"),
        (ELB_L, "mixamorig:LeftForeArm"),
        (ELB_R, "mixamorig:RightForeArm"),
        (WRI_L, "mixamorig:LeftHand"),
        (WRI_R, "mixamorig:RightHand"),
        (PIN_L, "mixamorig:LeftHandPinky1"),
        (PIN_R, "mixamorig:RightHandPinky1"),
        (IDX_L, "mixamorig:LeftHandIndex1"),
        (IDX_R, "mixamorig:RightHandIndex1"),
        (HIP_L, "mixamorig:LeftUpLeg"),
        (HIP_R, "mixamorig:RightUpLeg"),
        (KNE_L, "mixamorig:LeftLeg"),
        (KNE_R, "mixamorig:RightLeg"),
        (ANK_L, "mixamorig:LeftFoot"),
        (ANK_R, "mixamorig:RightFoot"),
        (TOE_L, "mixamorig:LeftToeBase"),
        (TOE_R, "mixamorig:RightToeBase"),
    ];
    for (idx, name) in pairs {
        p[idx] = g(name);
    }
    p[HEE_L] = pm::sub(
        pm::sub(g("mixamorig:LeftFoot"), pm::scale(fwd, 0.055)),
        pm::scale(up, 0.005),
    );
    p[HEE_R] = pm::sub(
        pm::sub(g("mixamorig:RightFoot"), pm::scale(fwd, 0.055)),
        pm::scale(up, 0.005),
    );
    p[21] = g("mixamorig:LeftHandThumb1");
    p[22] = g("mixamorig:RightHandThumb1");
    p[1] = eye_l;
    p[3] = eye_l;
    p[4] = eye_r;
    p[6] = eye_r;
    p
}

fn bend_normal(d1: V3, d2: V3, fallback: V3) -> V3 {
    let n = pm::cross(d1, d2);
    if pm::norm(n) < 1e-6 {
        return fallback;
    }
    pm::normalize(n)
}

/// Per-joint construction rotations for one frame of landmarks.
/// Keys are joint names, plus the `__chest__` distribution frame.
pub fn construction_frames(p: &[V3]) -> BTreeMap<String, Mat3> {
    let mid_hip = pm::scale(pm::add(p[HIP_L], p[HIP_R]), 0.5);
    let mid_sho = pm::scale(pm::add(p[SHO_L], p[SHO_R]), 0.5);
    let left_axis = pm::sub(p[HIP_L], p[HIP_R]);
    let torso_dir = pm::sub(mid_sho, mid_hip);
    let hips = pm::frame_y_along(torso_dir, left_axis);
    let torso_fwd = pm::column(hips, 2);
    let ear_mid = pm::scale(pm::add(p[L_EAR], p[R_EAR]), 0.5);
    let chest = pm::frame_y_along(pm::sub(ear_mid, mid_sho), pm::sub(p[SHO_L], p[SHO_R]));
    let eye_mid = pm::scale(pm::add(p[L_EYE], p[R_EYE]), 0.5);
    let mouth_mid = pm::scale(pm::add(p[MOUTH_L], p[MOUTH_R]), 0.5);
    let head = pm::frame_y_along(pm::sub(eye_mid, mouth_mid), pm::sub(p[NOSE], ear_mid));
    let mut out: BTreeMap<String, Mat3> = BTreeMap::new();
    out.insert("mixamorig:Hips".to_string(), hips);
    out.insert("__chest__".to_string(), chest);
    out.insert("mixamorig:Head".to_string(), head);
    // (sho, elb, wri, pin, idx, hip, kne, ank, toe) per side
    let sides: [(&str, [usize; 9]); 2] = [
        (
            "Left",
            [
                SHO_L, ELB_L, WRI_L, PIN_L, IDX_L, HIP_L, KNE_L, ANK_L, TOE_L,
            ],
        ),
        (
            "Right",
            [
                SHO_R, ELB_R, WRI_R, PIN_R, IDX_R, HIP_R, KNE_R, ANK_R, TOE_R,
            ],
        ),
    ];
    for (side, [sho, elb, wri, pin, idx, hip, kne, ank, toe]) in sides {
        let ua = pm::sub(p[elb], p[sho]);
        let fa = pm::sub(p[wri], p[elb]);
        let bn = bend_normal(ua, fa, pm::scale(torso_fwd, -1.0));
        out.insert(
            format!("mixamorig:{side}Shoulder"),
            pm::frame_y_along(ua, torso_fwd),
        );
        out.insert(format!("mixamorig:{side}Arm"), pm::frame_y_along(ua, bn));
        out.insert(
            format!("mixamorig:{side}ForeArm"),
            pm::frame_y_along(fa, bn),
        );
        let hand_dir = pm::sub(pm::scale(pm::add(p[idx], p[pin]), 0.5), p[wri]);
        let palm_ref = pm::cross(hand_dir, pm::sub(p[idx], p[pin]));
        out.insert(
            format!("mixamorig:{side}Hand"),
            pm::frame_y_along(hand_dir, palm_ref),
        );
        let th = pm::sub(p[kne], p[hip]);
        let sh = pm::sub(p[ank], p[kne]);
        let bn_leg = bend_normal(th, sh, torso_fwd);
        out.insert(
            format!("mixamorig:{side}UpLeg"),
            pm::frame_y_along(th, bn_leg),
        );
        out.insert(
            format!("mixamorig:{side}Leg"),
            pm::frame_y_along(sh, bn_leg),
        );
        out.insert(
            format!("mixamorig:{side}Foot"),
            pm::frame_y_along(pm::sub(p[toe], p[ank]), pm::column(hips, 1)),
        );
    }
    out
}

/// The retarget solver, holding the rig's rest frames and rest world
/// rotations. Mirrors the Python `Retargeter`.
pub struct Retargeter {
    rig: Rig,
    rest_frames: BTreeMap<String, Mat3>,
    a: BTreeMap<String, Mat3>,
}

impl Retargeter {
    pub fn new(rig: Rig) -> Retargeter {
        let rest_lm = synth_rest_landmarks(&rig);
        let rest_frames = construction_frames(&rest_lm);
        let a: BTreeMap<String, Mat3> = rig
            .rest_quat
            .iter()
            .map(|(name, q)| (name.clone(), pm::matrix_from_quat(*q)))
            .collect();
        Retargeter {
            rig,
            rest_frames,
            a,
        }
    }

    fn delta(&self, name: &str, frames: &BTreeMap<String, Mat3>) -> Mat3 {
        let c = frames[name];
        let cr = self.rest_frames[name];
        pm::mat_mul(c, pm::mat_transpose(cr))
    }

    /// Landmarks (33,3) -> {joint: local quaternion (x,y,z,w)}.
    pub fn solve_frame(&self, p: &[V3]) -> BTreeMap<String, Quat> {
        let f = construction_frames(p);
        let mut da: BTreeMap<String, Mat3> = BTreeMap::new();
        for name in [
            "mixamorig:Hips",
            "mixamorig:Head",
            "mixamorig:LeftShoulder",
            "mixamorig:RightShoulder",
            "mixamorig:LeftArm",
            "mixamorig:RightArm",
            "mixamorig:LeftForeArm",
            "mixamorig:RightForeArm",
            "mixamorig:LeftHand",
            "mixamorig:RightHand",
            "mixamorig:LeftUpLeg",
            "mixamorig:RightUpLeg",
            "mixamorig:LeftLeg",
            "mixamorig:RightLeg",
            "mixamorig:LeftFoot",
            "mixamorig:RightFoot",
        ] {
            let d = self.delta(name, &f);
            da.insert(name.to_string(), d);
        }
        let d_hips = da["mixamorig:Hips"];
        let d_chest = self.delta("__chest__", &f);
        let d_head = da["mixamorig:Head"];
        let q_hips = pm::quat_from_matrix(d_hips);
        let q_chest = pm::quat_from_matrix(d_chest);
        let q_head = pm::quat_from_matrix(d_head);
        for (name, stop) in SPINE_STOPS {
            let q = pm::quat_slerp(q_hips, q_chest, stop);
            da.insert(name.to_string(), pm::matrix_from_quat(q));
        }
        let q_neck = pm::quat_slerp(q_chest, q_head, NECK_SHARE);
        da.insert("mixamorig:Neck".to_string(), pm::matrix_from_quat(q_neck));
        let mut out = BTreeMap::new();
        for name in driven() {
            let a_j = self.a[&name];
            let l = if name == "mixamorig:Hips" {
                pm::mat_mul(da[&name], a_j)
            } else {
                let parent = self
                    .rig
                    .parent_of(&name)
                    .unwrap_or_else(|| panic!("driven joint {name} has no parent in the rig"));
                let parent_owned = parent.to_string();
                pm::mat_mul(
                    pm::mat_mul(
                        pm::mat_mul(
                            pm::mat_transpose(self.a[&parent_owned]),
                            pm::mat_transpose(da[&parent_owned]),
                        ),
                        da[&name],
                    ),
                    a_j,
                )
            };
            out.insert(name, pm::quat_from_matrix(l));
        }
        out
    }

    /// (frames,33,3) -> {joint: per-frame quaternions} with sign continuity.
    pub fn solve(&self, landmarks: &[Vec<V3>]) -> BTreeMap<String, Vec<Quat>> {
        let mut per: BTreeMap<String, Vec<Quat>> =
            driven().into_iter().map(|n| (n, Vec::new())).collect();
        for p in landmarks {
            let q = self.solve_frame(p);
            for (name, quat) in q {
                per.get_mut(&name).expect("driven joint present").push(quat);
            }
        }
        for v in per.values_mut() {
            pm::sign_continuity(v);
        }
        per
    }
}
