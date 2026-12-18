//! The `torogao-motion-clip/2` evaluator of record: a
//! bounded parser plus the frame sampler every consumer of a
//! frozen /2 clip shares (game shells, the glTF exporter, the
//! lumen SFW sibling engine). The /2 validator and freeze
//! pipeline live in [`crate::motion_clip`]; this module is the
//! evaluation half that crate never carried — at the canon pin
//! the in-tree `torogao-motion-clip` crate speaks the /1
//! dialect only, so the trial viewer's own reader
//! (`crates/torogao-trial-ui/src/clip2.rs`) was the /2
//! evaluator of record and delivery lanes had to vendor it
//! line-for-line.
//!
//! This module is a port of that viewer module (canon pin
//! `a4581613`), and its semantics are IDENTICAL to the source,
//! not improved:
//!
//! - the segment's interpolation mode is the segment-START
//!   key's `interp`;
//! - cubic segments are Hermite over the keys' tangents,
//!   which are derivatives with respect to frames (the start
//!   key's out-tangent and the end key's in-tangent; a missing
//!   or mis-sized tangent reads as zeros);
//! - quaternion Hermite results are renormalized;
//! - linear quaternion segments slerp along the short arc;
//! - `step` holds the segment-start value, and outside the
//!   keyed span the end values hold;
//! - an `interp` string the frozen clips do not show falls
//!   back to the linear reading (the source module's stated
//!   behaviour: the census reports the modes present, so an
//!   unknown mode is visible, never silent).
//!
//! The deliberate differences from the source are the error
//! surface and the loop semantics. Refusals are this crate's
//! typed errors (`TG-CLIP-EVAL-*` codes) instead of the
//! viewer's `TrialError`, one code per refusal condition, in
//! the source's check order. And where the source reader
//! requires a `loop` object — refusing the spec-valid
//! `loop: null` documents the validator accepts — this
//! evaluator, by Owner ruling (2026-11-30), accepts `null`
//! (or an absent `loop`) as a non-looping clip: the playhead
//! clamps into the clip range and holds at its end
//! (play-once, clamp-and-hold), matching the validator,
//! FORMATS.md, and the lumen SFW sibling's evaluator. A
//! present loop object must name a non-empty sub-range of
//! the clip range. The trial viewer keeps its own copy of
//! the evaluator until a later adoption ruling; nothing in
//! the viewer changes here.
//!
//! A second deliberate difference: where the source reader
//! accepts only joint and parameter targets, this
//! evaluator — by Owner ruling (2026-11-30) — accepts
//! `morph` as the third kind the validator and FORMATS.md
//! specify. A morph target's scalar `weight` evaluates
//! through the same interpolation as a parameter `value`
//! and is emitted under its target name. The viewer's
//! copy still refuses morph documents; the golden pins
//! for the two morph goldens (fac, pose) were agreed with
//! the viewer reader carrying the same minimal morph
//! change.
//!
//! A third deliberate difference, under the same day's
//! Decision 23: this evaluator accepts `part_set` as the
//! fourth kind. A part-set channel's keys carry set
//! NAMES, not numbers; the channel is sampled by key
//! lookup on the resolved frame (the last key at or
//! before it; the end keys hold) and its sampled output
//! is carried as a name map alongside the numeric pose
//! output — never folded into it, whose consumers are
//! entitled to assume numbers. A reader that does not
//! know the kind refuses the whole clip, as it refuses
//! every unknown kind: a skipped part-set channel would
//! play the wrong parts and call it the clip.
//!
//! A fourth consumption, wired 2026-12-01: the `exposure`
//! section. The parser stages the section raw (as it does
//! the `loop` field) and reads it through
//! [`crate::motion_clip_exposure`] once the range is
//! known, so a malformed section refuses here with the
//! census's own `TG-CLIP-EXPOSURE-*` code and a sound one
//! rides the parsed clip as [`Clip2::exposure`], resolved
//! by [`Clip2::exposure_selections`]. The validator runs
//! the same census as one of its own checks; the two
//! surfaces share the module, not a re-implementation.
//!
//! A fifth consumption, wired 2026-12-07: the `surface`
//! residual layer. The parser stages the section raw and
//! reads it through [`crate::motion_clip_surface`] once
//! the range and the channels are known (the census needs
//! the clip's rotation joints), so a malformed layer
//! refuses here with the census's own
//! `TG-CLIP-SURFACE-*` code and a sound one rides the
//! parsed clip as [`Clip2::surface`]. The validator runs
//! the same census as one of its own checks.
//!
//! The quaternion arithmetic is replicated
//! operation-for-operation from `torogao-render3d`'s
//! `math::Quat` (the source module's dependency for `slerp`
//! and `normalized`): this crate is the format layer and does
//! not depend on the renderer.

use serde::Deserialize;

use crate::error::{FormatResult, TorogaoError};
use crate::limits::{
    CLIP_EVAL_BYTES_MAX, CLIP_EVAL_CHANNELS_MAX, CLIP_EVAL_COMPONENTS_MAX,
    CLIP_EVAL_KEYS_TOTAL_MAX, CLIP_NAME_BYTES_MAX,
};
use crate::motion_clip::MOTION_CLIP_FORMAT;
use crate::motion_clip_events::{ClipEvent, events_from_section};
use crate::motion_clip_surface::{SurfaceLayer, surface_from_section};
use crate::motion_clip_exposure::{
    ExposureTrack, resolve as exposure_resolve, tracks_from_section,
};

/// The motion-clip evaluator's typed error (the crate error).
pub type ClipEvalError = TorogaoError;
/// The motion-clip evaluator's result type.
pub type ClipEvalResult<T> = FormatResult<T>;

fn refuse<T>(code: &str, message: impl Into<String>) -> ClipEvalResult<T> {
    Err(TorogaoError::new(code, message))
}

/// A rational rate (`rate.num / rate.den` frames per second).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// Numerator.
    pub num: u32,
    /// Denominator (never zero in a parsed clip).
    pub den: u32,
}

impl Rate {
    /// Frames per second as a float (display + transport).
    #[must_use]
    pub fn fps(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }
}

/// An inclusive frame range (`range` or `loop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRange {
    /// First frame.
    pub start: i64,
    /// Last frame.
    pub end: i64,
}

/// What a channel drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A skeleton joint (node) of the rig.
    Joint,
    /// A morph target (blendshape) of the rig.
    Morph,
    /// A scalar grammar parameter.
    Parameter,
    /// A part-set collection of the rig.
    PartSet,
}

/// One channel's target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Joint, morph, parameter, or part-set.
    pub kind: TargetKind,
    /// Joint node name, morph target name, parameter name,
    /// or part-set collection name.
    pub name: String,
    /// `rotation` | `translation` | `scale` | `weight` | `value` | `set`.
    pub property: String,
}

/// One key: a value at a frame, with the interpolation mode
/// that governs the segment STARTING at this key.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Frame the key sits on.
    pub frame: i64,
    /// `step` | `linear` | `cubic` (segment-start semantics).
    pub interp: String,
    /// Value components (1 scalar, 3 translation, 4 quat).
    pub value: Vec<f64>,
    /// Hermite in-tangent, per component, when present.
    pub in_tangent: Option<Vec<f64>>,
    /// Hermite out-tangent, per component, when present.
    pub out_tangent: Option<Vec<f64>>,
}

/// One channel of a /2 clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// What the channel drives.
    pub target: Target,
    /// Keys in ascending frame order (parse enforces this).
    pub keys: Vec<Key>,
}

impl Channel {
    /// Number of value components per key.
    #[must_use]
    pub fn components(&self) -> usize {
        self.keys.first().map_or(0, |k| k.value.len())
    }

    /// Per-component `[min, max]` over the key values.
    #[must_use]
    pub fn key_range(&self) -> Vec<(f64, f64)> {
        let n = self.components();
        let mut out = vec![(f64::INFINITY, f64::NEG_INFINITY); n];
        for key in &self.keys {
            for (i, v) in key.value.iter().enumerate() {
                out[i].0 = out[i].0.min(*v);
                out[i].1 = out[i].1.max(*v);
            }
        }
        out
    }

    /// Evaluate the channel at a fractional frame.
    ///
    /// Segment semantics per the module docs. Outside the
    /// keyed span the end values hold.
    #[must_use]
    pub fn sample(&self, t: f64) -> Vec<f64> {
        let keys = &self.keys;
        assert!(!keys.is_empty(), "a parsed channel always has keys");
        if t <= keys[0].frame as f64 {
            return keys[0].value.clone();
        }
        let last = &keys[keys.len() - 1];
        if t >= last.frame as f64 {
            return last.value.clone();
        }
        // Segment start = last key with frame <= t.
        let mut i = 0;
        while i + 1 < keys.len() && (keys[i + 1].frame as f64) <= t {
            i += 1;
        }
        let a = &keys[i];
        let b = &keys[i + 1];
        if (t - a.frame as f64).abs() < f64::EPSILON {
            return a.value.clone();
        }
        match a.interp.as_str() {
            "step" => a.value.clone(),
            "cubic" => sample_cubic(a, b, t),
            // "linear" and any future mode the frozen clips do
            // not show fall back to the linear reading; the
            // census reports the modes present so an unknown
            // mode is visible, never silent.
            _ => sample_linear(a, b, t),
        }
    }
}

/// One key of a part-set channel: the named set that
/// becomes active at `frame`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSetKey {
    /// Frame the key sits on.
    pub frame: i64,
    /// The set's name, exactly as declared in the model's
    /// part-set collection.
    pub name: String,
}

/// One part-set channel of a /2 clip: a discrete selection
/// over time. Its keys carry set names, not numbers, so it
/// does NOT flow through [`Channel::sample`]'s numeric
/// interpolation — there is no interpolation, at any
/// `interp` spelling (the validator admits `step` only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSetChannel {
    /// What the channel drives (a part-set collection).
    pub target: Target,
    /// Keys in ascending frame order (parse enforces this).
    pub keys: Vec<PartSetKey>,
}

impl PartSetChannel {
    /// The active set name at frame `t` (already resolved
    /// through the clip's loop semantics by the caller):
    /// the value of the last key at or before `t`. Before
    /// the first key, the first key's name holds; after
    /// the last key, the last key's name holds — the
    /// standing end-hold behaviour, extended to the one
    /// kind whose values cannot be interpolated. A sampled
    /// value is therefore always a name the author
    /// actually keyed.
    #[must_use]
    pub fn sample(&self, t: f64) -> &str {
        let keys = &self.keys;
        assert!(!keys.is_empty(), "a parsed channel always has keys");
        let mut active = &keys[0];
        for key in keys {
            if (key.frame as f64) <= t {
                active = key;
            } else {
                break;
            }
        }
        &active.name
    }
}

fn segment_u(a: &Key, b: &Key, t: f64) -> (f64, f64) {
    let delta = (b.frame - a.frame) as f64;
    assert!(delta > 0.0, "keys are strictly ascending after parse");
    (delta, (t - a.frame as f64) / delta)
}

fn sample_linear(a: &Key, b: &Key, t: f64) -> Vec<f64> {
    let (_, u) = segment_u(a, b, t);
    if a.value.len() == 4 {
        // Quaternion segment: slerp along the short arc.
        let q = Quat::slerp(
            Quat::from_array([a.value[0], a.value[1], a.value[2], a.value[3]]),
            Quat::from_array([b.value[0], b.value[1], b.value[2], b.value[3]]),
            u,
        );
        return vec![q.x, q.y, q.z, q.w];
    }
    a.value
        .iter()
        .zip(b.value.iter())
        .map(|(x, y)| x + (y - x) * u)
        .collect()
}

fn hermite(p0: f64, m0: f64, p1: f64, m1: f64, delta: f64, u: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * p0
        + (u3 - 2.0 * u2 + u) * delta * m0
        + (-2.0 * u3 + 3.0 * u2) * p1
        + (u3 - u2) * delta * m1
}

fn tangent(key: &Key, out: bool, components: usize) -> Vec<f64> {
    let raw = if out {
        &key.out_tangent
    } else {
        &key.in_tangent
    };
    match raw {
        Some(v) if v.len() == components => v.clone(),
        _ => vec![0.0; components],
    }
}

fn sample_cubic(a: &Key, b: &Key, t: f64) -> Vec<f64> {
    let (delta, u) = segment_u(a, b, t);
    let n = a.value.len();
    let m0 = tangent(a, true, n);
    let m1 = tangent(b, false, n);
    let mut out: Vec<f64> = (0..n)
        .map(|i| hermite(a.value[i], m0[i], b.value[i], m1[i], delta, u))
        .collect();
    if n == 4 {
        // Quaternion Hermite drifts off the unit sphere; the
        // binder of record renormalizes, and so do we.
        let q = Quat::from_array([out[0], out[1], out[2], out[3]]).normalized();
        out = vec![q.x, q.y, q.z, q.w];
    }
    out
}

/// A quaternion `[x, y, z, w]` in f64: the two operations the
/// sampler needs, replicated operation-for-operation from
/// `torogao-render3d::math::Quat` (see the module docs for
/// why this crate does not take the dependency).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Quat {
    x: f64,
    y: f64,
    z: f64,
    w: f64,
}

impl Quat {
    const IDENTITY: Quat = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    fn from_array(q: [f64; 4]) -> Quat {
        Quat {
            x: q[0],
            y: q[1],
            z: q[2],
            w: q[3],
        }
    }

    fn normalized(self) -> Quat {
        let len = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if len == 0.0 {
            Quat::IDENTITY
        } else {
            Quat {
                x: self.x / len,
                y: self.y / len,
                z: self.z / len,
                w: self.w / len,
            }
        }
    }

    /// Spherical linear interpolation along the short arc,
    /// `t` in `0..=1`. Inputs are evaluated clip rotations
    /// (unit quaternions).
    fn slerp(a: Quat, b: Quat, t: f64) -> Quat {
        let (a, b) = (a.normalized(), b.normalized());
        let mut dot = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
        let mut b = b;
        if dot < 0.0 {
            dot = -dot;
            b = Quat {
                x: -b.x,
                y: -b.y,
                z: -b.z,
                w: -b.w,
            };
        }
        if dot > 0.9995 {
            // Near-parallel: linear blend is indistinguishable
            // and avoids the sin(0) singularity.
            return Quat {
                x: a.x + t * (b.x - a.x),
                y: a.y + t * (b.y - a.y),
                z: a.z + t * (b.z - a.z),
                w: a.w + t * (b.w - a.w),
            }
            .normalized();
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin_theta = theta.sin();
        let wa = ((1.0 - t) * theta).sin() / sin_theta;
        let wb = (t * theta).sin() / sin_theta;
        Quat {
            x: wa * a.x + wb * b.x,
            y: wa * a.y + wb * b.y,
            z: wa * a.z + wb * b.z,
            w: wa * a.w + wb * b.w,
        }
    }
}

/// A parsed `torogao-motion-clip/2` document.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip2 {
    /// The document's `format` string, verbatim.
    pub format: String,
    /// Clip name.
    pub name: String,
    /// Authored rate; playback honours it, never overrides.
    pub rate: Rate,
    /// Full frame range.
    pub range: FrameRange,
    /// Loop range when the clip loops (playback wraps
    /// inside it); `None` plays the range once and holds at
    /// its end.
    pub loop_range: Option<FrameRange>,
    /// Rig hierarchy hash the clip was frozen against.
    pub rig: String,
    /// Channels in file order.
    pub channels: Vec<Channel>,
    /// Part-set channels in file order, carried separately
    /// from the numeric channels: their sampled output is
    /// a name map, not numbers (Decision 23).
    pub part_set_channels: Vec<PartSetChannel>,
    /// Exposure tracks in file order (empty when the
    /// document carries no exposure section), read through
    /// the exposure module's census at parse time.
    pub exposure: Vec<ExposureTrack>,
    /// Timed named events on the event lane, in file order
    /// (empty when the document carries no `events`
    /// section; lane B5, 2026-12-04, adopted 2026-12-07), read through
    /// the event module's census at parse time.
    pub events: Vec<ClipEvent>,
    /// The surface residual layer (absent when the document
    /// carries no `surface` section), read through the
    /// surface module's census at parse time.
    pub surface: Option<SurfaceLayer>,
}

impl Clip2 {
    /// True when `format` is exactly the /2 dialect string.
    #[must_use]
    pub fn format_ok(&self) -> bool {
        self.format == MOTION_CLIP_FORMAT
    }

    /// Count of joint channels.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Joint)
            .count()
    }

    /// Count of morph channels.
    #[must_use]
    pub fn morph_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Morph)
            .count()
    }

    /// Count of parameter channels.
    #[must_use]
    pub fn parameter_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|c| c.target.kind == TargetKind::Parameter)
            .count()
    }

    /// Count of part-set channels.
    #[must_use]
    pub fn part_set_count(&self) -> usize {
        self.part_set_channels.len()
    }

    /// The frame a playhead at fractional frame `t`
    /// evaluates: with a loop range, a playhead past the
    /// loop end wraps back into the loop; without one, the
    /// playhead clamps into the clip range and holds at its
    /// end — play-once, clamp-and-hold (Owner ruling
    /// 2026-11-30; the lumen sibling's `effective_frame`
    /// semantics at this module's fractional frames).
    #[must_use]
    pub fn effective_frame(&self, t: f64) -> f64 {
        if let Some(loop_range) = self.loop_range {
            let start = loop_range.start as f64;
            let end = loop_range.end as f64;
            if t > end && end > start {
                return start + (t - start).rem_euclid(end - start);
            }
            if (start..=end).contains(&t) {
                return t;
            }
        }
        t.clamp(self.range.start as f64, self.range.end as f64)
    }

    /// The part-set selections at fractional frame `t`:
    /// one `(collection name, active set name)` pair per
    /// part-set channel, in file order. Time resolves
    /// through [`Clip2::effective_frame`] exactly as for
    /// the numeric channels — the key lookup runs on the
    /// resolved frame (Decision 23, section 3.1).
    #[must_use]
    pub fn part_set_selections(&self, t: f64) -> Vec<(&str, &str)> {
        let resolved = self.effective_frame(t);
        self.part_set_channels
            .iter()
            .map(|channel| (channel.target.name.as_str(), channel.sample(resolved)))
            .collect()
    }

    /// The exposure selections at fractional frame `t`:
    /// one `(column, asset)` pair per exposure track, in
    /// file order. Time resolves through
    /// [`Clip2::effective_frame`] exactly as for the
    /// channels; the resolved playhead exposes the cell of
    /// the integer frame it falls in — the part-set lookup
    /// law (the last boundary at or before it) stated for
    /// holds. A track whose spans miss the frame (only
    /// possible on a hand-built clip; the census tiles the
    /// range) contributes nothing.
    #[must_use]
    pub fn exposure_selections(&self, t: f64) -> Vec<(&str, &str)> {
        let resolved = self.effective_frame(t);
        let frame = resolved.floor() as i64;
        self.exposure
            .iter()
            .filter_map(|track| {
                exposure_resolve(track, frame).map(|asset| (track.column.as_str(), asset))
            })
            .collect()
    }

    /// The events firing at fractional frame `t`: time
    /// resolves through [`Clip2::effective_frame`] exactly as
    /// for the channels, and the events of the integer frame
    /// the resolved playhead falls in are returned, in file
    /// order.
    #[must_use]
    pub fn events_at(&self, t: f64) -> Vec<&ClipEvent> {
        let resolved = self.effective_frame(t);
        let frame = resolved.floor() as i64;
        crate::motion_clip_events::events_at(&self.events, frame)
    }

    /// The frame a playhead at session frame `t` evaluates
    /// under an OPT-IN hitstop schedule (PROPOSAL, lane B5,
    /// 2026-12-04). With `None`, this is exactly
    /// [`Clip2::effective_frame`] — bit-identical to the
    /// evaluator before this lane. With a schedule, the
    /// session time is first mapped through the schedule's
    /// piecewise-linear clock (see [`HitstopSchedule`]),
    /// then the ordinary loop / clamp-and-hold law applies
    /// to the mapped clip time.
    #[must_use]
    pub fn effective_frame_with_hitstop(&self, t: f64, schedule: Option<&HitstopSchedule>) -> f64 {
        match schedule {
            None => self.effective_frame(t),
            Some(schedule) => self.effective_frame(schedule.clip_time(t)),
        }
    }
}

/// One hitstop window, in the (speed, duration) shape an
/// attack record carries (Pure Onyx `DBAttackData`:
/// `hitStopSpeed` / `hitStopDuration`, PACK section 8.2 —
/// mechanism only). The window is stated in SESSION time:
/// it opens at session frame `start`, lasts `duration`
/// session frames, and while it is open the clip clock
/// advances at `speed` (0.0 freezes the clip, 1.0 is real
/// time, values in between slow it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitstopWindow {
    /// Session frame the window opens at.
    pub start: f64,
    /// Window length in session frames (non-negative).
    pub duration: f64,
    /// Clip-clock speed inside the window (non-negative,
    /// finite; 0.0 is a full stop).
    pub speed: f64,
}

/// An opt-in hitstop schedule: a list of windows in session
/// time, sorted by start and non-overlapping, validated at
/// construction. The mapping from session time to clip time
/// is the integral of the piecewise speed: outside every
/// window the speed is 1.0, inside a window it is that
/// window's speed. The arithmetic is a fixed-order f64
/// accumulation over the windows, so a twin run over the
/// same schedule is bit-identical.
#[derive(Debug, Clone, PartialEq)]
pub struct HitstopSchedule {
    windows: Vec<HitstopWindow>,
}

impl HitstopSchedule {
    /// Build and validate a schedule: every value finite,
    /// durations and speeds non-negative, windows sorted by
    /// start and non-overlapping.
    ///
    /// # Errors
    /// Typed `TG-CLIP-EVAL-HITSTOP-*` refusals.
    pub fn new(windows: Vec<HitstopWindow>) -> ClipEvalResult<HitstopSchedule> {
        for (index, window) in windows.iter().enumerate() {
            if !window.start.is_finite()
                || !window.duration.is_finite()
                || !window.speed.is_finite()
            {
                return refuse(
                    "TG-CLIP-EVAL-HITSTOP-NONFINITE",
                    format!("hitstop window {index}: start, duration and speed must be finite"),
                );
            }
            if window.duration < 0.0 || window.speed < 0.0 {
                return refuse(
                    "TG-CLIP-EVAL-HITSTOP-RANGE",
                    format!("hitstop window {index}: duration and speed must be non-negative"),
                );
            }
            if index > 0 {
                let previous = &windows[index - 1];
                if window.start < previous.start + previous.duration {
                    return refuse(
                        "TG-CLIP-EVAL-HITSTOP-OVERLAP",
                        format!(
                            "hitstop window {index} opens at {}, before window {} closes at {}",
                            window.start,
                            index - 1,
                            previous.start + previous.duration
                        ),
                    );
                }
            }
        }
        Ok(HitstopSchedule { windows })
    }

    /// The schedule's windows, in order.
    #[must_use]
    pub fn windows(&self) -> &[HitstopWindow] {
        &self.windows
    }

    /// Map a session frame to the clip frame the clock has
    /// reached: session time minus, for each window, the
    /// session time spent inside it weighted by
    /// `(1 - speed)`.
    #[must_use]
    pub fn clip_time(&self, t: f64) -> f64 {
        let mut clip = t;
        for window in &self.windows {
            if t <= window.start {
                break;
            }
            let inside = (t - window.start).min(window.duration);
            clip -= inside * (1.0 - window.speed);
        }
        clip
    }
}

#[derive(Deserialize)]
struct ClipDoc {
    format: String,
    name: String,
    rate: RateDoc,
    range: RangeDoc,
    /// The `loop` field, staged raw: `null` and absent are
    /// both legal (a non-looping clip), so resolution waits
    /// for `parse_loop_range`, which refuses a non-object
    /// value with its own typed code instead of collapsing
    /// it into the JSON parse error.
    #[serde(rename = "loop")]
    loop_raw: Option<serde_json::Value>,
    /// The `exposure` section, staged raw: the reader
    /// resolves it through the exposure module once the
    /// range is known (the module's census needs the
    /// range), instead of collapsing a malformed section
    /// into the JSON parse error.
    #[serde(rename = "exposure")]
    exposure_raw: Option<serde_json::Value>,
    /// The `events` lane, staged raw: the reader resolves
    /// it through the event module once the range is known.
    #[serde(rename = "events")]
    events_raw: Option<serde_json::Value>,
    /// The `surface` residual layer, staged raw: the reader
    /// resolves it through the surface module once the
    /// range and the channels are known.
    #[serde(rename = "surface")]
    surface_raw: Option<serde_json::Value>,
    rig: String,
    channels: Vec<ChannelDoc>,
}

#[derive(Deserialize)]
struct RateDoc {
    num: u32,
    den: u32,
}

#[derive(Deserialize)]
struct RangeDoc {
    start: i64,
    end: i64,
}

#[derive(Deserialize)]
struct ChannelDoc {
    target: TargetDoc,
    keys: Vec<KeyDoc>,
}

#[derive(Deserialize)]
struct TargetDoc {
    kind: String,
    name: String,
    property: String,
}

#[derive(Deserialize)]
struct KeyDoc {
    frame: i64,
    interp: String,
    value: serde_json::Value,
    in_tangent: Option<serde_json::Value>,
    out_tangent: Option<serde_json::Value>,
}

fn value_components(raw: &serde_json::Value, what: &str) -> ClipEvalResult<Vec<f64>> {
    match raw {
        serde_json::Value::Number(n) => n.as_f64().map(|v| vec![v]).ok_or_else(|| {
            TorogaoError::new(
                "TG-CLIP-EVAL-NONFINITE",
                format!("{what}: non-finite number"),
            )
        }),
        serde_json::Value::Array(items) => {
            if items.is_empty() || items.len() > CLIP_EVAL_COMPONENTS_MAX {
                return refuse(
                    "TG-CLIP-EVAL-VALUE-SHAPE",
                    format!(
                        "{what}: component count {} outside 1..={CLIP_EVAL_COMPONENTS_MAX}",
                        items.len()
                    ),
                );
            }
            items
                .iter()
                .map(|item| {
                    item.as_f64().ok_or_else(|| {
                        TorogaoError::new(
                            "TG-CLIP-EVAL-VALUE-SHAPE",
                            format!("{what}: non-numeric value"),
                        )
                    })
                })
                .collect()
        }
        _ => refuse(
            "TG-CLIP-EVAL-VALUE-SHAPE",
            format!("{what}: value is neither a scalar nor an array"),
        ),
    }
}

fn parse_channel(doc: ChannelDoc, index: usize) -> ClipEvalResult<Channel> {
    let kind = match doc.target.kind.as_str() {
        "joint" => TargetKind::Joint,
        "morph" => TargetKind::Morph,
        "parameter" => TargetKind::Parameter,
        other => {
            return refuse(
                "TG-CLIP-EVAL-TARGET-KIND",
                format!("channel {index}: unknown target kind {other:?}"),
            );
        }
    };
    if doc.keys.is_empty() {
        return refuse(
            "TG-CLIP-EVAL-KEYS-EMPTY",
            format!("channel {index}: no keys"),
        );
    }
    let mut keys = Vec::with_capacity(doc.keys.len());
    for (ki, kd) in doc.keys.into_iter().enumerate() {
        let what = format!("channel {index} key {ki}");
        let value = value_components(&kd.value, &what)?;
        let in_tangent = match &kd.in_tangent {
            Some(v) => Some(value_components(v, &what)?),
            None => None,
        };
        let out_tangent = match &kd.out_tangent {
            Some(v) => Some(value_components(v, &what)?),
            None => None,
        };
        keys.push(Key {
            frame: kd.frame,
            interp: kd.interp,
            value,
            in_tangent,
            out_tangent,
        });
    }
    for pair in keys.windows(2) {
        if pair[1].frame <= pair[0].frame {
            return refuse(
                "TG-CLIP-EVAL-FRAME-ORDER",
                format!("channel {index}: key frames not strictly ascending"),
            );
        }
        if pair[1].value.len() != pair[0].value.len() {
            return refuse(
                "TG-CLIP-EVAL-VALUE-SHAPE",
                format!("channel {index}: key component counts differ"),
            );
        }
    }
    Ok(Channel {
        target: Target {
            kind,
            name: doc.target.name,
            property: doc.target.property,
        },
        keys,
    })
}

/// Parse one part-set channel: its keys carry set names,
/// so the numeric value path does not apply. The shape
/// rules mirror the validator's V3 (a non-empty string of
/// at most the name bound) in this module's vocabulary;
/// frame order is enforced exactly as for numeric
/// channels. The `interp` spelling is not consulted —
/// sampling this kind is a key lookup regardless (the
/// validator admits `step` only).
fn parse_part_set_channel(doc: ChannelDoc, index: usize) -> ClipEvalResult<PartSetChannel> {
    if doc.keys.is_empty() {
        return refuse(
            "TG-CLIP-EVAL-KEYS-EMPTY",
            format!("channel {index}: no keys"),
        );
    }
    let mut keys = Vec::with_capacity(doc.keys.len());
    for (ki, kd) in doc.keys.into_iter().enumerate() {
        let what = format!("channel {index} key {ki}");
        let name = match kd.value.as_str() {
            Some("") => {
                return refuse(
                    "TG-CLIP-EVAL-VALUE-SHAPE",
                    format!("{what}: empty set name"),
                );
            }
            Some(name) if name.len() > CLIP_NAME_BYTES_MAX => {
                return refuse(
                    "TG-CLIP-EVAL-VALUE-SHAPE",
                    format!(
                        "{what}: set name is {} bytes, over the {CLIP_NAME_BYTES_MAX}-byte bound",
                        name.len()
                    ),
                );
            }
            Some(name) => name.to_string(),
            None => {
                return refuse(
                    "TG-CLIP-EVAL-VALUE-SHAPE",
                    format!("{what}: value is not a set name string"),
                );
            }
        };
        keys.push(PartSetKey {
            frame: kd.frame,
            name,
        });
    }
    for pair in keys.windows(2) {
        if pair[1].frame <= pair[0].frame {
            return refuse(
                "TG-CLIP-EVAL-FRAME-ORDER",
                format!("channel {index}: key frames not strictly ascending"),
            );
        }
    }
    Ok(PartSetChannel {
        target: Target {
            kind: TargetKind::PartSet,
            name: doc.target.name,
            property: doc.target.property,
        },
        keys,
    })
}

/// Resolve a document's staged `loop` field: absent or
/// `null` names a non-looping clip (`Ok(None)`); an object
/// names the loop range, which must be a non-empty
/// sub-range of the clip range; any other value refuses.
/// A malformed loop object collapses to the parse code,
/// like every other serde shape failure in this reader.
/// (The validator's codes for these two conditions are
/// `TG-CLIP-WRONG-TYPE` and `TG-CLIP-LOOP-RANGE`; this
/// module's vocabulary is the `TG-CLIP-EVAL-*` family.)
fn parse_loop_range(
    raw: Option<serde_json::Value>,
    range: &RangeDoc,
) -> ClipEvalResult<Option<FrameRange>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if !raw.is_object() {
        return refuse(
            "TG-CLIP-EVAL-LOOP-TYPE",
            "clip loop is neither an object nor null",
        );
    }
    let parsed: RangeDoc = serde_json::from_value(raw)
        .map_err(|e| TorogaoError::new("TG-CLIP-EVAL-NOT-JSON", format!("clip JSON: {e}")))?;
    if parsed.start < range.start || parsed.end > range.end || parsed.start >= parsed.end {
        return refuse(
            "TG-CLIP-EVAL-RANGE",
            "clip loop range is not a non-empty sub-range of the clip range",
        );
    }
    Ok(Some(FrameRange {
        start: parsed.start,
        end: parsed.end,
    }))
}

/// Parse a /2 clip document from bytes.
///
/// # Errors
/// Typed [`ClipEvalError`] on oversize input, malformed JSON,
/// a zero rate denominator, inverted ranges, a non-object or
/// out-of-range `loop`, unknown target kinds, a malformed
/// `exposure` section (the census's `TG-CLIP-EXPOSURE-*`
/// codes), empty or non-ascending key lists, or counts
/// beyond the module bounds. The `format` string is NOT refused
/// here — the census reports it and the binding layer
/// refuses playback, so a foreign document stays inspectable.
pub fn parse_clip2(bytes: &[u8]) -> ClipEvalResult<Clip2> {
    if bytes.len() > CLIP_EVAL_BYTES_MAX {
        return refuse(
            "TG-CLIP-EVAL-TOO-LARGE",
            format!(
                "clip document {} bytes exceeds the {CLIP_EVAL_BYTES_MAX}-byte bound",
                bytes.len()
            ),
        );
    }
    let doc: ClipDoc = serde_json::from_slice(bytes)
        .map_err(|e| TorogaoError::new("TG-CLIP-EVAL-NOT-JSON", format!("clip JSON: {e}")))?;
    if doc.rate.den == 0 {
        return refuse("TG-CLIP-EVAL-RATE", "clip rate denominator is zero");
    }
    if doc.range.end < doc.range.start {
        return refuse("TG-CLIP-EVAL-RANGE", "clip range is inverted");
    }
    let loop_range = parse_loop_range(doc.loop_raw, &doc.range)?;
    if doc.channels.len() > CLIP_EVAL_CHANNELS_MAX {
        return refuse(
            "TG-CLIP-EVAL-TOO-MANY-CHANNELS",
            format!(
                "clip carries {} channels, bound is {CLIP_EVAL_CHANNELS_MAX}",
                doc.channels.len()
            ),
        );
    }
    let keys_total: usize = doc.channels.iter().map(|c| c.keys.len()).sum();
    if keys_total > CLIP_EVAL_KEYS_TOTAL_MAX {
        return refuse(
            "TG-CLIP-EVAL-TOO-MANY-KEYS",
            format!("clip carries {keys_total} keys, bound is {CLIP_EVAL_KEYS_TOTAL_MAX}"),
        );
    }
    let mut channels = Vec::with_capacity(doc.channels.len());
    let mut part_set_channels = Vec::new();
    for (i, c) in doc.channels.into_iter().enumerate() {
        if c.target.kind == "part_set" {
            part_set_channels.push(parse_part_set_channel(c, i)?);
        } else {
            channels.push(parse_channel(c, i)?);
        }
    }
    let exposure = match doc.exposure_raw {
        None => Vec::new(),
        Some(section) => tracks_from_section(&section, (doc.range.start, doc.range.end))?,
    };
    let events = match doc.events_raw {
        None => Vec::new(),
        Some(section) => events_from_section(&section, (doc.range.start, doc.range.end))?,
    };
    let surface = match doc.surface_raw {
        None => None,
        Some(section) => {
            let rotation_joints: Vec<String> = channels
                .iter()
                .filter(|c| c.target.kind == TargetKind::Joint && c.target.property == "rotation")
                .map(|c| c.target.name.clone())
                .collect();
            Some(surface_from_section(
                &section,
                (doc.range.start, doc.range.end),
                &rotation_joints,
            )?)
        }
    };
    Ok(Clip2 {
        format: doc.format,
        name: doc.name,
        rate: Rate {
            num: doc.rate.num,
            den: doc.rate.den,
        },
        range: FrameRange {
            start: doc.range.start,
            end: doc.range.end,
        },
        loop_range,
        rig: doc.rig,
        channels,
        part_set_channels,
        exposure,
        events,
        surface,
    })
}

/// Parses a clip for PLAYBACK under the admitted-clips
/// registry (hand-animation programme G-5): the admission
/// gate ([`crate::clip_registry::admit_for_playback`]) runs
/// first, and only an admitted clip reaches evaluation. A
/// clip not in the registry does not play — the refusal
/// names the clip and the registry version
/// (`TG-REGISTRY-*`). Inspection surfaces that must read
/// foreign or working documents use [`parse_clip2`], which
/// carries no admission semantics.
pub fn parse_clip2_admitted(
    bytes: &[u8],
    registry: &crate::clip_registry::ClipRegistry,
    required_version: u64,
) -> ClipEvalResult<Clip2> {
    crate::clip_registry::admit_for_playback(bytes, registry, required_version)?;
    parse_clip2(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(frame: i64, interp: &str, value: Vec<f64>) -> Key {
        Key {
            frame,
            interp: interp.to_string(),
            value,
            in_tangent: None,
            out_tangent: None,
        }
    }

    fn channel(keys: Vec<Key>) -> Channel {
        Channel {
            target: Target {
                kind: TargetKind::Parameter,
                name: "p".to_string(),
                property: "value".to_string(),
            },
            keys,
        }
    }

    fn doc(channels_json: &str) -> Vec<u8> {
        format!(
            "{{\"format\":\"torogao-motion-clip/2\",\"name\":\"t\",\
             \"rate\":{{\"num\":30,\"den\":1}},\
             \"range\":{{\"start\":0,\"end\":10}},\
             \"loop\":{{\"start\":0,\"end\":10}},\"rig\":\"abc\",\
             \"channels\":[{channels_json}]}}"
        )
        .into_bytes()
    }

    fn chan_json(keys_json: &str) -> String {
        format!(
            "{{\"target\":{{\"kind\":\"parameter\",\"name\":\"p\",\"property\":\"value\"}},\
             \"keys\":[{keys_json}]}}"
        )
    }

    #[test]
    fn step_holds_and_ends_hold_outside_span() {
        let ch = channel(vec![key(2, "step", vec![1.0]), key(5, "step", vec![3.0])]);
        assert_eq!(ch.sample(0.0), vec![1.0]);
        assert_eq!(ch.sample(2.0), vec![1.0]);
        assert_eq!(ch.sample(4.999), vec![1.0]);
        assert_eq!(ch.sample(5.0), vec![3.0]);
        assert_eq!(ch.sample(99.0), vec![3.0]);
    }

    #[test]
    fn linear_scalar_lerps() {
        let ch = channel(vec![
            key(0, "linear", vec![0.0]),
            key(10, "linear", vec![2.0]),
        ]);
        assert_eq!(ch.sample(5.0), vec![1.0]);
        assert_eq!(ch.sample(2.5), vec![0.5]);
    }

    #[test]
    fn segment_start_interp_governs() {
        // The first key says step, the second linear: the
        // segment follows the START key and holds.
        let ch = channel(vec![
            key(0, "step", vec![1.0]),
            key(10, "linear", vec![9.0]),
        ]);
        assert_eq!(ch.sample(5.0), vec![1.0]);
    }

    #[test]
    fn unknown_interp_falls_back_to_linear() {
        // Semantics of record (source module doc): a mode the
        // frozen clips do not show reads linearly.
        let ch = channel(vec![
            key(0, "bounce", vec![0.0]),
            key(10, "linear", vec![2.0]),
        ]);
        assert_eq!(ch.sample(5.0), vec![1.0]);
    }

    #[test]
    fn linear_quats_slerp_the_short_arc() {
        // Identity -> 180 degrees about Y; the midpoint is
        // the 90-degree quaternion.
        let ch = channel(vec![
            key(0, "linear", vec![0.0, 0.0, 0.0, 1.0]),
            key(10, "linear", vec![0.0, 1.0, 0.0, 0.0]),
        ]);
        let mid = ch.sample(5.0);
        let s = std::f64::consts::FRAC_1_SQRT_2;
        assert!((mid[0]).abs() < 1e-12);
        assert!((mid[1] - s).abs() < 1e-12);
        assert!((mid[2]).abs() < 1e-12);
        assert!((mid[3] - s).abs() < 1e-12);
    }

    #[test]
    fn linear_quats_near_parallel_take_the_blend_branch() {
        // dot > 0.9995: normalized lerp, still unit length.
        let ch = channel(vec![
            key(0, "linear", vec![0.0, 0.0, 0.0, 1.0]),
            key(10, "linear", vec![0.0, 0.001, 0.0, 0.999_999_5]),
        ]);
        let mid = ch.sample(5.0);
        let len = mid.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 1e-12);
        assert!(mid[1] > 0.0 && mid[1] < 0.001);
    }

    #[test]
    fn cubic_scalar_hermite_uses_frame_derivative_tangents() {
        // p0=0, m0=1, p1=0, m1=-1 over 10 frames: at u=0.5
        // the Hermite basis gives 0.125*10*1 + (-0.125)*10*(-1)
        // = 2.5.
        let mut a = key(0, "cubic", vec![0.0]);
        a.out_tangent = Some(vec![1.0]);
        let mut b = key(10, "cubic", vec![0.0]);
        b.in_tangent = Some(vec![-1.0]);
        let ch = channel(vec![a, b]);
        assert!((ch.sample(5.0)[0] - 2.5).abs() < 1e-12);
    }

    #[test]
    fn cubic_missing_tangents_read_as_zero() {
        // No tangents: smoothstep between the values.
        let ch = channel(vec![
            key(0, "cubic", vec![0.0]),
            key(10, "cubic", vec![1.0]),
        ]);
        assert!((ch.sample(5.0)[0] - 0.5).abs() < 1e-12);
    }

    #[test]
    fn cubic_missized_tangent_reads_as_zero() {
        // A tangent with the wrong component count is not an
        // error at sample time; it reads as zeros (semantics
        // of record — the validator refuses such documents,
        // the evaluator tolerates them).
        let mut a = key(0, "cubic", vec![0.0]);
        a.out_tangent = Some(vec![1.0, 2.0]);
        let ch = channel(vec![a, key(10, "cubic", vec![1.0])]);
        assert!((ch.sample(5.0)[0] - 0.5).abs() < 1e-12);
    }

    #[test]
    fn cubic_quats_are_renormalized() {
        let mut a = key(0, "cubic", vec![0.0, 0.0, 0.0, 1.0]);
        a.out_tangent = Some(vec![0.0, 2.0, 0.0, 0.0]);
        let ch = channel(vec![a, key(10, "cubic", vec![0.0, 1.0, 0.0, 0.0])]);
        let mid = ch.sample(5.0);
        let len = mid.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 1e-12);
    }

    #[test]
    fn cubic_quat_zero_tangents_match_the_missing_tangent_reading() {
        // The evaluator-side half of the zero-tangent
        // amendment (validator: motion_clip.rs): an explicit
        // zero tangent and a missing tangent are the same
        // derivative. Between identity and the 180-degree Y
        // quaternion, both readings sample identically, and
        // the middle frame is the renormalised midpoint —
        // the 90-degree quaternion.
        let mut a = key(0, "cubic", vec![0.0, 0.0, 0.0, 1.0]);
        a.out_tangent = Some(vec![0.0, 0.0, 0.0, 0.0]);
        let mut b = key(10, "cubic", vec![0.0, 1.0, 0.0, 0.0]);
        b.in_tangent = Some(vec![0.0, 0.0, 0.0, 0.0]);
        let explicit = channel(vec![a, b]);
        let missing = channel(vec![
            key(0, "cubic", vec![0.0, 0.0, 0.0, 1.0]),
            key(10, "cubic", vec![0.0, 1.0, 0.0, 0.0]),
        ]);
        for t in [2.5, 5.0, 7.5] {
            assert_eq!(explicit.sample(t), missing.sample(t));
        }
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let mid = explicit.sample(5.0);
        assert!((mid[1] - s).abs() < 1e-12);
        assert!((mid[3] - s).abs() < 1e-12);
    }

    #[test]
    fn parse_reads_a_minimal_document() {
        let bytes = doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1.5}",
        ));
        let clip = parse_clip2(&bytes).expect("parse");
        assert!(clip.format_ok());
        assert_eq!(clip.name, "t");
        assert_eq!(clip.rate.fps(), 30.0);
        assert_eq!(clip.joint_count(), 0);
        assert_eq!(clip.parameter_count(), 1);
        assert_eq!(clip.channels[0].sample(0.0), vec![1.5]);
        assert_eq!(clip.channels[0].components(), 1);
        assert_eq!(clip.channels[0].key_range(), vec![(1.5, 1.5)]);
    }

    #[test]
    fn parse_does_not_refuse_a_foreign_format_string() {
        // Inspectability is the source's stated contract: the
        // binding layer refuses playback, parse does not.
        let bytes = doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1.5}",
        ));
        let text = String::from_utf8(bytes)
            .expect("utf8")
            .replace("torogao-motion-clip/2", "torogao-motion-clip/9");
        let clip = parse_clip2(text.as_bytes()).expect("parse");
        assert!(!clip.format_ok());
    }

    #[test]
    fn refuse_oversize_document() {
        let bytes = vec![b' '; CLIP_EVAL_BYTES_MAX + 1];
        let err = parse_clip2(&bytes).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TOO-LARGE");
    }

    #[test]
    fn refuse_malformed_json() {
        let err = parse_clip2(b"{").expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-NOT-JSON");
    }

    #[test]
    fn refuse_missing_field_as_not_json() {
        // Serde shape failures collapse to the one parse code,
        // as in the source module.
        let err = parse_clip2(b"{\"format\":\"x\"}").expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-NOT-JSON");
    }

    #[test]
    fn refuse_zero_rate_denominator() {
        let text = String::from_utf8(doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1}",
        )))
        .expect("utf8")
        .replace("\"den\":1", "\"den\":0");
        let err = parse_clip2(text.as_bytes()).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-RATE");
    }

    #[test]
    fn refuse_inverted_range() {
        let text = String::from_utf8(doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1}",
        )))
        .expect("utf8")
        .replace(
            "\"range\":{\"start\":0,\"end\":10}",
            "\"range\":{\"start\":10,\"end\":0}",
        );
        let err = parse_clip2(text.as_bytes()).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-RANGE");
    }

    fn part_set_chan_json(keys_json: &str) -> String {
        format!(
            "{{\"target\":{{\"kind\":\"part_set\",\"name\":\"face\",\"property\":\"set\"}},\
             \"keys\":[{keys_json}]}}"
        )
    }

    #[test]
    fn parse_reads_a_part_set_channel() {
        let keys = "{\"frame\":0,\"interp\":\"step\",\"value\":\"face02\"},\
                    {\"frame\":10,\"interp\":\"step\",\"value\":\"face01\"}";
        let clip = parse_clip2(&doc(&part_set_chan_json(keys))).expect("parse");
        assert_eq!(clip.joint_count(), 0);
        assert_eq!(clip.morph_count(), 0);
        assert_eq!(clip.parameter_count(), 0);
        assert_eq!(clip.part_set_count(), 1);
        assert!(clip.channels.is_empty());
        let channel = &clip.part_set_channels[0];
        assert_eq!(channel.sample(0.0), "face02");
        assert_eq!(channel.sample(9.5), "face02");
        assert_eq!(channel.sample(10.0), "face01");
        assert_eq!(clip.part_set_selections(5.0), vec![("face", "face02")]);
    }

    #[test]
    fn part_set_step_changes_the_emitted_selection() {
        // Gate positive control: two documents differing
        // ONLY in one key's set name emit different
        // selections at the pinned frame — a build that
        // dropped or defaulted part-set channels fails it.
        let keys_a = "{\"frame\":0,\"interp\":\"step\",\"value\":\"face02\"}";
        let keys_b = "{\"frame\":0,\"interp\":\"step\",\"value\":\"face01\"}";
        let a = parse_clip2(&doc(&part_set_chan_json(keys_a))).expect("parse a");
        let b = parse_clip2(&doc(&part_set_chan_json(keys_b))).expect("parse b");
        assert_eq!(a.part_set_selections(0.0), vec![("face", "face02")]);
        assert_eq!(b.part_set_selections(0.0), vec![("face", "face01")]);
        assert_ne!(a.part_set_selections(0.0), b.part_set_selections(0.0));
    }

    #[test]
    fn refuse_misspelled_part_set_kind() {
        let text = part_set_chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":\"face01\"}")
            .replace("\"kind\":\"part_set\"", "\"kind\":\"partsett\"");
        let err = parse_clip2(&doc(&text)).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TARGET-KIND");
    }

    #[test]
    fn refuse_numeric_part_set_value() {
        let keys = "{\"frame\":0,\"interp\":\"step\",\"value\":1.0}";
        let err = parse_clip2(&doc(&part_set_chan_json(keys))).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-VALUE-SHAPE");
    }

    #[test]
    fn part_set_holds_first_key_before_it_and_last_after_it() {
        let keys = "{\"frame\":3,\"interp\":\"step\",\"value\":\"face02\"},\
                    {\"frame\":8,\"interp\":\"step\",\"value\":\"face01\"}";
        let text = String::from_utf8(doc(&part_set_chan_json(keys)))
            .expect("utf8")
            .replace("\"loop\":{\"start\":0,\"end\":10}", "\"loop\":null");
        let clip = parse_clip2(text.as_bytes()).expect("parse");
        assert_eq!(clip.part_set_selections(0.0), vec![("face", "face02")]);
        assert_eq!(clip.part_set_selections(2.5), vec![("face", "face02")]);
        assert_eq!(clip.part_set_selections(3.0), vec![("face", "face02")]);
        assert_eq!(clip.part_set_selections(8.0), vec![("face", "face01")]);
        assert_eq!(clip.part_set_selections(10.0), vec![("face", "face01")]);
        // Past the end the clamp-and-hold resolution keeps
        // the last key's set.
        assert_eq!(clip.part_set_selections(250.0), vec![("face", "face01")]);
    }

    #[test]
    fn part_set_wraps_with_loop_range() {
        // The lookup runs on the resolved frame: inside a
        // loop, sampling wraps exactly as the numeric
        // kinds do (Decision 23, section 3.1).
        let keys = "{\"frame\":0,\"interp\":\"step\",\"value\":\"face02\"},\
                    {\"frame\":5,\"interp\":\"step\",\"value\":\"face01\"}";
        let clip = parse_clip2(&doc(&part_set_chan_json(keys))).expect("parse");
        assert_eq!(clip.part_set_selections(3.0), vec![("face", "face02")]);
        assert_eq!(clip.part_set_selections(7.0), vec![("face", "face01")]);
        assert_eq!(clip.part_set_selections(13.0), vec![("face", "face02")]);
        assert_eq!(clip.part_set_selections(17.0), vec![("face", "face01")]);
        assert_eq!(clip.part_set_selections(23.0), vec![("face", "face02")]);
    }

    fn morph_chan_json(keys_json: &str) -> String {
        format!(
            "{{\"target\":{{\"kind\":\"morph\",\"name\":\"Fac_Test\",\"property\":\"weight\"}},\
             \"keys\":[{keys_json}]}}"
        )
    }

    #[test]
    fn parse_reads_a_morph_channel() {
        let keys = "{\"frame\":0,\"interp\":\"linear\",\"value\":0},\
                    {\"frame\":10,\"interp\":\"step\",\"value\":1}";
        let clip = parse_clip2(&doc(&morph_chan_json(keys))).expect("parse");
        assert_eq!(clip.joint_count(), 0);
        assert_eq!(clip.morph_count(), 1);
        assert_eq!(clip.parameter_count(), 0);
        // The scalar weight evaluates through the same
        // interpolation as a parameter value.
        assert_eq!(clip.channels[0].sample(0.0), vec![0.0]);
        assert_eq!(clip.channels[0].sample(5.0), vec![0.5]);
        assert_eq!(clip.channels[0].sample(10.0), vec![1.0]);
    }

    #[test]
    fn morph_weight_changes_the_evaluated_pose() {
        // Gate positive control: two documents differing
        // ONLY in the morph key value sample at pinned
        // differing values — a build that dropped or zeroed
        // morph channels fails this.
        let keys_a = "{\"frame\":0,\"interp\":\"step\",\"value\":1.0}";
        let keys_b = "{\"frame\":0,\"interp\":\"step\",\"value\":0.25}";
        let a = parse_clip2(&doc(&morph_chan_json(keys_a))).expect("parse a");
        let b = parse_clip2(&doc(&morph_chan_json(keys_b))).expect("parse b");
        assert_eq!(a.channels[0].sample(0.0), vec![1.0]);
        assert_eq!(b.channels[0].sample(0.0), vec![0.25]);
        assert_ne!(a.channels[0].sample(0.0), b.channels[0].sample(0.0));
    }

    #[test]
    fn refuse_misspelled_morph_kind() {
        let text = morph_chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":1}")
            .replace("\"kind\":\"morph\"", "\"kind\":\"morphh\"");
        let err = parse_clip2(&doc(&text)).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TARGET-KIND");
    }

    #[test]
    fn refuse_unknown_target_kind() {
        let text = chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":1}")
            .replace("\"kind\":\"parameter\"", "\"kind\":\"bone\"");
        let err = parse_clip2(&doc(&text)).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TARGET-KIND");
    }

    #[test]
    fn refuse_channel_without_keys() {
        let err = parse_clip2(&doc(&chan_json(""))).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-KEYS-EMPTY");
    }

    #[test]
    fn refuse_non_ascending_key_frames() {
        let keys = "{\"frame\":5,\"interp\":\"step\",\"value\":1},\
                    {\"frame\":5,\"interp\":\"step\",\"value\":2}";
        let err = parse_clip2(&doc(&chan_json(keys))).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-FRAME-ORDER");
    }

    #[test]
    fn refuse_differing_component_counts() {
        let keys = "{\"frame\":0,\"interp\":\"step\",\"value\":[1,2]},\
                    {\"frame\":5,\"interp\":\"step\",\"value\":[1,2,3]}";
        let err = parse_clip2(&doc(&chan_json(keys))).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-VALUE-SHAPE");
    }

    #[test]
    fn refuse_bad_value_shapes() {
        for value in ["[1,2,3,4,5]", "\"x\"", "[]", "true"] {
            let keys = format!("{{\"frame\":0,\"interp\":\"step\",\"value\":{value}}}");
            let err = parse_clip2(&doc(&chan_json(&keys))).expect_err("must refuse");
            assert_eq!(err.code(), "TG-CLIP-EVAL-VALUE-SHAPE", "value {value}");
        }
    }

    #[test]
    fn refuse_too_many_channels() {
        let one = chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":1}");
        let many = vec![one; CLIP_EVAL_CHANNELS_MAX + 1].join(",");
        let err = parse_clip2(&doc(&many)).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TOO-MANY-CHANNELS");
    }

    #[test]
    fn refuse_too_many_keys_total() {
        let mut keys = String::new();
        for frame in 0..=CLIP_EVAL_KEYS_TOTAL_MAX {
            if frame > 0 {
                keys.push(',');
            }
            keys.push_str(&format!(
                "{{\"frame\":{frame},\"interp\":\"step\",\"value\":1}}"
            ));
        }
        let err = parse_clip2(&doc(&chan_json(&keys))).expect_err("must refuse");
        assert_eq!(err.code(), "TG-CLIP-EVAL-TOO-MANY-KEYS");
    }

    fn doc_with_loop(loop_json: &str) -> Vec<u8> {
        String::from_utf8(doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1}",
        )))
        .expect("utf8")
        .replace(
            "\"loop\":{\"start\":0,\"end\":10}",
            &format!("\"loop\":{loop_json}"),
        )
        .into_bytes()
    }

    #[test]
    fn parse_accepts_a_null_loop() {
        let clip = parse_clip2(&doc_with_loop("null")).expect("null loop parses");
        assert_eq!(clip.loop_range, None);
        assert_eq!(clip.range, FrameRange { start: 0, end: 10 });
        assert_eq!(clip.channels[0].sample(0.0), vec![1.0]);
    }

    #[test]
    fn parse_accepts_an_absent_loop() {
        let text = String::from_utf8(doc(&chan_json(
            "{\"frame\":0,\"interp\":\"step\",\"value\":1}",
        )))
        .expect("utf8")
        .replace("\"loop\":{\"start\":0,\"end\":10},", "");
        let clip = parse_clip2(text.as_bytes()).expect("absent loop parses");
        assert_eq!(clip.loop_range, None);
    }

    #[test]
    fn parse_reads_a_loop_object() {
        let bytes = doc(&chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":1}"));
        let clip = parse_clip2(&bytes).expect("parse");
        assert_eq!(clip.loop_range, Some(FrameRange { start: 0, end: 10 }));
    }

    #[test]
    fn refuse_non_object_loop_values() {
        for value in ["5", "\"x\"", "[0,10]", "true"] {
            let err = parse_clip2(&doc_with_loop(value)).expect_err("must refuse");
            assert_eq!(err.code(), "TG-CLIP-EVAL-LOOP-TYPE", "loop {value}");
        }
    }

    #[test]
    fn refuse_loop_outside_the_clip_range() {
        // Past the range end, before the range start, empty,
        // and inverted: none names a non-empty sub-range.
        for value in [
            "{\"start\":0,\"end\":11}",
            "{\"start\":-1,\"end\":5}",
            "{\"start\":5,\"end\":5}",
            "{\"start\":8,\"end\":3}",
        ] {
            let err = parse_clip2(&doc_with_loop(value)).expect_err("must refuse");
            assert_eq!(err.code(), "TG-CLIP-EVAL-RANGE", "loop {value}");
        }
    }

    #[test]
    fn refuse_malformed_loop_object_as_not_json() {
        for value in ["{\"start\":0}", "{\"start\":\"0\",\"end\":10}"] {
            let err = parse_clip2(&doc_with_loop(value)).expect_err("must refuse");
            assert_eq!(err.code(), "TG-CLIP-EVAL-NOT-JSON", "loop {value}");
        }
    }

    #[test]
    fn effective_frame_clamps_and_holds_without_a_loop() {
        let clip = parse_clip2(&doc_with_loop("null")).expect("parse");
        assert_eq!(clip.effective_frame(-3.0), 0.0);
        assert_eq!(clip.effective_frame(4.5), 4.5);
        assert_eq!(clip.effective_frame(10.0), 10.0);
        assert_eq!(clip.effective_frame(250.0), 10.0);
    }

    #[test]
    fn effective_frame_wraps_inside_a_loop() {
        let bytes = doc(&chan_json("{\"frame\":0,\"interp\":\"step\",\"value\":1}"));
        let clip = parse_clip2(&bytes).expect("parse");
        assert_eq!(clip.effective_frame(7.5), 7.5);
        assert_eq!(clip.effective_frame(10.0), 10.0);
        assert_eq!(clip.effective_frame(13.0), 3.0);
        assert_eq!(clip.effective_frame(25.0), 5.0);
    }

    #[test]
    fn null_loop_clip_holds_its_final_pose_past_the_end() {
        // The 2026-11-30 ruling in gate form: a non-looping
        // clip evaluated past its end holds the range-end
        // pose. The looped twin of the same document is the
        // differing-input control — it wraps instead of
        // holding, which proves the hold comes from the null
        // loop's clamp, not from the sampler's end hold.
        let keys = "{\"frame\":0,\"interp\":\"linear\",\"value\":0},\
                    {\"frame\":10,\"interp\":\"step\",\"value\":2}";
        let text = String::from_utf8(doc(&chan_json(keys))).expect("utf8");
        let null_text = text.replace("\"loop\":{\"start\":0,\"end\":10}", "\"loop\":null");
        let clip = parse_clip2(null_text.as_bytes()).expect("null loop parses");
        assert_eq!(clip.loop_range, None);
        let end_pose = clip.channels[0].sample(clip.effective_frame(10.0));
        assert_eq!(end_pose, vec![2.0]);
        for t in [10.5, 37.5, 1000.0] {
            assert_eq!(
                clip.channels[0].sample(clip.effective_frame(t)),
                end_pose,
                "t={t}"
            );
        }
        let looping = parse_clip2(text.as_bytes()).expect("loop parses");
        assert_eq!(looping.loop_range, Some(FrameRange { start: 0, end: 10 }));
        let wrapped = looping.channels[0].sample(looping.effective_frame(37.5));
        assert_eq!(wrapped, vec![1.5]);
        assert_ne!(wrapped, end_pose);
    }
}
