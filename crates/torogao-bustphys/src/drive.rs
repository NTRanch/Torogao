//! Torso drive: the simulation runs in the torso (non-inertial) frame.
//! Anchor points are fixed in this frame; the drive supplies the frame's
//! rotation, angular velocity / acceleration, origin acceleration, and
//! gravity expressed in frame coordinates. All functions are analytic
//! (or fixed-step differences of analytic functions), so a run is a pure
//! function of (spec, t) — no wall clock, no accumulated state.
//!
//! The `run` row is the census'd kinematics (thorax yaw 12.4 deg, roll
//! 5.7 deg, pitch 6.7 deg, vertical rise 100 mm, pivot depth 0.30 m,
//! contact 0.265 s, step 0.36 s). Other rows are scaled from it and are
//! class `assumption` in the census discipline; only `run` and the jump
//! residual carry published parity targets.

use crate::spec::Drive;

pub const GRAVITY: f64 = 9.81;

/// A named move's kinematics. Angles are amplitudes in degrees.
#[derive(Debug, Clone, Copy)]
pub struct MoveDef {
    pub bounce_amp_m: f64,
    pub step_s: f64,
    pub stride_s: f64,
    pub yaw_deg: f64,
    pub roll_deg: f64,
    pub pitch_deg: f64,
    pub pitch_offset_deg: f64,
    pub lateral_amp_m: f64,
}

pub fn move_table(name: &str) -> Option<MoveDef> {
    let m = match name {
        "run" => MoveDef {
            bounce_amp_m: 0.050,
            step_s: 0.36,
            stride_s: 0.72,
            yaw_deg: 12.4,
            roll_deg: 5.7,
            pitch_deg: 6.7,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        "walk" => MoveDef {
            bounce_amp_m: 0.020,
            step_s: 0.55,
            stride_s: 1.10,
            yaw_deg: 8.0,
            roll_deg: 4.0,
            pitch_deg: 4.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        "jog" => MoveDef {
            bounce_amp_m: 0.040,
            step_s: 0.40,
            stride_s: 0.80,
            yaw_deg: 11.0,
            roll_deg: 5.0,
            pitch_deg: 6.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        "fast_run" => MoveDef {
            bounce_amp_m: 0.055,
            step_s: 0.32,
            stride_s: 0.64,
            yaw_deg: 13.0,
            roll_deg: 6.0,
            pitch_deg: 7.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        "jump" => MoveDef {
            bounce_amp_m: 0.150,
            step_s: 1.10,
            stride_s: 1.10,
            yaw_deg: 2.0,
            roll_deg: 2.0,
            pitch_deg: 3.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        "stairs_up" => MoveDef {
            bounce_amp_m: 0.025,
            step_s: 0.60,
            stride_s: 1.20,
            yaw_deg: 6.0,
            roll_deg: 3.0,
            pitch_deg: 5.0,
            pitch_offset_deg: 10.0,
            lateral_amp_m: 0.0,
        },
        "stairs_down" => MoveDef {
            bounce_amp_m: 0.025,
            step_s: 0.55,
            stride_s: 1.10,
            yaw_deg: 6.0,
            roll_deg: 3.0,
            pitch_deg: 4.0,
            pitch_offset_deg: 6.0,
            lateral_amp_m: 0.0,
        },
        "cutting" => MoveDef {
            bounce_amp_m: 0.030,
            step_s: 0.45,
            stride_s: 0.90,
            yaw_deg: 18.0,
            roll_deg: 8.0,
            pitch_deg: 5.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.060,
        },
        "bent_over" => MoveDef {
            bounce_amp_m: 0.015,
            step_s: 0.60,
            stride_s: 1.20,
            yaw_deg: 5.0,
            roll_deg: 2.0,
            pitch_deg: 3.0,
            pitch_offset_deg: 35.0,
            lateral_amp_m: 0.0,
        },
        "quick_steps" => MoveDef {
            bounce_amp_m: 0.015,
            step_s: 0.25,
            stride_s: 0.50,
            yaw_deg: 9.0,
            roll_deg: 4.0,
            pitch_deg: 4.0,
            pitch_offset_deg: 0.0,
            lateral_amp_m: 0.0,
        },
        _ => return None,
    };
    Some(m)
}

/// Torso-frame kinematics at time t.
#[derive(Debug, Clone, Copy)]
pub struct TorsoKin {
    /// Gravity in torso-frame coordinates, m/s^2.
    pub gravity: [f64; 3],
    /// Angular velocity in torso-frame coordinates, rad/s.
    pub omega: [f64; 3],
    /// Angular acceleration in torso-frame coordinates, rad/s^2.
    pub alpha: [f64; 3],
    /// Frame-origin acceleration in torso-frame coordinates, m/s^2.
    pub origin_accel: [f64; 3],
}

impl TorsoKin {
    pub fn still() -> Self {
        TorsoKin {
            gravity: [0.0, -GRAVITY, 0.0],
            omega: [0.0; 3],
            alpha: [0.0; 3],
            origin_accel: [0.0; 3],
        }
    }
}

fn rot_matrix(yaw: f64, roll: f64, pitch: f64) -> [[f64; 3]; 3] {
    // R = Ry(yaw) * Rx(roll) * Rz(pitch); maps torso-frame to world.
    let (sy, cy) = yaw.sin_cos();
    let (sr, cr) = roll.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [
        [cy * cp + sy * sr * sp, -cy * sp + sy * sr * cp, sy * cr],
        [cr * sp, cr * cp, -sr],
        [-sy * cp + cy * sr * sp, sy * sp + cy * sr * cp, cy * cr],
    ]
}

fn gravity_in_frame(yaw: f64, roll: f64, pitch: f64) -> [f64; 3] {
    let r = rot_matrix(yaw, roll, pitch);
    // g_torso = R^T * (0, -g, 0) = -g * (row 1 of R transposed) = -g * R[1][..] as a column pick:
    // (R^T v)_i = sum_j R[j][i] v_j, v = (0,-g,0) -> -g * R[1][i].
    [-GRAVITY * r[1][0], -GRAVITY * r[1][1], -GRAVITY * r[1][2]]
        .map(|x| if x == 0.0 { 0.0 } else { x })
}

/// Euler pose (yaw, roll, pitch; rad) and origin position (m) for a
/// named move at time t, plus their first and second time derivatives.
fn move_pose(m: &MoveDef, t: f64) -> ([f64; 3], [f64; 3], [f64; 3], [f64; 3], [f64; 3]) {
    let wb = std::f64::consts::TAU / m.step_s; // bounce (per step)
    let wr = std::f64::consts::TAU / m.stride_s; // rotation (per stride)
    let d = std::f64::consts::PI / 180.0;
    let yaw = m.yaw_deg * d * (wr * t).sin();
    let roll = m.roll_deg * d * (wr * t + std::f64::consts::FRAC_PI_2).sin();
    let pitch = m.pitch_offset_deg * d + m.pitch_deg * d * (wr * t).sin();
    let euler = [yaw, roll, pitch];
    let euler_rate = [
        m.yaw_deg * d * wr * (wr * t).cos(),
        m.roll_deg * d * wr * (wr * t + std::f64::consts::FRAC_PI_2).cos(),
        m.pitch_deg * d * wr * (wr * t).cos(),
    ];
    let euler_acc = [
        -m.yaw_deg * d * wr * wr * (wr * t).sin(),
        -m.roll_deg * d * wr * wr * (wr * t + std::f64::consts::FRAC_PI_2).sin(),
        -m.pitch_deg * d * wr * wr * (wr * t).sin(),
    ];
    let pos = [
        m.lateral_amp_m * (wr * t).sin(),
        m.bounce_amp_m * (wb * t).sin(),
        0.0,
    ];
    let acc = [
        -m.lateral_amp_m * wr * wr * (wr * t).sin(),
        -m.bounce_amp_m * wb * wb * (wb * t).sin(),
        0.0,
    ];
    (euler, euler_rate, euler_acc, pos, acc)
}

fn kin_from_pose(
    euler: [f64; 3],
    rate: [f64; 3],
    acc_e: [f64; 3],
    origin_acc_world: [f64; 3],
) -> TorsoKin {
    let gravity = gravity_in_frame(euler[0], euler[1], euler[2]);
    let r = rot_matrix(euler[0], euler[1], euler[2]);
    // origin accel into torso frame: (R^T a)_i = sum_j R[j][i] a_j
    let origin_accel = [
        r[0][0] * origin_acc_world[0]
            + r[1][0] * origin_acc_world[1]
            + r[2][0] * origin_acc_world[2],
        r[0][1] * origin_acc_world[0]
            + r[1][1] * origin_acc_world[1]
            + r[2][1] * origin_acc_world[2],
        r[0][2] * origin_acc_world[0]
            + r[1][2] * origin_acc_world[1]
            + r[2][2] * origin_acc_world[2],
    ];
    // Small-angle body-frame angular velocity: rates about (x=roll, y=yaw, z=pitch).
    TorsoKin {
        gravity,
        omega: [rate[1], rate[0], rate[2]],
        alpha: [acc_e[1], acc_e[0], acc_e[2]],
        origin_accel,
    }
}

/// Kinematics for any drive at time t. DropTest holds the still pose.
pub fn kinematics(drive: &Drive, t: f64) -> TorsoKin {
    match drive {
        Drive::Still | Drive::DropTest { .. } => TorsoKin::still(),
        Drive::Move { name } => {
            let m = move_table(name).expect("validated move name");
            let (euler, rate, acc_e, _pos, acc) = move_pose(&m, t);
            kin_from_pose(euler, rate, acc_e, acc)
        }
        Drive::Keyframes { keys } => {
            let pose = |tt: f64| keyframe_pose(keys, tt);
            let (pos, euler) = pose(t);
            let h = 1e-3;
            let (pos_p, euler_p) = pose(t + h);
            let (pos_m, euler_m) = pose(t - h);
            let rate = [
                (euler_p[0] - euler_m[0]) / (2.0 * h),
                (euler_p[1] - euler_m[1]) / (2.0 * h),
                (euler_p[2] - euler_m[2]) / (2.0 * h),
            ];
            let acc_e = [
                (euler_p[0] - 2.0 * euler[0] + euler_m[0]) / (h * h),
                (euler_p[1] - 2.0 * euler[1] + euler_m[1]) / (h * h),
                (euler_p[2] - 2.0 * euler[2] + euler_m[2]) / (h * h),
            ];
            let acc = [
                (pos_p[0] - 2.0 * pos[0] + pos_m[0]) / (h * h),
                (pos_p[1] - 2.0 * pos[1] + pos_m[1]) / (h * h),
                (pos_p[2] - 2.0 * pos[2] + pos_m[2]) / (h * h),
            ];
            kin_from_pose(euler, rate, acc_e, acc)
        }
    }
}

/// Cosine-eased interpolation of keyframed pose; euler returned in rad
/// as [yaw, roll, pitch], pos in m.
fn keyframe_pose(keys: &[crate::spec::KeyFrame], t: f64) -> ([f64; 3], [f64; 3]) {
    let d = std::f64::consts::PI / 180.0;
    let conv = |k: &crate::spec::KeyFrame| {
        (
            k.pos,
            [k.euler_deg[0] * d, k.euler_deg[1] * d, k.euler_deg[2] * d],
        )
    };
    if t <= keys[0].t {
        return conv(&keys[0]);
    }
    for w in keys.windows(2) {
        if t <= w[1].t {
            let u = (t - w[0].t) / (w[1].t - w[0].t);
            let s = 0.5 - 0.5 * (std::f64::consts::PI * u).cos();
            let (p0, e0) = conv(&w[0]);
            let (p1, e1) = conv(&w[1]);
            return (
                [
                    p0[0] + (p1[0] - p0[0]) * s,
                    p0[1] + (p1[1] - p0[1]) * s,
                    p0[2] + (p1[2] - p0[2]) * s,
                ],
                [
                    e0[0] + (e1[0] - e0[0]) * s,
                    e0[1] + (e1[1] - e0[1]) * s,
                    e0[2] + (e1[2] - e0[2]) * s,
                ],
            );
        }
    }
    conv(&keys[keys.len() - 1])
}
