//! The F-Curve evaluator: Blender's interpolation semantics
//! over a neutral [`FCurveDoc`], at the Tier 2 band (1e-6),
//! gated against Blender-oracle evaluated samples.
//!
//! Semantics reproduced (Blender 5.3, `evaluate_fcurve`):
//! - constant extrapolation outside the keyed range (and the
//!   LINEAR extrapolation variant, extending the end
//!   segments' slopes);
//! - CONSTANT / LINEAR segments componentwise;
//! - BEZIER segments as the cubic Bézier through the keys'
//!   coordinates and handle coordinates, solved for the
//!   segment parameter at the queried frame (Newton iteration
//!   with a bisection bracket, converged far past the band).
//!   Blender's own solver stops coarser: its solved parameter
//!   deviates from the true one by up to ~6e-5 in
//!   flat-tangent regions (isolated by oracle probes whose
//!   y-polynomial is the identity), so Blender's evaluated
//!   values deviate from the true Bézier by ~2.5e-6 on gentle
//!   authored curves and up to ~5e-4 on synthetic
//!   vertical-handle extremes. This evaluator computes the
//!   true Bézier; the parity gate carries those measured
//!   Blender-side bounds by name;
//! - the ten easing families (SINE, QUAD, CUBIC, QUART,
//!   QUINT, EXPO, CIRC, BACK, BOUNCE, ELASTIC) in their
//!   EASE_IN / EASE_OUT / EASE_IN_OUT modes, with the opening
//!   key's back / amplitude / period parameters — the
//!   classic equations as Blender's `easing.c` carries them.
//!
//! Evaluation is f64 here; Blender computes in f32, so oracle
//! parity sits at the f32 rounding floor (~1e-7) wherever
//! Blender's own arithmetic is exact.

use crate::neutral::{FCurveDoc, KeyPointDoc};
use crate::{Refusal, Result};

pub const EASING_MODES: [&str; 10] = [
    "SINE", "QUAD", "CUBIC", "QUART", "QUINT", "EXPO", "CIRC", "BACK", "BOUNCE", "ELASTIC",
];

pub fn is_easing(interpolation: &str) -> bool {
    EASING_MODES.contains(&interpolation)
}

/// Evaluate one curve at an arbitrary frame.
pub fn evaluate(curve: &FCurveDoc, frame: f64) -> Result<f64> {
    if !curve.modifiers.is_empty() {
        return Err(Refusal(format!(
            "fcurve {}[{}] carries modifiers {:?} — the converter never read modifiers; \
             bake or remove them in Blender first",
            curve.data_path, curve.array_index, curve.modifiers
        )));
    }
    let points = &curve.points;
    if points.is_empty() {
        return Err(Refusal(format!(
            "fcurve {}[{}] has no keyframe points",
            curve.data_path, curve.array_index
        )));
    }
    let first = &points[0];
    let last = &points[points.len() - 1];
    if frame <= first.co[0] {
        if frame == first.co[0] || curve.extrapolation != "LINEAR" || points.len() < 2 {
            return Ok(first.co[1]);
        }
        let slope = segment_slope(&points[0], &points[1]);
        return Ok(first.co[1] + slope * (frame - first.co[0]));
    }
    if frame >= last.co[0] {
        if frame == last.co[0] || curve.extrapolation != "LINEAR" || points.len() < 2 {
            return Ok(last.co[1]);
        }
        let n = points.len();
        let slope = segment_slope(&points[n - 2], &points[n - 1]);
        return Ok(last.co[1] + slope * (frame - last.co[0]));
    }
    // Segment: the last point with co[0] <= frame.
    let mut seg = 0;
    for (i, point) in points.iter().enumerate() {
        if point.co[0] <= frame {
            seg = i;
        } else {
            break;
        }
    }
    let p0 = &points[seg];
    if frame == p0.co[0] {
        return Ok(p0.co[1]);
    }
    let p1 = &points[seg + 1];
    eval_segment(p0, p1, frame)
}

/// The slope a LINEAR-extrapolation extension uses: the end
/// segment's own slope (for a Bézier end segment, its leaving
/// handle slope, as Blender computes it).
fn segment_slope(p0: &KeyPointDoc, p1: &KeyPointDoc) -> f64 {
    let dx = p1.co[0] - p0.co[0];
    if dx == 0.0 {
        return 0.0;
    }
    match p0.interpolation.as_str() {
        "BEZIER" => {
            (p0.handle_right[1] - p0.co[1]) / (p0.handle_right[0] - p0.co[0]).max(f64::MIN_POSITIVE)
        }
        _ => (p1.co[1] - p0.co[1]) / dx,
    }
}

/// Evaluate the segment opened by `p0` at `frame`.
pub fn eval_segment(p0: &KeyPointDoc, p1: &KeyPointDoc, frame: f64) -> Result<f64> {
    let (x0, y0) = (p0.co[0], p0.co[1]);
    let (x1, y1) = (p1.co[0], p1.co[1]);
    if frame == x1 {
        // A key's value at its own frame is its value,
        // whatever the opening segment's shape says.
        return Ok(y1);
    }
    match p0.interpolation.as_str() {
        "CONSTANT" => Ok(y0),
        "LINEAR" => {
            let t = (frame - x0) / (x1 - x0);
            Ok(y0 + (y1 - y0) * t)
        }
        "BEZIER" => {
            let t = solve_bezier_t(x0, p0.handle_right[0], p1.handle_left[0], x1, frame);
            Ok(cubic_bezier(
                y0,
                p0.handle_right[1],
                p1.handle_left[1],
                y1,
                t,
            ))
        }
        mode if is_easing(mode) => {
            let t = (frame - x0) / (x1 - x0);
            let eased = ease(mode, p0, t, x1 - x0)?;
            Ok(y0 + (y1 - y0) * eased)
        }
        other => Err(Refusal(format!(
            "unhandled interpolation {other:?} on an fcurve segment"
        ))),
    }
}

fn cubic_bezier(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

/// Solve the Bézier segment parameter for `x`: Newton
/// iteration from the linear guess, kept inside a bisection
/// bracket, until the x error is far below the Tier 2 band.
fn solve_bezier_t(x0: f64, x1: f64, x2: f64, x3: f64, x: f64) -> f64 {
    if x <= x0 {
        return 0.0;
    }
    if x >= x3 {
        return 1.0;
    }
    let span = x3 - x0;
    let mut lo = 0.0f64;
    let mut hi = 1.0f64;
    let mut t = if span > 0.0 { (x - x0) / span } else { 0.5 };
    for _ in 0..64 {
        let xt = cubic_bezier(x0, x1, x2, x3, t);
        let err = xt - x;
        if err.abs() < 1e-12 {
            break;
        }
        if err > 0.0 {
            hi = t;
        } else {
            lo = t;
        }
        // Derivative of the x polynomial.
        let u = 1.0 - t;
        let d = 3.0 * u * u * (x1 - x0) + 6.0 * u * t * (x2 - x1) + 3.0 * t * t * (x3 - x2);
        let next = if d.abs() > 1e-12 {
            let cand = t - err / d;
            if cand > lo && cand < hi {
                cand
            } else {
                0.5 * (lo + hi)
            }
        } else {
            0.5 * (lo + hi)
        };
        if (next - t).abs() < 1e-13 {
            t = next;
            break;
        }
        t = next;
    }
    t
}

/// The easing families, fitted against Blender 5.3 oracle
/// samples (the lane's oracle corpus, `oracle/` in the seat
/// of record): the classic equations as Blender's `easing.c`
/// carries them, with three Blender-specific shapes the
/// oracle exposed —
/// - `AUTO` evaluates as EASE_IN (measured on SINE and QUAD);
/// - EXPO is endpoint-normalised: the raw power curve minus
///   2^-10, scaled by 1/(1 - 2^-10);
/// - ELASTIC's sine phase advances per FRAME, not per
///   normalised segment: the phase is
///   `((t - 1) * segment_frames - s) * 2pi / period`, with
///   `s = period / 4` below amplitude 1 and
///   `s = period / (2pi) * asin(1 / amplitude)` above it;
///   EASE_OUT mirrors EASE_IN's phase, and EASE_IN_OUT is
///   the composition of the two, endpoint guards included.
///   Blender's own f32 evaluation of that phase carries
///   argument-reduction noise up to ~5e-5 on long segments,
///   and its amplitude<1 form departs from the formula in
///   the last `period / 4` frames of a segment (a smooth
///   ramp to the endpoint); this f64 evaluation tracks the
///   formula itself, and the parity gate names both bounds.
fn ease(family: &str, point: &KeyPointDoc, t: f64, seg_frames: f64) -> Result<f64> {
    let mode = match point.easing.as_str() {
        // Measured per family: AUTO is EASE_IN for SINE,
        // QUAD, CUBIC, QUART, QUINT, EXPO and CIRC, and
        // EASE_OUT for BACK, BOUNCE and ELASTIC (the oracle
        // corpus fits each at the f32 floor).
        "AUTO" => {
            if matches!(family, "BACK" | "BOUNCE" | "ELASTIC") {
                EaseMode::Out
            } else {
                EaseMode::In
            }
        }
        "EASE_IN" => EaseMode::In,
        "EASE_OUT" => EaseMode::Out,
        "EASE_IN_OUT" => EaseMode::InOut,
        other => {
            return Err(Refusal(format!(
                "unhandled easing mode {other:?} on an fcurve key"
            )));
        }
    };
    let back = point.back;
    let amplitude = point.amplitude;
    let period = point.period;
    Ok(match (family, mode) {
        ("SINE", EaseMode::In) => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(),
        ("SINE", EaseMode::Out) => (t * std::f64::consts::FRAC_PI_2).sin(),
        ("SINE", EaseMode::InOut) => -0.5 * ((std::f64::consts::PI * t).cos() - 1.0),
        ("QUAD", EaseMode::In) => t * t,
        ("QUAD", EaseMode::Out) => -t * (t - 2.0),
        ("QUAD", EaseMode::InOut) => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                -2.0 * t * t + 4.0 * t - 1.0
            }
        }
        ("CUBIC", EaseMode::In) => t * t * t,
        ("CUBIC", EaseMode::Out) => (t - 1.0).powi(3) + 1.0,
        ("CUBIC", EaseMode::InOut) => {
            if t < 0.5 {
                4.0 * t * t * t
            } else {
                0.5 * (2.0 * t - 2.0).powi(3) + 1.0
            }
        }
        ("QUART", EaseMode::In) => t.powi(4),
        ("QUART", EaseMode::Out) => 1.0 - (t - 1.0).powi(4),
        ("QUART", EaseMode::InOut) => {
            if t < 0.5 {
                8.0 * t.powi(4)
            } else {
                -0.5 * (2.0 * t - 2.0).powi(4) + 1.0
            }
        }
        ("QUINT", EaseMode::In) => t.powi(5),
        ("QUINT", EaseMode::Out) => (t - 1.0).powi(5) + 1.0,
        ("QUINT", EaseMode::InOut) => {
            if t < 0.5 {
                16.0 * t.powi(5)
            } else {
                0.5 * (2.0 * t - 2.0).powi(5) + 1.0
            }
        }
        ("EXPO", EaseMode::In) => {
            if t == 0.0 {
                0.0
            } else {
                ((2.0f64).powf(10.0 * (t - 1.0)) - EXPO_FLOOR) * EXPO_SCALE
            }
        }
        ("EXPO", EaseMode::Out) => {
            if t == 1.0 {
                1.0
            } else {
                1.0 - ((2.0f64).powf(-10.0 * t) - EXPO_FLOOR) * EXPO_SCALE
            }
        }
        ("EXPO", EaseMode::InOut) => {
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else if t < 0.5 {
                0.5 * ((2.0f64).powf(20.0 * t - 10.0) - EXPO_FLOOR) * EXPO_SCALE
            } else {
                1.0 - 0.5 * ((2.0f64).powf(-20.0 * t + 10.0) - EXPO_FLOOR) * EXPO_SCALE
            }
        }
        ("CIRC", EaseMode::In) => 1.0 - (1.0 - t * t).sqrt(),
        ("CIRC", EaseMode::Out) => (1.0 - (t - 1.0) * (t - 1.0)).sqrt(),
        ("CIRC", EaseMode::InOut) => {
            if t < 0.5 {
                0.5 * (1.0 - (1.0 - 4.0 * t * t).sqrt())
            } else {
                0.5 * ((1.0 - (-2.0 * t + 2.0) * (-2.0 * t + 2.0)).sqrt() + 1.0)
            }
        }
        ("BACK", EaseMode::In) => t * t * ((back + 1.0) * t - back),
        ("BACK", EaseMode::Out) => {
            let u = t - 1.0;
            u * u * ((back + 1.0) * u + back) + 1.0
        }
        ("BACK", EaseMode::InOut) => {
            let s = back * 1.525;
            if t < 0.5 {
                0.5 * ((2.0 * t).powi(2) * ((s + 1.0) * 2.0 * t - s))
            } else {
                let u = 2.0 * t - 2.0;
                0.5 * (u * u * ((s + 1.0) * u + s) + 2.0)
            }
        }
        ("BOUNCE", EaseMode::Out) => bounce_out(t),
        ("BOUNCE", EaseMode::In) => 1.0 - bounce_out(1.0 - t),
        ("BOUNCE", EaseMode::InOut) => {
            if t < 0.5 {
                0.5 * (1.0 - bounce_out(1.0 - 2.0 * t))
            } else {
                0.5 * bounce_out(2.0 * t - 1.0) + 0.5
            }
        }
        ("ELASTIC", EaseMode::In) => elastic_in(t, amplitude, period, seg_frames),
        ("ELASTIC", EaseMode::Out) => elastic_out(t, amplitude, period, seg_frames),
        ("ELASTIC", EaseMode::InOut) => elastic_in_out(t, amplitude, period, seg_frames),
        _ => unreachable!(),
    })
}

/// EXPO's endpoint normalisation: 2^-10 and its complement
/// scale (fitted from oracle samples; Blender's easing.c
/// carries the same constants).
const EXPO_FLOOR: f64 = 0.0009765625;
const EXPO_SCALE: f64 = 1.0009775171065494;

#[derive(Clone, Copy)]
enum EaseMode {
    In,
    Out,
    InOut,
}

fn bounce_out(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let u = t - 1.5 / D;
        N * u * u + 0.75
    } else if t < 2.5 / D {
        let u = t - 2.25 / D;
        N * u * u + 0.9375
    } else {
        let u = t - 2.625 / D;
        N * u * u + 0.984375
    }
}

/// ELASTIC's phase shift, in frames: `period / 4` below
/// amplitude 1 (the amplitude itself is NOT clamped — the
/// oracle's a=0.5 envelope is 0.5 * 2^...), else
/// `period / (2pi) * asin(1 / amplitude)`.
fn elastic_shift(amplitude: f64, period: f64) -> f64 {
    if amplitude < 1.0 {
        period / 4.0
    } else {
        period / std::f64::consts::TAU * (1.0 / amplitude).asin()
    }
}

fn elastic_in(t: f64, amplitude: f64, period: f64, seg_frames: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    let s = elastic_shift(amplitude, period);
    -(amplitude
        * (2.0f64).powf(10.0 * (t - 1.0))
        * (((t - 1.0) * seg_frames - s) * std::f64::consts::TAU / period).sin())
}

fn elastic_out(t: f64, amplitude: f64, period: f64, seg_frames: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    let s = elastic_shift(amplitude, period);
    1.0 - amplitude
        * (2.0f64).powf(-10.0 * t)
        * ((t * seg_frames + s) * std::f64::consts::TAU / period).sin()
}

fn elastic_in_out(t: f64, amplitude: f64, period: f64, seg_frames: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    // A composition of the standalone functions, endpoint
    // guards included (measured: at the midpoint the OUT(0)
    // guard fires, so the value is exactly the segment
    // midpoint even for amplitude < 1, where the raw halves
    // would not meet).
    let u = 2.0 * t;
    if u < 1.0 {
        0.5 * elastic_in(u, amplitude, period, seg_frames)
    } else {
        0.5 * elastic_out(u - 1.0, amplitude, period, seg_frames) + 0.5
    }
}
