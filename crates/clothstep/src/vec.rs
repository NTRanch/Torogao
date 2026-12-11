//! Small fixed-size 3-vector helpers over [`Vec3`]. All operations
//! are plain f64 arithmetic in fixed component order.

use clothcontact::Vec3;

pub(crate) fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn norm(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn is_finite(a: Vec3) -> bool {
    a[0].is_finite() && a[1].is_finite() && a[2].is_finite()
}

/// Unit vector in the direction of `a`, or `fallback` when `a` is
/// (near-)zero, where the direction is undefined.
pub(crate) fn unit_or(a: Vec3, fallback: Vec3) -> Vec3 {
    let length = norm(a);
    if length > 1e-12 {
        scale(a, 1.0 / length)
    } else {
        fallback
    }
}

pub(crate) const ZERO: Vec3 = [0.0, 0.0, 0.0];
