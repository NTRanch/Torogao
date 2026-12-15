//! Per-clip event mining over candidate measure data.
//!
//! A candidate measure set ([`ClipMeasure`]) is what a render or a
//! reference clip has been *measured* into: evenly spaced scalar
//! channels, discrete state series, and a per-frame draw order. This
//! module mines that data into a timestamped event index — state
//! transitions, holds, peaks, draw-order changes and visibility
//! switches — and measures the dynamics of a single transition on a
//! linked channel (rise, onset-to-settle, overshoot). The audit
//! suite ([`crate::ref_audit`]) consumes both; the event index also
//! stands alone beside a verdict pack, so a flat pass/fail gate can
//! be localised to the frame and plane where something changed.
//!
//! Definitions are fixed and documented here, because rows derived
//! from them are only comparable while the definitions hold:
//!
//! - A channel is *held* over a step when the frame-to-frame change
//!   is within the hold epsilon; the held fraction is the share of
//!   steps that are held.
//! - A *hold* event is a maximal run of held steps lasting at least
//!   the minimum hold time.
//! - A *peak* is a local extremum whose prominence reaches the
//!   configured prominence floor.
//! - Transition dynamics are measured on the samples of the linked
//!   channel across one state change: onset is the last sample time
//!   still within the settle band of the old level before departure;
//!   settle is the first sample time within the settle band of the
//!   new level that begins a run staying in band to the end of the
//!   new state's run; rise is the 10–90% crossing interval of the
//!   travel, linearly interpolated between samples; overshoot is the
//!   largest excursion past the new level, as a ratio of the travel.
//!
//! Bounds: frames, channels and state series are capped (see the
//! `*_MAX` constants); every sample must be finite.

use crate::ref_registry::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Wire schema identifier for a candidate measure document.
pub const CANDIDATE_SCHEMA: &str = "torogao-ref-audit-candidate/1";
/// Wire schema identifier for a mined event index document.
pub const EVENTS_SCHEMA: &str = "torogao-clip-events/1";

/// Maximum frames in one measure set.
pub const FRAMES_MAX: usize = 1_000_000;
/// Maximum scalar channels in one measure set.
pub const CHANNELS_MAX: usize = 64;
/// Maximum state series in one measure set.
pub const STATE_SERIES_MAX: usize = 16;
/// Maximum planes in the draw-order universe.
pub const ORDER_PLANES_MAX: usize = 128;
/// Maximum events the miner will emit for one clip.
pub const EVENTS_MAX: usize = 100_000;
/// Maximum frames searched for a transition's settle.
pub const TRANSITION_WINDOW_FRAMES_MAX: usize = 1_000_000;

/// One evenly spaced scalar channel of a measure set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelSeries {
    /// Channel name (e.g. "face_travel_px", "blush").
    pub name: String,
    /// Unit label (e.g. "px", "ratio"); informational.
    pub unit: String,
    /// One sample per frame, in frame order.
    pub samples: Vec<f64>,
}

/// One evenly spaced discrete state series of a measure set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSeries {
    /// Series name (e.g. "face_state").
    pub name: String,
    /// One state label per frame, in frame order.
    pub samples: Vec<String>,
}

/// Per-frame draw order over a fixed plane universe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawOrderSeries {
    /// Every plane the take can draw.
    pub planes: Vec<String>,
    /// One back-to-front order per frame; a plane absent from a
    /// frame's list is not drawn in that frame.
    pub frames: Vec<Vec<String>>,
}

/// A candidate measure set: the measured form of one render or
/// reference clip, at a fixed frame step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipMeasure {
    /// Must equal [`CANDIDATE_SCHEMA`].
    pub schema: String,
    /// What was measured (render id, clip id).
    pub subject: String,
    /// Frame step in milliseconds; must be positive and finite.
    pub dt_ms: f64,
    /// Scalar channels (may be empty).
    pub channels: Vec<ChannelSeries>,
    /// State series (may be empty).
    pub states: Vec<StateSeries>,
    /// Draw order over the take, when measured.
    pub draw_order: Option<DrawOrderSeries>,
}

impl ClipMeasure {
    /// Number of frames in the set (the length of the first series;
    /// validation guarantees all series agree).
    pub fn frame_count(&self) -> usize {
        if let Some(channel) = self.channels.first() {
            return channel.samples.len();
        }
        if let Some(series) = self.states.first() {
            return series.samples.len();
        }
        if let Some(order) = &self.draw_order {
            return order.frames.len();
        }
        0
    }

    /// Look up a channel by name.
    pub fn channel(&self, name: &str) -> Option<&ChannelSeries> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Look up a state series by name.
    pub fn state_series(&self, name: &str) -> Option<&StateSeries> {
        self.states.iter().find(|s| s.name == name)
    }

    /// Parse and validate a candidate measure document from JSON text.
    pub fn parse(text: &str) -> Result<ClipMeasure, MeasureError> {
        let measure: ClipMeasure =
            serde_json::from_str(text).map_err(|e| MeasureError::Parse(e.to_string()))?;
        measure.validate()?;
        Ok(measure)
    }

    /// Serialize to JSON text.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("measure serialization cannot fail")
    }

    /// Validate the measure set's structural rules.
    pub fn validate(&self) -> Result<(), MeasureError> {
        if self.schema != CANDIDATE_SCHEMA {
            return Err(MeasureError::SchemaMismatch(self.schema.clone()));
        }
        if !self.dt_ms.is_finite() || self.dt_ms <= 0.0 {
            return Err(MeasureError::BadDt(self.dt_ms));
        }
        if self.channels.len() > CHANNELS_MAX {
            return Err(MeasureError::TooMany {
                what: "channels",
                count: self.channels.len(),
                max: CHANNELS_MAX,
            });
        }
        if self.states.len() > STATE_SERIES_MAX {
            return Err(MeasureError::TooMany {
                what: "state series",
                count: self.states.len(),
                max: STATE_SERIES_MAX,
            });
        }
        let mut lengths: Vec<usize> = Vec::new();
        for channel in &self.channels {
            if channel.samples.len() > FRAMES_MAX {
                return Err(MeasureError::TooMany {
                    what: "frames",
                    count: channel.samples.len(),
                    max: FRAMES_MAX,
                });
            }
            if channel.samples.iter().any(|v| !v.is_finite()) {
                return Err(MeasureError::NonFiniteSample {
                    channel: channel.name.clone(),
                });
            }
            lengths.push(channel.samples.len());
        }
        for series in &self.states {
            lengths.push(series.samples.len());
        }
        if let Some(order) = &self.draw_order {
            if order.planes.len() > ORDER_PLANES_MAX {
                return Err(MeasureError::TooMany {
                    what: "draw-order planes",
                    count: order.planes.len(),
                    max: ORDER_PLANES_MAX,
                });
            }
            lengths.push(order.frames.len());
            let universe: std::collections::BTreeSet<&str> =
                order.planes.iter().map(String::as_str).collect();
            for frame in &order.frames {
                if frame.len() > ORDER_PLANES_MAX {
                    return Err(MeasureError::TooMany {
                        what: "planes in one frame",
                        count: frame.len(),
                        max: ORDER_PLANES_MAX,
                    });
                }
                for plane in frame {
                    if !universe.contains(plane.as_str()) {
                        return Err(MeasureError::UnknownPlane(plane.clone()));
                    }
                }
            }
        }
        if lengths.iter().any(|&len| len != lengths[0]) && !lengths.is_empty() {
            return Err(MeasureError::LengthMismatch);
        }
        if self.frame_count() == 0 {
            return Err(MeasureError::Empty);
        }
        Ok(())
    }
}

/// Why a candidate measure document was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum MeasureError {
    /// The JSON did not parse or did not match the schema shape.
    Parse(String),
    /// `schema` was not [`CANDIDATE_SCHEMA`].
    SchemaMismatch(String),
    /// `dt_ms` was not positive and finite.
    BadDt(f64),
    /// A collection exceeded its named bound.
    TooMany {
        /// Which collection.
        what: &'static str,
        /// How many entries it carried.
        count: usize,
        /// The bound it exceeded.
        max: usize,
    },
    /// A channel carried a NaN or infinite sample.
    NonFiniteSample {
        /// The offending channel.
        channel: String,
    },
    /// Series in one document disagreed on frame count.
    LengthMismatch,
    /// A draw-order frame named a plane outside the universe.
    UnknownPlane(String),
    /// The document carried no frames at all.
    Empty,
}

impl fmt::Display for MeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeasureError::Parse(msg) => write!(f, "measure parse failed: {msg}"),
            MeasureError::SchemaMismatch(found) => {
                write!(
                    f,
                    "measure schema mismatch: found {found:?}, want {CANDIDATE_SCHEMA:?}"
                )
            }
            MeasureError::BadDt(dt) => write!(f, "measure dt_ms must be positive: {dt}"),
            MeasureError::TooMany { what, count, max } => {
                write!(f, "measure {what} count {count} exceeds bound {max}")
            }
            MeasureError::NonFiniteSample { channel } => {
                write!(f, "measure channel {channel} carries a non-finite sample")
            }
            MeasureError::LengthMismatch => {
                write!(f, "measure series disagree on frame count")
            }
            MeasureError::UnknownPlane(plane) => {
                write!(f, "draw order names plane outside the universe: {plane}")
            }
            MeasureError::Empty => write!(f, "measure set carries no frames"),
        }
    }
}

impl std::error::Error for MeasureError {}

/// Parameters for the event miner. Defaults match the module docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MineParams {
    /// Frame-to-frame change at or below this counts as held.
    pub hold_epsilon: f64,
    /// Minimum duration of a hold event, in ms.
    pub min_hold_ms: f64,
    /// Settle band as a fraction of a transition's travel.
    pub settle_band_frac: f64,
    /// Minimum prominence for a peak event.
    pub peak_prominence: f64,
}

impl Default for MineParams {
    fn default() -> Self {
        MineParams {
            hold_epsilon: 0.5,
            min_hold_ms: 100.0,
            settle_band_frac: 0.05,
            peak_prominence: 1.0,
        }
    }
}

/// What kind of event was mined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipEventKind {
    /// A state series changed value.
    StateTransition,
    /// A channel stayed within the hold epsilon for a while.
    Hold,
    /// A channel reached a prominent local extremum.
    Peak,
    /// The draw order changed between two frames.
    DrawOrderChange,
    /// A plane appeared in or vanished from the draw order.
    VisibilityChange,
}

/// One mined event, timestamped in ms from clip start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEvent {
    /// Event kind.
    pub kind: ClipEventKind,
    /// Channel or series the event belongs to ("draw_order" for
    /// order and visibility events).
    pub channel: String,
    /// Start time in ms.
    pub start_ms: f64,
    /// End time in ms (equal to start for instantaneous events).
    pub end_ms: f64,
    /// Kind-specific magnitude: travel for a transition, mean level
    /// for a hold, extremum value for a peak, first differing rank
    /// for a draw-order change.
    pub magnitude: f64,
    /// Human-readable localisation (states, planes, frame indices).
    pub detail: String,
}

/// A mined event index for one clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEvents {
    /// [`EVENTS_SCHEMA`].
    pub schema: String,
    /// Subject of the source measure set.
    pub subject: String,
    /// The mined events, in time order.
    pub events: Vec<ClipEvent>,
    /// SHA-256 over the canonical serialization with this field cleared.
    pub digest: Option<String>,
}

impl ClipEvents {
    /// Serialize to JSON text.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("event index serialization cannot fail")
    }

    /// Digest over the canonical event index (digest field cleared).
    pub fn freeze_digest(&self) -> String {
        let mut cleared = self.clone();
        cleared.digest = None;
        let value = serde_json::to_value(&cleared).expect("event index serialization");
        sha256_hex(crate::ref_registry::canonical_json(&value).as_bytes())
    }
}

/// Mine the event index of one measure set.
///
/// Events are emitted in a deterministic order: by start time, then
/// by kind rank, then by channel name. The output is capped at
/// [`EVENTS_MAX`]; a set that would exceed the cap is refused with
/// [`MeasureError::TooMany`] rather than silently truncated.
pub fn mine_events(measure: &ClipMeasure, params: &MineParams) -> Result<ClipEvents, MeasureError> {
    measure.validate()?;
    let dt = measure.dt_ms;
    let mut events: Vec<ClipEvent> = Vec::new();
    for series in &measure.states {
        mine_state_transitions(series, dt, &mut events);
    }
    for channel in &measure.channels {
        mine_holds(channel, dt, params, &mut events);
        mine_peaks(channel, dt, params, &mut events);
    }
    if let Some(order) = &measure.draw_order {
        mine_draw_order(order, dt, &mut events);
    }
    if events.len() > EVENTS_MAX {
        return Err(MeasureError::TooMany {
            what: "events",
            count: events.len(),
            max: EVENTS_MAX,
        });
    }
    events.sort_by(|a, b| {
        a.start_ms
            .partial_cmp(&b.start_ms)
            .expect("event times are finite")
            .then(kind_rank(a.kind).cmp(&kind_rank(b.kind)))
            .then(a.channel.cmp(&b.channel))
            .then(a.detail.cmp(&b.detail))
    });
    let mut index = ClipEvents {
        schema: EVENTS_SCHEMA.to_string(),
        subject: measure.subject.clone(),
        events,
        digest: None,
    };
    index.digest = Some(index.freeze_digest());
    Ok(index)
}

fn kind_rank(kind: ClipEventKind) -> u8 {
    match kind {
        ClipEventKind::StateTransition => 0,
        ClipEventKind::DrawOrderChange => 1,
        ClipEventKind::VisibilityChange => 2,
        ClipEventKind::Hold => 3,
        ClipEventKind::Peak => 4,
    }
}

fn mine_state_transitions(series: &StateSeries, dt: f64, events: &mut Vec<ClipEvent>) {
    for index in 1..series.samples.len() {
        let (from, to) = (&series.samples[index - 1], &series.samples[index]);
        if from != to {
            events.push(ClipEvent {
                kind: ClipEventKind::StateTransition,
                channel: series.name.clone(),
                start_ms: index as f64 * dt,
                end_ms: index as f64 * dt,
                magnitude: 1.0,
                detail: format!("frame {index}: {from} -> {to}"),
            });
        }
    }
}

fn mine_holds(channel: &ChannelSeries, dt: f64, params: &MineParams, events: &mut Vec<ClipEvent>) {
    let samples = &channel.samples;
    if samples.len() < 2 {
        return;
    }
    let mut run_start = 0usize;
    let mut index = 1usize;
    while index <= samples.len() {
        let held = index < samples.len()
            && (samples[index] - samples[index - 1]).abs() <= params.hold_epsilon;
        if !held {
            // The held run covers samples [run_start, index - 1]; its
            // duration is the span of its steps.
            let duration_ms = (index - 1 - run_start) as f64 * dt;
            if duration_ms >= params.min_hold_ms && index - 1 > run_start {
                let run = &samples[run_start..index];
                let mean = run.iter().sum::<f64>() / run.len() as f64;
                events.push(ClipEvent {
                    kind: ClipEventKind::Hold,
                    channel: channel.name.clone(),
                    start_ms: run_start as f64 * dt,
                    end_ms: (index - 1) as f64 * dt,
                    magnitude: mean,
                    detail: format!(
                        "frames {}..={} held within {}",
                        run_start,
                        index - 1,
                        params.hold_epsilon
                    ),
                });
            }
            run_start = index;
        }
        index += 1;
    }
}

fn mine_peaks(channel: &ChannelSeries, dt: f64, params: &MineParams, events: &mut Vec<ClipEvent>) {
    let samples = &channel.samples;
    for index in 1..samples.len().saturating_sub(1) {
        let (prev, value, next) = (samples[index - 1], samples[index], samples[index + 1]);
        let is_max = value >= prev && value > next;
        let is_min = value <= prev && value < next;
        if !is_max && !is_min {
            continue;
        }
        let prominence = if is_max {
            value - prev.max(next)
        } else {
            prev.min(next) - value
        };
        if prominence < params.peak_prominence {
            continue;
        }
        events.push(ClipEvent {
            kind: ClipEventKind::Peak,
            channel: channel.name.clone(),
            start_ms: index as f64 * dt,
            end_ms: index as f64 * dt,
            magnitude: value,
            detail: format!(
                "frame {index}: local {} with prominence {prominence}",
                if is_max { "maximum" } else { "minimum" }
            ),
        });
    }
}

fn mine_draw_order(order: &DrawOrderSeries, dt: f64, events: &mut Vec<ClipEvent>) {
    for index in 1..order.frames.len() {
        let (prev, next) = (&order.frames[index - 1], &order.frames[index]);
        if prev == next {
            continue;
        }
        let prev_set: std::collections::BTreeSet<&str> = prev.iter().map(String::as_str).collect();
        let next_set: std::collections::BTreeSet<&str> = next.iter().map(String::as_str).collect();
        for plane in next_set.difference(&prev_set) {
            events.push(ClipEvent {
                kind: ClipEventKind::VisibilityChange,
                channel: "draw_order".to_string(),
                start_ms: index as f64 * dt,
                end_ms: index as f64 * dt,
                magnitude: 1.0,
                detail: format!("frame {index}: plane {plane} appears"),
            });
        }
        for plane in prev_set.difference(&next_set) {
            events.push(ClipEvent {
                kind: ClipEventKind::VisibilityChange,
                channel: "draw_order".to_string(),
                start_ms: index as f64 * dt,
                end_ms: index as f64 * dt,
                magnitude: 0.0,
                detail: format!("frame {index}: plane {plane} vanishes"),
            });
        }
        if prev_set == next_set {
            // Same planes, different order: localise the first rank
            // whose occupant changed.
            let rank = prev
                .iter()
                .zip(next.iter())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            events.push(ClipEvent {
                kind: ClipEventKind::DrawOrderChange,
                channel: "draw_order".to_string(),
                start_ms: index as f64 * dt,
                end_ms: index as f64 * dt,
                magnitude: rank as f64,
                detail: format!(
                    "frame {index}: order changes at rank {rank} ({} over {})",
                    next[rank], prev[rank]
                ),
            });
        }
    }
}

/// The measured dynamics of one transition on a linked channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionDynamics {
    /// 10–90% rise time of the travel, in ms.
    pub rise_10_90_ms: f64,
    /// Onset-to-settle time, in ms (see module docs for definitions).
    pub onset_to_settle_ms: f64,
    /// Largest excursion past the new level, as a ratio of travel.
    pub overshoot_ratio: f64,
    /// Onset time in ms from clip start.
    pub onset_ms: f64,
    /// Signed travel (new level minus old level), in channel units.
    pub travel: f64,
}

/// Measure the dynamics of the state change whose first new-state
/// frame is `change_index`, on the linked channel `samples`.
///
/// `old_level` is the channel's value at the last old-state frame;
/// `new_level` is the channel's value at the last frame of the new
/// state's run (`run_end`, exclusive). Returns `None` when the
/// channel does not travel (both levels equal within f64 epsilon) —
/// a discrete relabel with no channel motion is not a measurable
/// transition on that channel.
pub fn transition_dynamics(
    samples: &[f64],
    dt_ms: f64,
    change_index: usize,
    run_end: usize,
    settle_band_frac: f64,
) -> Option<TransitionDynamics> {
    if change_index == 0 || change_index >= samples.len() || run_end <= change_index {
        return None;
    }
    let end = run_end.min(samples.len()).min(
        change_index
            .checked_add(TRANSITION_WINDOW_FRAMES_MAX)
            .expect("window bound addition cannot overflow"),
    );
    let old_level = samples[change_index - 1];
    let new_level = samples[end - 1];
    let travel = new_level - old_level;
    if travel.abs() <= f64::EPSILON {
        return None;
    }
    let band = settle_band_frac * travel.abs();
    let direction = travel.signum();
    // Onset: the last sample at or after the change's predecessor
    // that still lies within the band of the old level — the sample
    // just before the signal departs the band for the window.
    let mut onset_index = change_index - 1;
    while onset_index + 1 < end && (samples[onset_index + 1] - old_level).abs() <= band {
        onset_index += 1;
    }
    let onset_ms = onset_index as f64 * dt_ms;
    // Settle: the first sample after the last out-of-band sample in
    // the window, provided it lies within the band of the new level.
    // (One backward scan; the naive per-candidate rescan is O(n^2).)
    let last_out_of_band = samples[change_index..end]
        .iter()
        .rposition(|sample| (sample - new_level).abs() > band)
        .map(|offset| change_index + offset);
    let settle_index = match last_out_of_band {
        None => change_index,
        Some(index) => index + 1,
    };
    if settle_index >= end || (samples[settle_index] - new_level).abs() > band {
        return None;
    }
    let settle_ms = settle_index as f64 * dt_ms;
    // Rise: interpolated crossings of the 10% and 90% levels between
    // onset and settle (search the whole window; crossings are
    // monotone-side by construction of the levels).
    let level10 = old_level + 0.1 * travel;
    let level90 = old_level + 0.9 * travel;
    let t10 = crossing_time(samples, dt_ms, onset_index, end, level10, direction)?;
    let t90 = crossing_time(samples, dt_ms, onset_index, end, level90, direction)?;
    // Overshoot: largest excursion past the new level in the travel
    // direction, over the window.
    let mut overshoot = 0.0f64;
    for sample in &samples[change_index..end] {
        let past = (sample - new_level) * direction;
        if past > overshoot {
            overshoot = past;
        }
    }
    Some(TransitionDynamics {
        rise_10_90_ms: t90 - t10,
        onset_to_settle_ms: settle_ms - onset_ms,
        overshoot_ratio: overshoot / travel.abs(),
        onset_ms,
        travel,
    })
}

/// First interpolated time the signal crosses `level` in the travel
/// direction, scanning samples `[from, end)`.
fn crossing_time(
    samples: &[f64],
    dt_ms: f64,
    from: usize,
    end: usize,
    level: f64,
    direction: f64,
) -> Option<f64> {
    let window = &samples[from..end];
    for (offset, pair) in window.windows(2).enumerate() {
        let index = from + offset;
        let (a, b) = (pair[0], pair[1]);
        let crossed = (direction > 0.0 && a < level && b >= level)
            || (direction < 0.0 && a > level && b <= level);
        if crossed {
            let frac = if (b - a).abs() <= f64::EPSILON {
                0.0
            } else {
                (level - a) / (b - a)
            };
            return Some((index as f64 + frac.clamp(0.0, 1.0)) * dt_ms);
        }
        if a == level {
            return Some(index as f64 * dt_ms);
        }
    }
    None
}

/// The held fraction of a channel: the share of frame-to-frame steps
/// whose change is within `hold_epsilon`. A channel with fewer than
/// two samples has no steps and yields `None`.
pub fn held_fraction(samples: &[f64], hold_epsilon: f64) -> Option<f64> {
    if samples.len() < 2 {
        return None;
    }
    let held = samples
        .windows(2)
        .filter(|pair| (pair[1] - pair[0]).abs() <= hold_epsilon)
        .count();
    Some(held as f64 / (samples.len() - 1) as f64)
}
