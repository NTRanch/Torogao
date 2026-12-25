//! torogao-cine-vocab: the cinematic vocabulary (ZZZ
//! MoleMole.Timeline S8 + PipelineCamera S9 + time effects
//! S16; programme item B5).
//!
//! Three data-shaped mechanisms, built as spec data with
//! deterministic evaluation, complementing
//! `torogao-scene-systems`:
//!
//! 1. The timeline track-type catalogue ([`TrackKind`]) —
//!    animation-override, look-at, dialogue, audio,
//!    material-record and texture-sheet tracks as first-class
//!    sequencer citizens, each clip carrying a payload typed
//!    for its track kind (a kind/payload mismatch is refused).
//! 2. The camera-sequence model ([`CameraSequence`],
//!    [`CameraCollection`], [`CameraComposite`]) plus the
//!    state-event vocabulary ([`StateEvent`]) that lets a
//!    sequence drive look-at IK, time scale, input, motion
//!    blur, HUD and the black curtain as typed events.
//! 3. Time-effect tracks ([`TimeTrack`]): freeze and slow-down
//!    as keyable timeline data with a deterministic time-scale
//!    evaluator.
//!
//! Deferred (programme item): the data-oriented camera ECS
//! internals and the recorder capture/restore semantics are
//! field-resident in the census evidence and are not built
//! here.

#![forbid(unsafe_code)]

use std::fmt;

/// Hard bounds.
pub const TRACKS_MAX: usize = 4_096;
/// Hard bound on clips per track / events per sequence.
pub const CLIPS_MAX: usize = 100_000;
/// Hard bound on sequences in a collection/composite.
pub const SEQUENCES_MAX: usize = 4_096;

/// Named refusals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CineError {
    EmptyName,
    NonFiniteTime,
    NegativeTime,
    BadDuration,
    PayloadKindMismatch,
    KeysUnsorted,
    BadTimeScale,
    TooManyClips,
    TooManySequences,
    EmptySequence,
    UnknownSequence(String),
    NonFiniteValue,
}

impl fmt::Display for CineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for CineError {}

pub type CineResult<T> = Result<T, CineError>;

fn check_time(t: f32) -> CineResult<()> {
    if !t.is_finite() {
        return Err(CineError::NonFiniteTime);
    }
    if t < 0.0 {
        return Err(CineError::NegativeTime);
    }
    Ok(())
}
fn check_span(start: f32, duration: f32) -> CineResult<()> {
    check_time(start)?;
    if !duration.is_finite() || duration <= 0.0 {
        return Err(CineError::BadDuration);
    }
    Ok(())
}

// ----------------------------------------------------------------
// (i) Timeline track-type catalogue

/// The MoleMole.Timeline track catalogue, as data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrackKind {
    AnimationOverride,
    LookAt,
    Dialogue,
    Audio,
    MaterialRecord,
    TextureSheet,
}

impl TrackKind {
    pub const ALL: [TrackKind; 6] = [
        TrackKind::AnimationOverride,
        TrackKind::LookAt,
        TrackKind::Dialogue,
        TrackKind::Audio,
        TrackKind::MaterialRecord,
        TrackKind::TextureSheet,
    ];
    pub fn name(self) -> &'static str {
        match self {
            TrackKind::AnimationOverride => "animation-override",
            TrackKind::LookAt => "look-at",
            TrackKind::Dialogue => "dialogue",
            TrackKind::Audio => "audio",
            TrackKind::MaterialRecord => "material-record",
            TrackKind::TextureSheet => "texture-sheet",
        }
    }
}

/// A typed clip payload; each variant belongs to exactly one
/// track kind (see [`ClipPayload::kind`]).
#[derive(Debug, Clone, PartialEq)]
pub enum ClipPayload {
    AnimOverride { clip: String, weight: f32 },
    LookAt { target: [f32; 3], weight: f32 },
    Dialogue { speaker: String, line_id: String },
    Audio { clip_id: String, volume: f32 },
    MaterialRecord { material: String, params: Vec<(String, f32)> },
    TextureSheet { sheet: String, fps: u32, frame: u32 },
}

impl ClipPayload {
    pub fn kind(&self) -> TrackKind {
        match self {
            ClipPayload::AnimOverride { .. } => TrackKind::AnimationOverride,
            ClipPayload::LookAt { .. } => TrackKind::LookAt,
            ClipPayload::Dialogue { .. } => TrackKind::Dialogue,
            ClipPayload::Audio { .. } => TrackKind::Audio,
            ClipPayload::MaterialRecord { .. } => TrackKind::MaterialRecord,
            ClipPayload::TextureSheet { .. } => TrackKind::TextureSheet,
        }
    }
    fn validate(&self) -> CineResult<()> {
        match self {
            ClipPayload::AnimOverride { clip, weight } | ClipPayload::Audio { clip_id: clip, volume: weight } => {
                if clip.is_empty() {
                    return Err(CineError::EmptyName);
                }
                if !weight.is_finite() || *weight < 0.0 {
                    return Err(CineError::NonFiniteValue);
                }
                Ok(())
            }
            ClipPayload::LookAt { target, weight } => {
                if target.iter().any(|v| !v.is_finite()) || !weight.is_finite() {
                    return Err(CineError::NonFiniteValue);
                }
                Ok(())
            }
            ClipPayload::Dialogue { speaker, line_id } => {
                if speaker.is_empty() || line_id.is_empty() {
                    return Err(CineError::EmptyName);
                }
                Ok(())
            }
            ClipPayload::MaterialRecord { material, params } => {
                if material.is_empty() {
                    return Err(CineError::EmptyName);
                }
                if params.iter().any(|(_, v)| !v.is_finite()) {
                    return Err(CineError::NonFiniteValue);
                }
                Ok(())
            }
            ClipPayload::TextureSheet { sheet, fps, .. } => {
                if sheet.is_empty() {
                    return Err(CineError::EmptyName);
                }
                if *fps == 0 {
                    return Err(CineError::BadDuration);
                }
                Ok(())
            }
        }
    }
}

/// One clip on a timeline track.
#[derive(Debug, Clone, PartialEq)]
pub struct CineClip {
    pub start: f32,
    pub duration: f32,
    pub payload: ClipPayload,
}

/// A timeline track: a kind plus its clips (sorted by start).
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub kind: TrackKind,
    pub clips: Vec<CineClip>,
}

impl Track {
    pub fn new(kind: TrackKind, clips: Vec<CineClip>) -> CineResult<Self> {
        if clips.len() > CLIPS_MAX {
            return Err(CineError::TooManyClips);
        }
        for c in &clips {
            check_span(c.start, c.duration)?;
            c.payload.validate()?;
            if c.payload.kind() != kind {
                return Err(CineError::PayloadKindMismatch);
            }
        }
        for w in clips.windows(2) {
            if w[1].start < w[0].start {
                return Err(CineError::KeysUnsorted);
            }
        }
        Ok(Self { kind, clips })
    }
    /// Clips active at `time` (start <= t < start+duration),
    /// in track order.
    pub fn active_at(&self, time: f32) -> CineResult<Vec<&CineClip>> {
        check_time(time)?;
        Ok(self
            .clips
            .iter()
            .filter(|c| time >= c.start && time < c.start + c.duration)
            .collect())
    }
}

// ----------------------------------------------------------------
// (ii) Camera sequences + state events

/// The PipelineCamera state-event vocabulary: typed events a
/// camera sequence emits to drive IK, time, input and HUD.
#[derive(Debug, Clone, PartialEq)]
pub enum StateEvent {
    EnableLookAtIk,
    DisableLookAtIk,
    /// Absolute time slow-down to `factor` (0 < factor <= 1).
    TimeSlow { factor: f32 },
    /// Time slow-down keyed to an animation clip's playback.
    TimeSlowByAnim { clip: String, factor: f32 },
    DisableInput,
    EnableInput,
    DisableMotionBlur,
    EnableMotionBlur,
    DisableHud,
    EnableHud,
    /// Black curtain at the given opacity (0..=1).
    BlackCurtain { opacity: f32 },
}

impl StateEvent {
    fn validate(&self) -> CineResult<()> {
        match self {
            StateEvent::TimeSlow { factor } | StateEvent::TimeSlowByAnim { factor, .. } => {
                if !factor.is_finite() || *factor <= 0.0 || *factor > 1.0 {
                    return Err(CineError::BadTimeScale);
                }
                if let StateEvent::TimeSlowByAnim { clip, .. } = self {
                    if clip.is_empty() {
                        return Err(CineError::EmptyName);
                    }
                }
                Ok(())
            }
            StateEvent::BlackCurtain { opacity } => {
                if !opacity.is_finite() || !(0.0..=1.0).contains(opacity) {
                    return Err(CineError::NonFiniteValue);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

/// One timed state event in a sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedEvent {
    pub time: f32,
    pub event: StateEvent,
}

/// One camera shot in a sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub start: f32,
    pub duration: f32,
    pub position: [f32; 3],
    pub look_at: [f32; 3],
    pub fov_degrees: f32,
}

/// A camera sequence: shots plus the state events it emits.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraSequence {
    pub name: String,
    pub shots: Vec<Shot>,
    pub events: Vec<TimedEvent>,
}

impl CameraSequence {
    pub fn new(name: String, shots: Vec<Shot>, events: Vec<TimedEvent>) -> CineResult<Self> {
        if name.is_empty() {
            return Err(CineError::EmptyName);
        }
        if shots.is_empty() {
            return Err(CineError::EmptySequence);
        }
        for s in &shots {
            check_span(s.start, s.duration)?;
            if s.position.iter().chain(s.look_at.iter()).any(|v| !v.is_finite())
                || !s.fov_degrees.is_finite()
                || s.fov_degrees <= 0.0
                || s.fov_degrees >= 180.0
            {
                return Err(CineError::NonFiniteValue);
            }
        }
        for w in shots.windows(2) {
            if w[1].start < w[0].start {
                return Err(CineError::KeysUnsorted);
            }
        }
        if events.len() > CLIPS_MAX {
            return Err(CineError::TooManyClips);
        }
        for e in &events {
            check_time(e.time)?;
            e.event.validate()?;
        }
        for w in events.windows(2) {
            if w[1].time < w[0].time {
                return Err(CineError::KeysUnsorted);
            }
        }
        Ok(Self {
            name,
            shots,
            events,
        })
    }
    pub fn duration(&self) -> f32 {
        self.shots
            .iter()
            .map(|s| s.start + s.duration)
            .fold(0.0f32, f32::max)
    }
    /// The shot active at `time`, if any.
    pub fn shot_at(&self, time: f32) -> CineResult<Option<&Shot>> {
        check_time(time)?;
        Ok(self
            .shots
            .iter()
            .find(|s| time >= s.start && time < s.start + s.duration))
    }
    /// State events emitted at or before `time`, in sequence
    /// order — the deterministic event evaluation.
    pub fn events_up_to(&self, time: f32) -> CineResult<Vec<&StateEvent>> {
        check_time(time)?;
        Ok(self
            .events
            .iter()
            .filter(|e| e.time <= time)
            .map(|e| &e.event)
            .collect())
    }
}

/// A collection of named camera sequences.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraCollection {
    pub sequences: Vec<CameraSequence>,
}

impl CameraCollection {
    pub fn new(sequences: Vec<CameraSequence>) -> CineResult<Self> {
        if sequences.len() > SEQUENCES_MAX {
            return Err(CineError::TooManySequences);
        }
        for w in sequences.windows(2) {
            if w[0].name == w[1].name {
                return Err(CineError::EmptyName);
            }
        }
        let mut names: Vec<&str> = sequences.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        names.dedup();
        if names.len() != sequences.len() {
            return Err(CineError::EmptyName);
        }
        Ok(Self { sequences })
    }
    pub fn get(&self, name: &str) -> CineResult<&CameraSequence> {
        self.sequences
            .iter()
            .find(|s| s.name == name)
            .ok_or_else(|| CineError::UnknownSequence(name.to_string()))
    }
}

/// A composite: sequences played back-to-back at offsets —
/// the cinematic unit above a single sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct CompositeEntry {
    pub sequence: String,
    pub offset: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraComposite {
    pub entries: Vec<CompositeEntry>,
}

impl CameraComposite {
    pub fn new(entries: Vec<CompositeEntry>) -> CineResult<Self> {
        if entries.len() > SEQUENCES_MAX {
            return Err(CineError::TooManySequences);
        }
        for e in &entries {
            if e.sequence.is_empty() {
                return Err(CineError::EmptyName);
            }
            check_time(e.offset)?;
        }
        for w in entries.windows(2) {
            if w[1].offset < w[0].offset {
                return Err(CineError::KeysUnsorted);
            }
        }
        Ok(Self { entries })
    }
    /// Resolve the composite against a collection: the active
    /// (sequence, local time) at composite time `time`.
    pub fn active_at<'a>(
        &self,
        collection: &'a CameraCollection,
        time: f32,
    ) -> CineResult<Option<(&'a CameraSequence, f32)>> {
        check_time(time)?;
        let mut active = None;
        for e in &self.entries {
            if time >= e.offset {
                let seq = collection.get(&e.sequence)?;
                let local = time - e.offset;
                if local < seq.duration() {
                    active = Some((seq, local));
                }
            }
        }
        Ok(active)
    }
}

// ----------------------------------------------------------------
// (iii) Time-effect tracks

/// A keyable time effect: freeze (scale 0) or slow-down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeEffect {
    Freeze,
    Slow { factor: f32 },
}

impl TimeEffect {
    pub fn scale(&self) -> f32 {
        match self {
            TimeEffect::Freeze => 0.0,
            TimeEffect::Slow { factor } => *factor,
        }
    }
    fn validate(&self) -> CineResult<()> {
        if let TimeEffect::Slow { factor } = self {
            if !factor.is_finite() || *factor <= 0.0 || *factor > 1.0 {
                return Err(CineError::BadTimeScale);
            }
        }
        Ok(())
    }
}

/// One keyed span on a time-effect track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeKey {
    pub start: f32,
    pub duration: f32,
    pub effect: TimeEffect,
}

/// A time-effect track: freeze/slow spans as timeline data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimeTrack {
    pub keys: Vec<TimeKey>,
}

impl TimeTrack {
    pub fn new(keys: Vec<TimeKey>) -> CineResult<Self> {
        if keys.len() > CLIPS_MAX {
            return Err(CineError::TooManyClips);
        }
        for k in &keys {
            check_span(k.start, k.duration)?;
            k.effect.validate()?;
        }
        for w in keys.windows(2) {
            if w[1].start < w[0].start {
                return Err(CineError::KeysUnsorted);
            }
        }
        Ok(Self { keys })
    }
    /// The deterministic time-scale evaluator: the product of
    /// the scales of every span covering `time`; 1.0 where no
    /// span covers it. A covering freeze yields exactly 0.0.
    pub fn time_scale_at(&self, time: f32) -> CineResult<f32> {
        check_time(time)?;
        let mut scale = 1.0f32;
        for k in &self.keys {
            if time >= k.start && time < k.start + k.duration {
                scale *= k.effect.scale();
            }
        }
        Ok(scale)
    }
    /// Advance a local clock by `dt` of global time at the
    /// scale in force at `time`.
    pub fn advance(&self, time: f32, dt: f32) -> CineResult<f32> {
        if !dt.is_finite() || dt < 0.0 {
            return Err(CineError::BadDuration);
        }
        Ok(dt * self.time_scale_at(time)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialogue_track() -> Track {
        Track::new(
            TrackKind::Dialogue,
            vec![CineClip {
                start: 1.0,
                duration: 2.0,
                payload: ClipPayload::Dialogue { speaker: "A".into(), line_id: "L1".into() },
            }],
        )
        .unwrap()
    }
    fn sequence() -> CameraSequence {
        CameraSequence::new(
            "intro".into(),
            vec![Shot {
                start: 0.0,
                duration: 4.0,
                position: [0.0, 1.0, 5.0],
                look_at: [0.0, 1.0, 0.0],
                fov_degrees: 50.0,
            }],
            vec![
                TimedEvent { time: 0.0, event: StateEvent::DisableInput },
                TimedEvent { time: 1.0, event: StateEvent::TimeSlow { factor: 0.5 } },
                TimedEvent { time: 2.0, event: StateEvent::BlackCurtain { opacity: 1.0 } },
            ],
        )
        .unwrap()
    }

    // --- validation half ---
    #[test]
    fn catalogue_is_complete_and_typed() {
        assert_eq!(TrackKind::ALL.len(), 6);
        assert_eq!(TrackKind::Audio.name(), "audio");
        let t = dialogue_track();
        assert_eq!(t.active_at(1.5).unwrap().len(), 1);
        assert_eq!(t.active_at(0.5).unwrap().len(), 0);
    }
    #[test]
    fn camera_sequence_events_evaluate_in_order() {
        let s = sequence();
        let ev = s.events_up_to(1.5).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0], &StateEvent::DisableInput);
        assert_eq!(s.shot_at(2.0).unwrap().unwrap().fov_degrees, 50.0);
        assert_eq!(s.duration(), 4.0);
    }
    #[test]
    fn collection_and_composite_resolve() {
        let c = CameraCollection::new(vec![sequence()]).unwrap();
        let comp = CameraComposite::new(vec![CompositeEntry { sequence: "intro".into(), offset: 2.0 }]).unwrap();
        let (seq, local) = comp.active_at(&c, 3.0).unwrap().unwrap();
        assert_eq!(seq.name, "intro");
        assert_eq!(local, 1.0);
        assert!(comp.active_at(&c, 1.0).unwrap().is_none());
    }
    #[test]
    fn time_track_freeze_and_slow_evaluate() {
        let tt = TimeTrack::new(vec![
            TimeKey { start: 1.0, duration: 1.0, effect: TimeEffect::Slow { factor: 0.5 } },
            TimeKey { start: 3.0, duration: 1.0, effect: TimeEffect::Freeze },
        ])
        .unwrap();
        assert_eq!(tt.time_scale_at(0.5).unwrap(), 1.0);
        assert_eq!(tt.time_scale_at(1.5).unwrap(), 0.5);
        assert_eq!(tt.time_scale_at(3.5).unwrap(), 0.0);
        assert_eq!(tt.advance(1.5, 2.0).unwrap(), 1.0);
        assert_eq!(tt.advance(3.5, 2.0).unwrap(), 0.0);
    }
    #[test]
    fn overlapping_slows_multiply() {
        let tt = TimeTrack::new(vec![
            TimeKey { start: 0.0, duration: 2.0, effect: TimeEffect::Slow { factor: 0.5 } },
            TimeKey { start: 1.0, duration: 2.0, effect: TimeEffect::Slow { factor: 0.5 } },
        ])
        .unwrap();
        assert_eq!(tt.time_scale_at(1.5).unwrap(), 0.25);
    }

    // --- adversarial half ---
    #[test]
    fn payload_kind_mismatch_is_refused() {
        assert_eq!(
            Track::new(
                TrackKind::Audio,
                vec![CineClip {
                    start: 0.0,
                    duration: 1.0,
                    payload: ClipPayload::Dialogue { speaker: "A".into(), line_id: "L".into() },
                }],
            ),
            Err(CineError::PayloadKindMismatch)
        );
    }
    #[test]
    fn bad_time_scales_are_refused() {
        assert_eq!(
            CameraSequence::new(
                "s".into(),
                vec![Shot { start: 0.0, duration: 1.0, position: [0.0; 3], look_at: [0.0; 3], fov_degrees: 50.0 }],
                vec![TimedEvent { time: 0.0, event: StateEvent::TimeSlow { factor: 1.5 } }],
            ),
            Err(CineError::BadTimeScale)
        );
        assert_eq!(
            TimeTrack::new(vec![TimeKey { start: 0.0, duration: 1.0, effect: TimeEffect::Slow { factor: 0.0 } }]),
            Err(CineError::BadTimeScale)
        );
        assert_eq!(
            TimeTrack::new(vec![TimeKey { start: 0.0, duration: 1.0, effect: TimeEffect::Slow { factor: f32::NAN } }]),
            Err(CineError::BadTimeScale)
        );
    }
    #[test]
    fn degenerate_sequences_are_refused() {
        assert_eq!(
            CameraSequence::new("s".into(), vec![], vec![]),
            Err(CineError::EmptySequence)
        );
        assert_eq!(
            CameraSequence::new(
                "s".into(),
                vec![Shot { start: 0.0, duration: 1.0, position: [0.0; 3], look_at: [0.0; 3], fov_degrees: 190.0 }],
                vec![],
            ),
            Err(CineError::NonFiniteValue)
        );
        let c = CameraCollection::new(vec![sequence()]).unwrap();
        assert_eq!(
            c.get("nope"),
            Err(CineError::UnknownSequence("nope".into()))
        );
    }
    #[test]
    fn unsorted_and_negative_inputs_are_refused() {
        assert_eq!(
            Track::new(
                TrackKind::Dialogue,
                vec![
                    CineClip { start: 2.0, duration: 1.0, payload: ClipPayload::Dialogue { speaker: "A".into(), line_id: "L1".into() } },
                    CineClip { start: 1.0, duration: 1.0, payload: ClipPayload::Dialogue { speaker: "A".into(), line_id: "L2".into() } },
                ],
            ),
            Err(CineError::KeysUnsorted)
        );
        let tt = TimeTrack::default();
        assert_eq!(tt.time_scale_at(-1.0), Err(CineError::NegativeTime));
        assert_eq!(tt.time_scale_at(f32::INFINITY), Err(CineError::NonFiniteTime));
    }
    #[test]
    fn curtain_opacity_out_of_range_is_refused() {
        assert_eq!(
            CameraSequence::new(
                "s".into(),
                vec![Shot { start: 0.0, duration: 1.0, position: [0.0; 3], look_at: [0.0; 3], fov_degrees: 50.0 }],
                vec![TimedEvent { time: 0.0, event: StateEvent::BlackCurtain { opacity: 1.5 } }],
            ),
            Err(CineError::NonFiniteValue)
        );
    }
}
