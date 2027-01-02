//! Thorax pose-to-drive conversion: a pose sequence (world
//! positions + rotation matrices at a fixed rate) becomes the
//! 9-element thorax-frame drive vectors the model consumes —
//! linear acceleration from natural cubic splines, angular
//! velocity/acceleration from relative-rotation vectors.

use crate::SwayError;
use crate::model::GRAVITY;

/// Upper-arm angle difference in degrees that maps to `arm = 1.0`.
pub const ARM_SWING_DEG: f64 = 62.0;

/// Computes normalized arm swing in `[-1.0, 1.0]` from upper-arm angles in degrees
/// (hanging = 0, forward = positive).
pub fn arm_swing(left_deg: f64, right_deg: f64) -> f64 {
    ((left_deg - right_deg) / ARM_SWING_DEG).clamp(-1.0, 1.0)
}

/// Converts a sequence of thorax world positions and 3x3 rotation matrices (columns = left, up, forward)
/// sampled at `fps` into 9-element thorax-frame drive vectors `[fx, fy, fz, wx, wy, wz, ax, ay, az]`.
///
/// With `loop_motion`, the sequence is treated as one period of a
/// loop: 12 wrapped frames are padded on both ends before
/// differentiation and the padding is trimmed from the result,
/// so frame 0 carries the loop's true derivatives.
pub fn drive_from_poses(
    positions: &[[f64; 3]],
    rotations: &[[[f64; 3]; 3]],
    fps: f64,
    loop_motion: bool,
) -> Result<Vec<[f64; 9]>, SwayError> {
    let n = positions.len();
    if n != rotations.len() || n < 3 || !fps.is_finite() || fps <= 0.0 {
        return Err(SwayError::InvalidArgument(
            "drive_from_poses requires at least 3 frames, matching positions/rotations, and finite fps > 0"
                .to_owned(),
        ));
    }
    for p in positions {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(SwayError::InvalidArgument(
                "positions must contain only finite values".to_owned(),
            ));
        }
    }
    for r in rotations {
        if !r.iter().flatten().all(|v| v.is_finite()) {
            return Err(SwayError::InvalidArgument(
                "rotations must contain only finite values".to_owned(),
            ));
        }
    }

    if loop_motion {
        let pad: isize = 12;
        let n_i = n as isize;
        let mut padded_pos = Vec::with_capacity(n + (pad as usize) * 2);
        let mut padded_rot = Vec::with_capacity(n + (pad as usize) * 2);
        for i in -pad..(n_i + pad) {
            let idx = i.rem_euclid(n_i) as usize;
            padded_pos.push(positions[idx]);
            padded_rot.push(rotations[idx]);
        }
        let full = drive_from_poses(&padded_pos, &padded_rot, fps, false)?;
        let p = pad as usize;
        return Ok(full[p..p + n].to_vec());
    }

    let h = 1.0 / fps;
    let ax = spline_second_derivative(&positions.iter().map(|p| p[0]).collect::<Vec<_>>(), h);
    let ay = spline_second_derivative(&positions.iter().map(|p| p[1]).collect::<Vec<_>>(), h);
    let az = spline_second_derivative(&positions.iter().map(|p| p[2]).collect::<Vec<_>>(), h);

    let mut turns = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let rv = rotation_vector(&relative_rotation(&rotations[i], &rotations[i + 1]));
        turns.push([rv[0] / h, rv[1] / h, rv[2] / h]);
    }

    // Angular velocity: frame-averaged turn rates, endpoints
    // clamped to the nearest interval rate.
    let mut omega = Vec::with_capacity(n);
    omega.push(turns[0]);
    for i in 0..(turns.len() - 1) {
        omega.push([
            0.5 * (turns[i][0] + turns[i + 1][0]),
            0.5 * (turns[i][1] + turns[i + 1][1]),
            0.5 * (turns[i][2] + turns[i + 1][2]),
        ]);
    }
    omega.push(turns[turns.len() - 1]);

    // Angular acceleration: differenced turn rates, endpoints
    // duplicated.
    let mut alpha_inner = Vec::with_capacity(turns.len() - 1);
    for i in 0..(turns.len() - 1) {
        alpha_inner.push([
            (turns[i + 1][0] - turns[i][0]) / h,
            (turns[i + 1][1] - turns[i][1]) / h,
            (turns[i + 1][2] - turns[i][2]) / h,
        ]);
    }
    let mut alpha = Vec::with_capacity(n);
    alpha.push(alpha_inner[0]);
    alpha.extend_from_slice(&alpha_inner);
    alpha.push(alpha_inner[alpha_inner.len() - 1]);

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let world = [-ax[i], -ay[i] - GRAVITY, -az[i]];
        let r = &rotations[i];
        let mut drive = [0.0; 9];
        for col in 0..3 {
            drive[col] = r[0][col] * world[0] + r[1][col] * world[1] + r[2][col] * world[2];
        }
        drive[3..6].copy_from_slice(&omega[i]);
        drive[6..9].copy_from_slice(&alpha[i]);
        out.push(drive);
    }
    Ok(out)
}

/// `a^T * b` over the stored rows.
fn relative_rotation(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for (i, out_row) in out.iter_mut().enumerate() {
        for (j, cell) in out_row.iter_mut().enumerate() {
            *cell = a[0][i] * b[0][j] + a[1][i] * b[1][j] + a[2][i] * b[2][j];
        }
    }
    out
}

/// The rotation vector (axis × angle) of a rotation matrix,
/// with series handling near 0 and an axis-recovery branch
/// near π.
fn rotation_vector(r: &[[f64; 3]; 3]) -> [f64; 3] {
    let axis = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    let sine = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt() * 0.5;
    let cos_angle = ((r[0][0] + r[1][1] + r[2][2] - 1.0) * 0.5).clamp(-1.0, 1.0);
    let angle = sine.atan2(cos_angle);
    if angle < 1e-6 {
        return [0.5 * axis[0], 0.5 * axis[1], 0.5 * axis[2]];
    }
    if sine < 1e-7 {
        // Near 180 deg rotation: extract dominant axis from (R + I) / 2 and recover the other two
        // components from symmetric off-diagonal terms to avoid spurious cross-axis leakage.
        let (mut ax, mut ay, mut az) = if r[0][0] >= r[1][1] && r[0][0] >= r[2][2] {
            let x = ((r[0][0] + 1.0) * 0.5).max(0.0).sqrt();
            if x > 1e-12 {
                (
                    x,
                    (r[0][1] + r[1][0]) / (4.0 * x),
                    (r[0][2] + r[2][0]) / (4.0 * x),
                )
            } else {
                (1.0, 0.0, 0.0)
            }
        } else if r[1][1] >= r[2][2] {
            let y = ((r[1][1] + 1.0) * 0.5).max(0.0).sqrt();
            if y > 1e-12 {
                (
                    (r[0][1] + r[1][0]) / (4.0 * y),
                    y,
                    (r[1][2] + r[2][1]) / (4.0 * y),
                )
            } else {
                (0.0, 1.0, 0.0)
            }
        } else {
            let z = ((r[2][2] + 1.0) * 0.5).max(0.0).sqrt();
            if z > 1e-12 {
                (
                    (r[0][2] + r[2][0]) / (4.0 * z),
                    (r[1][2] + r[2][1]) / (4.0 * z),
                    z,
                )
            } else {
                (0.0, 0.0, 1.0)
            }
        };
        let dot_skew = ax * axis[0] + ay * axis[1] + az * axis[2];
        if dot_skew < 0.0 {
            ax = -ax;
            ay = -ay;
            az = -az;
        }
        let norm = (ax * ax + ay * ay + az * az).sqrt().max(1e-12);
        let scale = angle / norm;
        return [scale * ax, scale * ay, scale * az];
    }
    let k = angle / (2.0 * sine);
    [k * axis[0], k * axis[1], k * axis[2]]
}

/// Second derivatives of a natural cubic spline through
/// uniformly spaced samples (Thomas algorithm; end values
/// copied from their neighbours).
fn spline_second_derivative(y: &[f64], h: f64) -> Vec<f64> {
    let n = y.len();
    let mut c = vec![0.0; n];
    let mut d = vec![0.0; n];
    let h2 = h * h;
    for i in 1..(n - 1) {
        let m = 4.0 - c[i - 1];
        c[i] = 1.0 / m;
        d[i] = (6.0 * (y[i + 1] - 2.0 * y[i] + y[i - 1]) / h2 - d[i - 1]) / m;
    }
    let mut s = vec![0.0; n];
    for i in (1..(n - 1)).rev() {
        s[i] = d[i] - c[i] * s[i + 1];
    }
    s[0] = s[1];
    s[n - 1] = s[n - 2];
    s
}
