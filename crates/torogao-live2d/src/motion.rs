//! Motion playback: `.motion3.json` curve evaluation and
//! the fading player.
//!
//! A motion3 document carries curves of segments over
//! time. Each curve opens with an initial point, then a
//! run of segments, each led by its kind: 0 linear, 1
//! Bezier, 2 stepped, 3 inverse-stepped. The player
//! advances a clip, wraps it when the clip loops, and
//! blends curve values against the values the parameters
//! held when playback started, under the clip's fade-in
//! (and, for one-shot clips, fade-out) ramps.
//!
//! Only Parameter curves drive parameters. PartOpacity
//! and Model curves are counted in the player's report
//! with their reasons — the evaluator has no part-opacity
//! surface, and Model curves do not name parameters —
//! never silently dropped.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::{Live2dError, Result};

/// One curve segment; the variant carries the segment's
/// end point (and, for Bezier, its control points). The
/// segment's start point is the previous segment's end,
/// or the curve's initial point.
#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Linear {
        t: f32,
        v: f32,
    },
    Bezier {
        c1: (f32, f32),
        c2: (f32, f32),
        t: f32,
        v: f32,
    },
    Stepped {
        t: f32,
        v: f32,
    },
    InverseStepped {
        t: f32,
        v: f32,
    },
}

impl Segment {
    /// The segment's end point (time, value).
    pub fn end(&self) -> (f32, f32) {
        match *self {
            Segment::Linear { t, v }
            | Segment::Stepped { t, v }
            | Segment::InverseStepped { t, v } => (t, v),
            Segment::Bezier { t, v, .. } => (t, v),
        }
    }

    /// Points the segment contributes to the document's
    /// point count, beyond the curve's initial point.
    fn point_count(&self) -> usize {
        match self {
            Segment::Bezier { .. } => 3,
            _ => 1,
        }
    }
}

/// One curve of a motion clip.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionCurve {
    /// "Parameter", "PartOpacity", or "Model".
    pub target: String,
    /// The parameter (or part) the curve names.
    pub id: String,
    /// The initial point (time, value).
    pub start: (f32, f32),
    pub segments: Vec<Segment>,
}

impl MotionCurve {
    /// The curve's value at time `t`: the initial value
    /// before the initial point, the last segment's end
    /// value after the curve ends, and the segment rules
    /// between. A stepped segment holds its start value
    /// until its end point; an inverse-stepped segment
    /// holds its end value from just after its start
    /// point (at a shared boundary point the shared value
    /// wins).
    pub fn value_at(&self, t: f32) -> f32 {
        if t <= self.start.0 || self.segments.is_empty() {
            return self.start.1;
        }
        let mut start = self.start;
        let last = self.segments.len() - 1;
        for (index, segment) in self.segments.iter().enumerate() {
            let end = segment.end();
            if t < end.0 || (index == last && t <= end.0) {
                return segment_value(segment, start, t);
            }
            start = end;
        }
        start.1
    }
}

/// Evaluate one segment at time `t`, given its start
/// point.
fn segment_value(segment: &Segment, start: (f32, f32), t: f32) -> f32 {
    match *segment {
        Segment::Linear { t: et, v: ev } => {
            if et <= start.0 {
                ev
            } else {
                start.1 + (ev - start.1) * (t - start.0) / (et - start.0)
            }
        }
        Segment::Bezier {
            c1,
            c2,
            t: et,
            v: ev,
        } => {
            // Solve the time cubic for the curve parameter
            // by bisection (a fixed 24 rounds: deterministic,
            // and far past f32 precision on any authored
            // segment), then read the value cubic.
            let cubic = |u: f32, p0: f32, p1: f32, p2: f32, p3: f32| {
                let w = 1.0 - u;
                w * w * w * p0 + 3.0 * w * w * u * p1 + 3.0 * w * u * u * p2 + u * u * u * p3
            };
            let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if cubic(mid, start.0, c1.0, c2.0, et) < t {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            cubic((lo + hi) / 2.0, start.1, c1.1, c2.1, ev)
        }
        Segment::Stepped { t: et, v: ev } => {
            if t >= et {
                ev
            } else {
                start.1
            }
        }
        Segment::InverseStepped { t: _, v: ev } => {
            if t <= start.0 {
                start.1
            } else {
                ev
            }
        }
    }
}

/// A parsed motion3 document.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionClip {
    pub duration: f32,
    pub fps: f32,
    pub looping: bool,
    pub curves: Vec<MotionCurve>,
}

impl MotionClip {
    /// Parse a motion3 document. Segment structure is
    /// decoded whole or refused by name; Meta counts, when
    /// present, must reconcile with the body.
    pub fn from_json(document: &Value) -> Result<MotionClip> {
        let meta = document.get("Meta");
        let meta_f32 = |key: &str, fallback: f32| -> f32 {
            meta.and_then(|meta| meta.get(key))
                .and_then(Value::as_f64)
                .map_or(fallback, |value| value as f32)
        };
        let curves_json = document
            .get("Curves")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Live2dError::invalid_model("motion3 document carries no Curves array")
            })?;
        let mut curves = Vec::with_capacity(curves_json.len());
        for curve_json in curves_json {
            curves.push(parse_curve(curve_json)?);
        }
        if let Some(meta) = meta {
            let check = |key: &str, actual: usize| -> Result<()> {
                if let Some(expected) = meta.get(key).and_then(Value::as_u64) {
                    if expected as usize != actual {
                        return Err(Live2dError::invalid_model(format!(
                            "motion3 Meta {key} is {expected} but the body carries {actual}"
                        )));
                    }
                }
                Ok(())
            };
            check("CurveCount", curves.len())?;
            check(
                "TotalSegmentCount",
                curves.iter().map(|c| c.segments.len()).sum(),
            )?;
            check(
                "TotalPointCount",
                curves
                    .iter()
                    .map(|c| 1 + c.segments.iter().map(Segment::point_count).sum::<usize>())
                    .sum(),
            )?;
        }
        Ok(MotionClip {
            duration: meta_f32("Duration", 0.0),
            fps: meta_f32("Fps", 30.0),
            looping: meta
                .and_then(|meta| meta.get("Loop"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            curves,
        })
    }
}

/// Slice one segment's values out of a curve's raw
/// segment array, or refuse: the array ends mid-segment.
fn take_segment<'a>(raw: &'a [f32], at: usize, count: usize, what: &str) -> Result<&'a [f32]> {
    raw.get(at..at + count)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} Segments ends mid-segment")))
}

fn parse_curve(curve: &Value) -> Result<MotionCurve> {
    let target = curve
        .get("Target")
        .and_then(Value::as_str)
        .ok_or_else(|| Live2dError::invalid_model("motion3 curve carries no Target"))?
        .to_string();
    let id = curve
        .get("Id")
        .and_then(Value::as_str)
        .ok_or_else(|| Live2dError::invalid_model("motion3 curve carries no Id"))?
        .to_string();
    let what = format!("motion3 curve {id}");
    let raw: Vec<f32> = curve
        .get("Segments")
        .and_then(Value::as_array)
        .ok_or_else(|| Live2dError::invalid_model(format!("{what} carries no Segments array")))?
        .iter()
        .map(|value| {
            value.as_f64().map(|number| number as f32).ok_or_else(|| {
                Live2dError::invalid_model(format!("{what} Segments holds a non-number"))
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if raw.len() < 2 {
        return Err(Live2dError::invalid_model(format!(
            "{what} Segments does not hold an initial point"
        )));
    }
    let start = (raw[0], raw[1]);
    let mut segments = Vec::new();
    let mut at = 2_usize;
    while at < raw.len() {
        let kind = raw[at] as i32;
        match kind {
            0 => {
                let values = take_segment(&raw, at + 1, 2, &what)?;
                segments.push(Segment::Linear {
                    t: values[0],
                    v: values[1],
                });
                at += 3;
            }
            1 => {
                let values = take_segment(&raw, at + 1, 6, &what)?;
                segments.push(Segment::Bezier {
                    c1: (values[0], values[1]),
                    c2: (values[2], values[3]),
                    t: values[4],
                    v: values[5],
                });
                at += 7;
            }
            2 => {
                let values = take_segment(&raw, at + 1, 2, &what)?;
                segments.push(Segment::Stepped {
                    t: values[0],
                    v: values[1],
                });
                at += 3;
            }
            3 => {
                let values = take_segment(&raw, at + 1, 2, &what)?;
                segments.push(Segment::InverseStepped {
                    t: values[0],
                    v: values[1],
                });
                at += 3;
            }
            other => {
                return Err(Live2dError::unsupported(format!(
                    "{what} segment kind {other} is not 0, 1, 2, or 3"
                )));
            }
        }
    }
    Ok(MotionCurve {
        target,
        id,
        start,
        segments,
    })
}

/// A clip in playback: the clip, the playhead, and the
/// parameter values playback started from.
#[derive(Debug, Clone)]
pub struct MotionPlayer {
    pub clip: MotionClip,
    /// Seconds into the clip.
    pub time: f32,
    /// Set when a one-shot clip reaches its end.
    pub finished: bool,
    /// Curves that cannot drive parameters, counted per
    /// reason.
    pub unapplied: BTreeMap<&'static str, usize>,
    start_values: BTreeMap<String, f32>,
    fade_in: f32,
    fade_out: f32,
}

impl MotionPlayer {
    /// Start playback of a clip from the given parameter
    /// values (parameter ID → value), with fade-in and
    /// fade-out ramps in seconds (0 = no ramp). A parameter
    /// the start map does not name blends from the curve's
    /// own initial value.
    pub fn new(
        clip: MotionClip,
        start_values: BTreeMap<String, f32>,
        fade_in: f32,
        fade_out: f32,
    ) -> MotionPlayer {
        let mut unapplied: BTreeMap<&'static str, usize> = BTreeMap::new();
        for curve in &clip.curves {
            let reason = match curve.target.as_str() {
                "Parameter" => continue,
                "PartOpacity" => "part opacity has no evaluation surface",
                "Model" => "model curves do not name parameters",
                _ => "unknown curve target",
            };
            *unapplied.entry(reason).or_insert(0) += 1;
        }
        MotionPlayer {
            clip,
            time: 0.0,
            finished: false,
            unapplied,
            start_values,
            fade_in,
            fade_out,
        }
    }

    /// Advance the playhead by `dt` seconds. A looping
    /// clip wraps modulo its duration; a one-shot clip
    /// clamps at its duration and reports finished.
    pub fn advance(&mut self, dt: f32) {
        self.time += dt;
        if self.clip.duration > 0.0 {
            if self.clip.looping {
                self.time %= self.clip.duration;
            } else if self.time >= self.clip.duration {
                self.time = self.clip.duration;
                self.finished = true;
            }
        }
    }

    /// The current fade weight in [0, 1]: the fade-in ramp
    /// over the first `fade_in` seconds, and — one-shot
    /// clips only — the fade-out ramp over the last
    /// `fade_out` seconds.
    pub fn weight(&self) -> f32 {
        let mut weight = 1.0_f32;
        if self.fade_in > 0.0 {
            weight = weight.min((self.time / self.fade_in).clamp(0.0, 1.0));
        }
        if !self.clip.looping && self.fade_out > 0.0 && self.clip.duration > 0.0 {
            let remaining = (self.clip.duration - self.time) / self.fade_out;
            weight = weight.min(remaining.clamp(0.0, 1.0));
        }
        weight
    }

    /// The parameter overrides at the playhead: each
    /// Parameter curve's value blended from its start
    /// value under the current fade weight.
    pub fn sample(&self) -> BTreeMap<String, f32> {
        let weight = self.weight();
        let mut out = BTreeMap::new();
        for curve in &self.clip.curves {
            if curve.target != "Parameter" {
                continue;
            }
            let value = curve.value_at(self.time);
            let start = self
                .start_values
                .get(&curve.id)
                .copied()
                .unwrap_or_else(|| curve.value_at(0.0));
            out.insert(curve.id.clone(), start + (value - start) * weight);
        }
        out
    }
}
