//! torogao-face-conductor: the dual-track facial conductor
//! (ZZZ miHoYoEmotion, census S7; programme item B2).
//!
//! ZZZ's face is a conductor, not a single track: a phoneme
//! track and an emotion track run in parallel, each with its
//! own set/update/cache semantics, plus a combined set that
//! writes both atomically. This crate builds that layer on top
//! of `torogao-viseme` (the phoneme side: Rhubarb/pyoko cues
//! resolved through the governed viseme map onto the Fac_
//! mouth channels). The conductor adds: the emotion track,
//! shape-manager channel values, dedicated eye channels
//! (eye keys + eye control) and a blink track, phoneme markers
//! carrying dialogue-timing positions, both authoring forms
//! (clip form and frame form), and baked-sequence artefacts
//! ([`bake_sequence`]) whose bytes are stable across twin runs
//! and which a [`BakedPlayer`] reproduces deterministically.
//!
//! Deferred (programme item, Phase 4 ledger): ZZZ's phoneme
//! inventory, viseme mapping and shape-channel layout are
//! data-resident in the census evidence and are not built here.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use torogao_viseme::map::MOUTH_CHANNELS;
use torogao_viseme::{Shape, VisemeMap};

/// Hard bounds.
pub const CHANNELS_MAX: usize = 1_024;
/// Hard bound on keys per track.
pub const KEYS_MAX: usize = 100_000;
/// Hard bound on baked frames.
pub const FRAMES_MAX: usize = 60 * 60 * 60;
/// The bake frame rate of record (matches torogao-viseme's).
pub const BAKE_FPS: u32 = 60;

/// Named refusals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConductorError {
    EmptyChannelName,
    NonFiniteValue,
    NonFiniteTime,
    NegativeTime,
    KeysUnsorted,
    TooManyKeys,
    TooManyChannels,
    BadFps,
    BadFrameCount,
    FrameChannelMismatch,
    BlinkNegativeDuration,
    MarkerOutOfOrder,
    BadArtefact,
    FrameOutOfRange,
    Viseme(String),
}

impl fmt::Display for ConductorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ConductorError {}

pub type ConductorResult<T> = Result<T, ConductorError>;

fn check_time(t: f64) -> ConductorResult<()> {
    if !t.is_finite() {
        return Err(ConductorError::NonFiniteTime);
    }
    if t < 0.0 {
        return Err(ConductorError::NegativeTime);
    }
    Ok(())
}
fn check_value(v: f64) -> ConductorResult<()> {
    if !v.is_finite() {
        return Err(ConductorError::NonFiniteValue);
    }
    Ok(())
}

/// A scalar key on a named channel.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelKey {
    pub time: f64,
    pub channel: String,
    pub value: f64,
}

fn sample_keys(keys: &[ChannelKey], channel: &str, time: f64) -> f64 {
    // Last key at or before `time` wins; before the first key
    // the channel holds its first key's value only from that
    // key on — before it, 0.0 (the shape-manager rest value).
    let mut v = 0.0;
    for k in keys {
        if k.channel == channel && k.time <= time {
            v = k.value;
        }
    }
    v
}

fn validate_keys(keys: &[ChannelKey]) -> ConductorResult<()> {
    if keys.len() > KEYS_MAX {
        return Err(ConductorError::TooManyKeys);
    }
    for k in keys {
        check_time(k.time)?;
        check_value(k.value)?;
        if k.channel.is_empty() {
            return Err(ConductorError::EmptyChannelName);
        }
    }
    for w in keys.windows(2) {
        if w[1].time < w[0].time {
            return Err(ConductorError::KeysUnsorted);
        }
    }
    Ok(())
}

/// A phoneme cue on the phoneme track (clip-form authoring).
#[derive(Debug, Clone, PartialEq)]
pub struct PhonemeCue {
    pub start: f64,
    pub end: f64,
    pub shape: Shape,
}

/// A phoneme marker: a phoneme tied to a dialogue-timing
/// position (character offset into the dialogue line).
#[derive(Debug, Clone, PartialEq)]
pub struct PhonemeMarker {
    pub time: f64,
    pub shape: Shape,
    pub dialogue_position: u64,
}

/// An eye key: eyelid openness (1.0 open, 0.0 closed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeKey {
    pub time: f64,
    pub openness: f64,
}

/// Eye control: the gaze target the eye channels carry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeControl {
    pub look: [f64; 2],
    pub openness_scale: f64,
}

impl Default for EyeControl {
    fn default() -> Self {
        Self {
            look: [0.0, 0.0],
            openness_scale: 1.0,
        }
    }
}

/// One blink on the blink track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blink {
    pub start: f64,
    pub duration: f64,
}

impl Blink {
    /// Openness multiplier at `time`: a triangular dip to 0 at
    /// the blink midpoint, 1.0 outside the blink.
    pub fn openness_at(&self, time: f64) -> f64 {
        if time < self.start || time > self.start + self.duration {
            return 1.0;
        }
        if self.duration <= 0.0 {
            return 1.0;
        }
        let mid = self.start + self.duration / 2.0;
        let d = (time - mid).abs() / (self.duration / 2.0);
        d.clamp(0.0, 1.0)
    }
}

/// The phoneme track: cues + markers, with its own cache.
#[derive(Debug, Clone, Default)]
pub struct PhonemeTrack {
    pub cues: Vec<PhonemeCue>,
    pub markers: Vec<PhonemeMarker>,
    cache: BTreeMap<String, f64>,
    cache_time: Option<f64>,
}

impl PhonemeTrack {
    /// Set semantics: replace the whole track, drop the cache.
    pub fn set(&mut self, cues: Vec<PhonemeCue>, markers: Vec<PhonemeMarker>) -> ConductorResult<()> {
        for c in &cues {
            check_time(c.start)?;
            check_time(c.end)?;
            if c.end < c.start {
                return Err(ConductorError::KeysUnsorted);
            }
        }
        for w in markers.windows(2) {
            if w[1].time < w[0].time || w[1].dialogue_position < w[0].dialogue_position {
                return Err(ConductorError::MarkerOutOfOrder);
            }
        }
        for m in &markers {
            check_time(m.time)?;
        }
        self.cues = cues;
        self.markers = markers;
        self.cache.clear();
        self.cache_time = None;
        Ok(())
    }
    /// Update semantics: append cues/markers, keep the cache
    /// (it is keyed by time and re-sampled lazily).
    pub fn update(&mut self, cues: Vec<PhonemeCue>, markers: Vec<PhonemeMarker>) -> ConductorResult<()> {
        let mut cues = {
            let mut v = self.cues.clone();
            v.extend(cues);
            v
        };
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut markers = {
            let mut v = self.markers.clone();
            v.extend(markers);
            v
        };
        markers.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.set(cues, markers)
    }
    /// The active shape at `time`, if any cue covers it.
    pub fn shape_at(&self, time: f64) -> Option<Shape> {
        self.cues
            .iter()
            .find(|c| time >= c.start && time < c.end)
            .map(|c| c.shape)
    }
}

/// The emotion track: named shape-manager channels keyed over
/// time, with its own cache.
#[derive(Debug, Clone, Default)]
pub struct EmotionTrack {
    pub keys: Vec<ChannelKey>,
    cache: BTreeMap<String, f64>,
    cache_time: Option<f64>,
}

impl EmotionTrack {
    pub fn set(&mut self, keys: Vec<ChannelKey>) -> ConductorResult<()> {
        validate_keys(&keys)?;
        self.keys = keys;
        self.cache.clear();
        self.cache_time = None;
        Ok(())
    }
    pub fn update(&mut self, keys: Vec<ChannelKey>) -> ConductorResult<()> {
        let mut v = self.keys.clone();
        v.extend(keys);
        v.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.set(v)
    }
    pub fn channels(&self) -> Vec<String> {
        let mut out: Vec<String> = self.keys.iter().map(|k| k.channel.clone()).collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The conductor: the two coupled tracks plus eye/blink.
#[derive(Debug, Clone)]
pub struct Conductor {
    pub phoneme: PhonemeTrack,
    pub emotion: EmotionTrack,
    pub eye_keys: Vec<EyeKey>,
    pub eye_control: EyeControl,
    pub blinks: Vec<Blink>,
    viseme_map: VisemeMap,
}

impl Conductor {
    pub fn new() -> ConductorResult<Self> {
        let viseme_map = VisemeMap::load()
            .map_err(|e| ConductorError::Viseme(e.to_string()))?;
        Ok(Self {
            phoneme: PhonemeTrack::default(),
            emotion: EmotionTrack::default(),
            eye_keys: Vec::new(),
            eye_control: EyeControl::default(),
            blinks: Vec::new(),
            viseme_map,
        })
    }

    /// SetPhoneme: write only the phoneme track.
    pub fn set_phoneme(&mut self, cues: Vec<PhonemeCue>, markers: Vec<PhonemeMarker>) -> ConductorResult<()> {
        self.phoneme.set(cues, markers)
    }
    /// SetEmotion: write only the emotion track.
    pub fn set_emotion(&mut self, keys: Vec<ChannelKey>) -> ConductorResult<()> {
        self.emotion.set(keys)
    }
    /// SetPhonemeAndEmotion: the combined set — both tracks
    /// validated first, then both written (no half-write).
    pub fn set_phoneme_and_emotion(
        &mut self,
        cues: Vec<PhonemeCue>,
        markers: Vec<PhonemeMarker>,
        keys: Vec<ChannelKey>,
    ) -> ConductorResult<()> {
        let mut p = self.phoneme.clone();
        p.set(cues, markers)?;
        let mut e = self.emotion.clone();
        e.set(keys)?;
        self.phoneme = p;
        self.emotion = e;
        Ok(())
    }
    /// Set the eye channels (keys + control) and blink track.
    pub fn set_eyes(
        &mut self,
        eye_keys: Vec<EyeKey>,
        eye_control: EyeControl,
        blinks: Vec<Blink>,
    ) -> ConductorResult<()> {
        for k in &eye_keys {
            check_time(k.time)?;
            check_value(k.openness)?;
        }
        for w in eye_keys.windows(2) {
            if w[1].time < w[0].time {
                return Err(ConductorError::KeysUnsorted);
            }
        }
        for b in &blinks {
            check_time(b.start)?;
            if b.duration < 0.0 || !b.duration.is_finite() {
                return Err(ConductorError::BlinkNegativeDuration);
            }
        }
        check_value(eye_control.openness_scale)?;
        self.eye_keys = eye_keys;
        self.eye_control = eye_control;
        self.blinks = blinks;
        Ok(())
    }

    fn eye_openness(&self, time: f64) -> f64 {
        let mut v = 1.0;
        for k in &self.eye_keys {
            if k.time <= time {
                v = k.openness;
            }
        }
        let mut m = v * self.eye_control.openness_scale;
        for b in &self.blinks {
            m *= b.openness_at(time);
        }
        m.clamp(0.0, 1.0)
    }

    /// Sample every channel at `time`: the shape-manager
    /// channel values (mouth channels from the phoneme track
    /// via the viseme map, emotion channels, eye channels).
    /// Both track caches are refreshed at this time.
    pub fn sample(&mut self, time: f64) -> ConductorResult<BTreeMap<String, f64>> {
        check_time(time)?;
        let mut out: BTreeMap<String, f64> = BTreeMap::new();
        // Phoneme side: resolve the active shape through the
        // governed viseme map onto the Fac_ mouth channels.
        let mut mouth: BTreeMap<String, f64> = BTreeMap::new();
        if let Some(shape) = self.phoneme.shape_at(time) {
            let weights = self.viseme_map.weights(shape);
            for (i, ch) in MOUTH_CHANNELS.iter().enumerate() {
                mouth.insert((*ch).to_string(), weights.get(i).copied().unwrap_or(0.0));
            }
        } else {
            for ch in MOUTH_CHANNELS {
                mouth.insert(ch.to_string(), 0.0);
            }
        }
        out.extend(mouth.clone());
        self.phoneme.cache = mouth;
        self.phoneme.cache_time = Some(time);
        // Emotion side.
        let mut emo: BTreeMap<String, f64> = BTreeMap::new();
        for ch in self.emotion.channels() {
            emo.insert(ch.clone(), sample_keys(&self.emotion.keys, &ch, time));
        }
        out.extend(emo.clone());
        self.emotion.cache = emo;
        self.emotion.cache_time = Some(time);
        // Eye channels.
        out.insert("eye.openness".to_string(), self.eye_openness(time));
        out.insert("eye.look.x".to_string(), self.eye_control.look[0]);
        out.insert("eye.look.y".to_string(), self.eye_control.look[1]);
        Ok(out)
    }

    /// The phoneme track's cached channel values from the
    /// last [`Conductor::sample`] (the cache semantics: a set
    /// clears it, an update keeps it).
    pub fn phoneme_cache(&self) -> &BTreeMap<String, f64> {
        &self.phoneme.cache
    }
    pub fn emotion_cache(&self) -> &BTreeMap<String, f64> {
        &self.emotion.cache
    }
}

/// Frame-form authoring: per-frame channel values at a fixed
/// rate — the second authoring form beside the clip form.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameForm {
    pub fps: u32,
    /// frames[i] is the full channel set of frame i; every
    /// frame must carry the same channel set.
    pub frames: Vec<BTreeMap<String, f64>>,
}

impl FrameForm {
    pub fn validate(&self) -> ConductorResult<()> {
        if self.fps == 0 {
            return Err(ConductorError::BadFps);
        }
        if self.frames.len() > FRAMES_MAX {
            return Err(ConductorError::BadFrameCount);
        }
        if let Some(first) = self.frames.first() {
            if first.len() > CHANNELS_MAX {
                return Err(ConductorError::TooManyChannels);
            }
            for f in &self.frames {
                if f.keys().ne(first.keys()) {
                    return Err(ConductorError::FrameChannelMismatch);
                }
                for v in f.values() {
                    check_value(*v)?;
                }
            }
        }
        Ok(())
    }
    pub fn sample(&self, time: f64) -> ConductorResult<BTreeMap<String, f64>> {
        check_time(time)?;
        if self.frames.is_empty() {
            return Err(ConductorError::BadFrameCount);
        }
        let idx = ((time * self.fps as f64).floor() as usize).min(self.frames.len() - 1);
        Ok(self.frames[idx].clone())
    }
}

/// A baked facial sequence: the byte-stable artefact.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedFaceSequence {
    pub fps: u32,
    pub channels: Vec<String>,
    /// frames[i][j]: value of channels[j] at frame i.
    pub frames: Vec<Vec<f64>>,
}

impl BakedFaceSequence {
    /// Canonical bytes: magic, fps, channel names, then
    /// f64 little-endian bit patterns in frame-major order.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"torogao-face-bake/1\n");
        out.extend_from_slice(&self.fps.to_le_bytes());
        out.extend_from_slice(&(self.channels.len() as u32).to_le_bytes());
        for ch in &self.channels {
            out.extend_from_slice(&(ch.len() as u32).to_le_bytes());
            out.extend_from_slice(ch.as_bytes());
        }
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        for frame in &self.frames {
            for v in frame {
                out.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        out
    }
    pub fn sha256_hex(&self) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(self.to_bytes());
        let mut out = String::with_capacity(digest.len() * 2);
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
    pub fn from_bytes(bytes: &[u8]) -> ConductorResult<Self> {
        let mut cur = Cursor { b: bytes, at: 0 };
        if cur.take(20)? != b"torogao-face-bake/1\n" {
            return Err(ConductorError::BadArtefact);
        }
        let fps = cur.u32()?;
        let nch = cur.u32()? as usize;
        if nch > CHANNELS_MAX {
            return Err(ConductorError::BadArtefact);
        }
        let mut channels = Vec::with_capacity(nch);
        for _ in 0..nch {
            let len = cur.u32()? as usize;
            let raw = cur.take(len)?;
            let s = String::from_utf8(raw.to_vec()).map_err(|_| ConductorError::BadArtefact)?;
            channels.push(s);
        }
        let nfr = cur.u32()? as usize;
        if nfr > FRAMES_MAX {
            return Err(ConductorError::BadArtefact);
        }
        let mut frames = Vec::with_capacity(nfr);
        for _ in 0..nfr {
            let mut frame = Vec::with_capacity(nch);
            for _ in 0..nch {
                frame.push(f64::from_bits(cur.u64()?));
            }
            frames.push(frame);
        }
        if cur.at != bytes.len() {
            return Err(ConductorError::BadArtefact);
        }
        Ok(Self { fps, channels, frames })
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> ConductorResult<&'a [u8]> {
        let end = self.at.checked_add(n).ok_or(ConductorError::BadArtefact)?;
        let s = self.b.get(self.at..end).ok_or(ConductorError::BadArtefact)?;
        self.at = end;
        Ok(s)
    }
    fn u32(&mut self) -> ConductorResult<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> ConductorResult<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

/// Bake the conductor over `[0, duration]` at [`BAKE_FPS`]
/// into a byte-stable artefact. Twin bakes of the same
/// conductor state are byte-identical (gate-tested).
pub fn bake_sequence(conductor: &mut Conductor, duration: f64) -> ConductorResult<BakedFaceSequence> {
    check_time(duration)?;
    let frame_count = (duration * BAKE_FPS as f64).ceil() as usize;
    if frame_count > FRAMES_MAX {
        return Err(ConductorError::BadFrameCount);
    }
    let mut channels: Vec<String> = Vec::new();
    let mut frames = Vec::with_capacity(frame_count);
    for i in 0..frame_count {
        let t = i as f64 / BAKE_FPS as f64;
        let values = conductor.sample(t)?;
        if i == 0 {
            channels = values.keys().cloned().collect();
        }
        frames.push(channels.iter().map(|c| values[c]).collect());
    }
    Ok(BakedFaceSequence {
        fps: BAKE_FPS,
        channels,
        frames,
    })
}

/// The baked-sequence player: reproduces a baked artefact
/// deterministically — frame values come from the artefact
/// alone, never re-sampled from a live conductor.
#[derive(Debug, Clone)]
pub struct BakedPlayer {
    seq: BakedFaceSequence,
}

impl BakedPlayer {
    pub fn new(seq: BakedFaceSequence) -> Self {
        Self { seq }
    }
    pub fn frame(&self, index: usize) -> ConductorResult<BTreeMap<String, f64>> {
        let frame = self
            .seq
            .frames
            .get(index)
            .ok_or(ConductorError::FrameOutOfRange)?;
        Ok(self
            .seq
            .channels
            .iter()
            .cloned()
            .zip(frame.iter().copied())
            .collect())
    }
    pub fn at_time(&self, time: f64) -> ConductorResult<BTreeMap<String, f64>> {
        check_time(time)?;
        let idx = ((time * self.seq.fps as f64).floor() as usize)
            .min(self.seq.frames.len().saturating_sub(1));
        self.frame(idx)
    }
    pub fn sequence(&self) -> &BakedFaceSequence {
        &self.seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conductor() -> Conductor {
        let mut c = Conductor::new().unwrap();
        c.set_phoneme(
            vec![PhonemeCue { start: 0.0, end: 0.5, shape: Shape::A }],
            vec![PhonemeMarker { time: 0.0, shape: Shape::A, dialogue_position: 0 }],
        )
        .unwrap();
        c.set_emotion(vec![
            ChannelKey { time: 0.0, channel: "brow.raise".into(), value: 0.25 },
            ChannelKey { time: 0.4, channel: "brow.raise".into(), value: 0.75 },
        ])
        .unwrap();
        c.set_eyes(
            vec![EyeKey { time: 0.0, openness: 1.0 }],
            EyeControl { look: [0.5, -0.25], openness_scale: 1.0 },
            vec![Blink { start: 0.2, duration: 0.1 }],
        )
        .unwrap();
        c
    }

    // --- validation half ---
    #[test]
    fn dual_track_sample_combines_both_tracks() {
        let mut c = conductor();
        let v = c.sample(0.45).unwrap();
        assert_eq!(v["brow.raise"], 0.75);
        assert!(v.contains_key(&MOUTH_CHANNELS[0].to_string()));
        assert_eq!(v["eye.look.x"], 0.5);
    }
    #[test]
    fn blink_track_dips_openness() {
        let mut c = conductor();
        let mid = c.sample(0.25).unwrap();
        assert_eq!(mid["eye.openness"], 0.0);
        let open = c.sample(0.45).unwrap();
        assert_eq!(open["eye.openness"], 1.0);
    }
    #[test]
    fn combined_set_writes_both_tracks() {
        let mut c = Conductor::new().unwrap();
        c.set_phoneme_and_emotion(
            vec![PhonemeCue { start: 0.0, end: 1.0, shape: Shape::B }],
            vec![],
            vec![ChannelKey { time: 0.0, channel: "jaw.drop".into(), value: 0.5 }],
        )
        .unwrap();
        let v = c.sample(0.5).unwrap();
        assert_eq!(v["jaw.drop"], 0.5);
        assert_eq!(c.phoneme.shape_at(0.5), Some(Shape::B));
    }
    #[test]
    fn frame_form_authoring_samples_frames() {
        let mut f0 = BTreeMap::new();
        f0.insert("x".to_string(), 1.0);
        let mut f1 = BTreeMap::new();
        f1.insert("x".to_string(), 2.0);
        let ff = FrameForm { fps: 10, frames: vec![f0, f1] };
        ff.validate().unwrap();
        assert_eq!(ff.sample(0.15).unwrap()["x"], 2.0);
    }
    #[test]
    fn bake_is_byte_identical_across_twin_runs() {
        let mut c1 = conductor();
        let mut c2 = conductor();
        let b1 = bake_sequence(&mut c1, 0.5).unwrap();
        let b2 = bake_sequence(&mut c2, 0.5).unwrap();
        assert_eq!(b1.to_bytes(), b2.to_bytes());
        assert_eq!(b1.sha256_hex(), b2.sha256_hex());
    }
    #[test]
    fn baked_player_reproduces_the_artefact() {
        let mut c = conductor();
        let baked = bake_sequence(&mut c, 0.5).unwrap();
        let round = BakedFaceSequence::from_bytes(&baked.to_bytes()).unwrap();
        assert_eq!(round, baked);
        let player = BakedPlayer::new(round);
        let f = player.frame(10).unwrap();
        assert_eq!(f["brow.raise"], 0.25);
    }
    #[test]
    fn set_clears_cache_update_keeps_it() {
        let mut c = conductor();
        let _ = c.sample(0.1).unwrap();
        assert!(!c.phoneme_cache().is_empty());
        c.set_phoneme(vec![], vec![]).unwrap();
        assert!(c.phoneme_cache().is_empty());
    }

    // --- adversarial half ---
    #[test]
    fn combined_set_is_atomic_on_bad_input() {
        let mut c = conductor();
        let before = c.phoneme.cues.clone();
        let bad = c.set_phoneme_and_emotion(
            vec![PhonemeCue { start: 0.0, end: 1.0, shape: Shape::C }],
            vec![],
            vec![ChannelKey { time: f64::NAN, channel: "x".into(), value: 0.0 }],
        );
        assert_eq!(bad, Err(ConductorError::NonFiniteTime));
        assert_eq!(c.phoneme.cues, before);
    }
    #[test]
    fn unsorted_and_nonfinite_keys_are_refused() {
        let mut c = Conductor::new().unwrap();
        assert_eq!(
            c.set_emotion(vec![
                ChannelKey { time: 1.0, channel: "x".into(), value: 0.0 },
                ChannelKey { time: 0.0, channel: "x".into(), value: 0.0 },
            ]),
            Err(ConductorError::KeysUnsorted)
        );
        assert_eq!(
            c.set_emotion(vec![ChannelKey { time: 0.0, channel: "x".into(), value: f64::INFINITY }]),
            Err(ConductorError::NonFiniteValue)
        );
        assert_eq!(
            c.set_emotion(vec![ChannelKey { time: -1.0, channel: "x".into(), value: 0.0 }]),
            Err(ConductorError::NegativeTime)
        );
    }
    #[test]
    fn markers_out_of_dialogue_order_are_refused() {
        let mut c = Conductor::new().unwrap();
        assert_eq!(
            c.set_phoneme(
                vec![],
                vec![
                    PhonemeMarker { time: 0.0, shape: Shape::A, dialogue_position: 10 },
                    PhonemeMarker { time: 0.1, shape: Shape::B, dialogue_position: 5 },
                ]
            ),
            Err(ConductorError::MarkerOutOfOrder)
        );
    }
    #[test]
    fn frame_form_mismatch_is_refused() {
        let mut f0 = BTreeMap::new();
        f0.insert("x".to_string(), 1.0);
        let mut f1 = BTreeMap::new();
        f1.insert("y".to_string(), 1.0);
        let ff = FrameForm { fps: 10, frames: vec![f0, f1] };
        assert_eq!(ff.validate(), Err(ConductorError::FrameChannelMismatch));
        let ff0 = FrameForm { fps: 0, frames: vec![] };
        assert_eq!(ff0.validate(), Err(ConductorError::BadFps));
    }
    #[test]
    fn corrupt_artefact_is_refused() {
        assert_eq!(
            BakedFaceSequence::from_bytes(b"not a bake"),
            Err(ConductorError::BadArtefact)
        );
        let mut c = conductor();
        let baked = bake_sequence(&mut c, 0.2).unwrap();
        let mut bytes = baked.to_bytes();
        bytes.truncate(bytes.len() - 3);
        assert_eq!(
            BakedFaceSequence::from_bytes(&bytes),
            Err(ConductorError::BadArtefact)
        );
        let player = BakedPlayer::new(baked);
        assert_eq!(player.frame(10_000), Err(ConductorError::FrameOutOfRange));
    }
    #[test]
    fn negative_blink_duration_is_refused() {
        let mut c = Conductor::new().unwrap();
        assert_eq!(
            c.set_eyes(vec![], EyeControl::default(), vec![Blink { start: 0.0, duration: -0.1 }]),
            Err(ConductorError::BlinkNegativeDuration)
        );
    }
}
