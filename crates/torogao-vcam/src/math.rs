//! Minimal f64 vector / quaternion math for the evaluator.
//!
//! Deliberately small: only the operations the camera semantics need.
//! All operations are pure functions in fixed order; nothing here reads
//! the clock, randomness, or hash-map state.

use std::ops::{Add, Mul, Sub};

/// A 3D vector of f64. Units are the scene's world units (metres by
/// estate convention).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    pub const UP: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    /// Godot's `Vector3.BACK`: the +Z axis, a camera's backward axis.
    pub const BACK: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    /// Godot's forward axis for cameras: -Z.
    pub const FORWARD: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3 { x, y, z }
    }

    /// Component access by index (0 = x, 1 = y, 2 = z). Used by the
    /// per-axis damping and noise code so the axis loop stays explicit.
    pub fn get(self, axis: usize) -> f64 {
        match axis {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    /// Component write by index; see [`Vec3::get`].
    pub fn set(&mut self, axis: usize, value: f64) {
        match axis {
            0 => self.x = value,
            1 => self.y = value,
            _ => self.z = value,
        }
    }

    pub fn dot(self, other: Vec3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Unit vector in the same direction. A zero vector normalizes to
    /// zero (Godot's `normalized` behaviour for the zero vector), so
    /// callers that need a real direction must check the length first.
    pub fn normalized(self) -> Vec3 {
        let len = self.length();
        if len == 0.0 {
            return Vec3::ZERO;
        }
        self * (1.0 / len)
    }

    /// Linear interpolation: `self + (other - self) * t`.
    pub fn lerp(self, other: Vec3, t: f64) -> Vec3 {
        self + (other - self) * t
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, k: f64) -> Vec3 {
        Vec3::new(self.x * k, self.y * k, self.z * k)
    }
}

/// A unit quaternion (x, y, z, w). All constructors and operators here
/// keep or restore unit length; composition `a * b` applies `b` first,
/// then `a` (column-vector convention, matching Godot).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub w: f64,
}

impl Quat {
    pub const IDENTITY: Quat = Quat::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Quat {
        Quat { x, y, z, w }
    }

    pub fn from_axis_angle(axis: Vec3, angle_radians: f64) -> Quat {
        let half = angle_radians * 0.5;
        let s = half.sin();
        let a = axis.normalized();
        Quat::new(a.x * s, a.y * s, a.z * s, half.cos()).normalized()
    }

    /// Euler angles in radians, applied in Godot's YXZ order (yaw about
    /// Y, then pitch about X, then roll about Z) — the order the
    /// studied noise code's `Quaternion.from_euler` uses.
    pub fn from_euler_yxz(euler: Vec3) -> Quat {
        let qy = Quat::from_axis_angle(Vec3::UP, euler.y);
        let qx = Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), euler.x);
        let qz = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), euler.z);
        (qy * qx * qz).normalized()
    }

    /// Build the rotation whose basis columns are the given axes
    /// (x = right, y = up, z = back). The axes must be orthonormal;
    /// the caller (look-at construction) guarantees that.
    pub fn from_basis_columns(x_axis: Vec3, y_axis: Vec3, z_axis: Vec3) -> Quat {
        // Standard rotation-matrix-to-quaternion conversion, largest
        // diagonal branch first for numerical stability.
        let (m00, m01, m02) = (x_axis.x, y_axis.x, z_axis.x);
        let (m10, m11, m12) = (x_axis.y, y_axis.y, z_axis.y);
        let (m20, m21, m22) = (x_axis.z, y_axis.z, z_axis.z);
        let trace = m00 + m11 + m22;
        let q = if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Quat::new((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
        } else if m00 > m11 && m00 > m22 {
            let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
            Quat::new(0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
        } else if m11 > m22 {
            let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
            Quat::new((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
        } else {
            let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
            Quat::new((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
        };
        q.normalized()
    }

    pub fn dot(self, other: Quat) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z + self.w * other.w
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn normalized(self) -> Quat {
        let len = self.length();
        if len == 0.0 {
            return Quat::IDENTITY;
        }
        let inv = 1.0 / len;
        Quat::new(self.x * inv, self.y * inv, self.z * inv, self.w * inv)
    }

    /// Conjugate; for a unit quaternion this is the inverse.
    pub fn conjugate(self) -> Quat {
        Quat::new(-self.x, -self.y, -self.z, self.w)
    }

    pub fn inverse(self) -> Quat {
        self.conjugate().normalized()
    }

    pub fn negated(self) -> Quat {
        Quat::new(-self.x, -self.y, -self.z, -self.w)
    }

    /// Rotate a vector by this quaternion.
    pub fn rotate(self, v: Vec3) -> Vec3 {
        let qv = Vec3::new(self.x, self.y, self.z);
        let uv = qv.cross(v);
        let uuv = qv.cross(uv);
        v + (uv * self.w + uuv) * 2.0
    }

    /// The camera-back axis (+Z) under this rotation.
    pub fn basis_z(self) -> Vec3 {
        self.rotate(Vec3::BACK)
    }

    /// Spherical linear interpolation along the shortest arc, with
    /// `t` already eased by the caller. `t` is clamped to [0, 1].
    pub fn slerp(self, other: Quat, t: f64) -> Quat {
        let t = t.clamp(0.0, 1.0);
        let mut target = other;
        let mut dot = self.dot(other);
        if dot < 0.0 {
            target = other.negated();
            dot = -dot;
        }
        if dot > 0.9995 {
            // Nearly identical orientations: normalized lerp is
            // indistinguishable and avoids the sin(0) singularity.
            return Quat::new(
                self.x + (target.x - self.x) * t,
                self.y + (target.y - self.y) * t,
                self.z + (target.z - self.z) * t,
                self.w + (target.w - self.w) * t,
            )
            .normalized();
        }
        let dot = dot.clamp(-1.0, 1.0);
        let theta_total = dot.acos();
        let sin_total = theta_total.sin();
        let ratio_a = ((1.0 - t) * theta_total).sin() / sin_total;
        let ratio_b = (t * theta_total).sin() / sin_total;
        Quat::new(
            self.x * ratio_a + target.x * ratio_b,
            self.y * ratio_a + target.y * ratio_b,
            self.z * ratio_a + target.z * ratio_b,
            self.w * ratio_a + target.w * ratio_b,
        )
        .normalized()
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }
}

impl Mul for Quat {
    type Output = Quat;
    fn mul(self, other: Quat) -> Quat {
        Quat::new(
            self.w * other.x + self.x * other.w + self.y * other.z - self.z * other.y,
            self.w * other.y - self.x * other.z + self.y * other.w + self.z * other.x,
            self.w * other.z + self.x * other.y - self.y * other.x + self.z * other.w,
            self.w * other.w - self.x * other.x - self.y * other.y - self.z * other.z,
        )
    }
}

/// A camera pose: a position and an orientation. The unit of the
/// evaluator's output (plus the field of view, carried separately in
/// `ShotOutput` / `FrameOutput`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub position: Vec3,
    pub rotation: Quat,
}

impl Pose {
    pub const IDENTITY: Pose = Pose {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    };

    pub const fn new(position: Vec3, rotation: Quat) -> Pose {
        Pose { position, rotation }
    }
}

/// The look-at rotation construction from the studied design
/// (`_look_at_target_quat`): basis Z points AWAY from the aim point
/// (Godot's -Z-forward camera convention), X = up × Z, Y = Z × X.
/// Returns `None` for the degenerate configurations (aim == position,
/// or up parallel to the view axis), where the studied code keeps the
/// current rotation.
pub fn look_at_quat(position: Vec3, aim: Vec3, up: Vec3) -> Option<Quat> {
    let view = position - aim;
    if view.length() < 1e-12 {
        return None;
    }
    let z_axis = view.normalized();
    let x_raw = up.cross(z_axis);
    if x_raw.length() < 1e-12 {
        return None;
    }
    let x_axis = x_raw.normalized();
    let y_axis = z_axis.cross(x_axis);
    Some(Quat::from_basis_columns(x_axis, y_axis, z_axis))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn quat_rotate_quarter_turn_about_y() {
        let q = Quat::from_axis_angle(Vec3::UP, std::f64::consts::FRAC_PI_2);
        let v = q.rotate(Vec3::FORWARD);
        assert!(
            approx(v.x, -1.0) && approx(v.y, 0.0) && approx(v.z, 0.0),
            "{v:?}"
        );
    }

    #[test]
    fn slerp_halfway_between_identity_and_half_turn() {
        let half = Quat::from_axis_angle(Vec3::UP, std::f64::consts::PI);
        let mid = Quat::IDENTITY.slerp(half, 0.5);
        let v = mid.rotate(Vec3::FORWARD);
        assert!(approx(v.x, -1.0) && approx(v.z, 0.0), "{v:?}");
    }

    #[test]
    fn look_at_quat_points_forward_at_aim() {
        let q =
            look_at_quat(Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::UP).expect("non-degenerate");
        let fwd = q.rotate(Vec3::FORWARD);
        assert!(
            approx(fwd.x, 1.0) && approx(fwd.y, 0.0) && approx(fwd.z, 0.0),
            "{fwd:?}"
        );
    }

    #[test]
    fn look_at_quat_degenerate_returns_none() {
        assert!(look_at_quat(Vec3::ZERO, Vec3::ZERO, Vec3::UP).is_none());
        assert!(look_at_quat(Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0), Vec3::UP).is_none());
    }
}
