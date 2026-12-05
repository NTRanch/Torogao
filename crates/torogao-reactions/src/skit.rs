//! System 3 — skit blink / lip-sync timing (game #17 mechanism),
//! the faithful adaptation (design of record:
//! `harvest17-faithful-adaptation-20261205/DESIGN.md`, as corrected
//! by the implementation lane's source readings — see below).
//!
//! Measured shape (RECORD.md §12, re-measured against the plugin
//! source in the seat by this lane): the TRP_SkitMZ skit layer's
//! ExBlink extension schedules blinks **stochastically** — the wait
//! between blink sequences is a uniform integer draw in
//! `[min_frame, max_frame)` — and steps through the pose's
//! `blinkIds` list; the ExLipSync extension is **pronounce-event
//! driven**: on each text-flush event one draw picks a lip-sync id,
//! held for exactly `animation_frame` frames. There is no blink
//! period, no closed-window duration, no lip-sync rate, and no
//! amplitude anywhere in the source; the previous fixture's
//! parameterization (`interval_s` / `closed_s` / `rate_hz` /
//! `open_amplitude`) had no faithful mapping and is deleted, not
//! shimmed.
//!
//! Source readings settled by this lane against
//! `TRP_SkitMZ_ExBlink.js` / `TRP_SkitMZ_ExLipSync.js` (seat copies,
//! sha256 `928f8ba5…` / `2a9b9feb…`), mechanically reproduced with a
//! literal state-machine replica before any Rust was written:
//!
//! - **O2 (initial wait): CONFIRMED as the design assumed.**
//!   `setupBlink` (on show / changeImage) calls `setBlinkWait()` —
//!   the initial wait is drawn by the same path as every later
//!   wait: one `randomInt(maxFrame − minFrame)` draw, offset by
//!   `minFrame`. (Setup is skipped when the pose carries no
//!   `blinkIds`, or for host expression states the take does not
//!   model.)
//! - **O1 (trailing clamp): the design's inherited summary was
//!   WRONG; the settled rule is the applied-index lag.** The
//!   displayed overlay is the string captured by the most recent
//!   `applyOverlay()` (`Game_Picture.changeOverlay` stores it;
//!   the sprite re-composes only when the stored string changes).
//!   `updateBlink` applies at the blink-start frame (count = 1)
//!   and at entry counts 4, 8, 12, …, each time capturing index
//!   `ceil(count / blinkFrame) − 1`. The displayed sequence is
//!   therefore: `blinkIds[0]` for **2·blinkFrame** frames, every
//!   later id for exactly **blinkFrame** frames, total span
//!   **4·len + 4** frames; the final id is NOT clamped for
//!   trailing frames — the `Math.min(blinkIdx, len − 1)` clamp in
//!   `convertSkitOverlayPartsId` serves statically authored `b:k`
//!   overlay parts and never engages on the `updateBlink` path.
//! - **Shared apply point.** Every `applyOverlay()` — blink or
//!   lip — re-captures BOTH channels from current state. A
//!   pronounce landing mid-blink therefore snaps the eye channel
//!   to the current count's index early (the step boundaries
//!   redistribute; the span is unchanged). The generator below
//!   reproduces this: one `apply()` recomputes both channels.
//! - **Lip draw discipline.** `onPronounce` is one draw, never
//!   rejection sampling: with no lip id shown, `randomInt(len)`;
//!   with one shown, `randomInt(len − 1)` with skip-past-current
//!   (exclusion by construction). An event arriving while a hold
//!   is active (`_lipSyncWait ≠ 0`) is **ignored** — no draw, no
//!   restart. A one-id list with no id shown still consumes its
//!   `randomInt(1)` draw. The one-id list with an id already
//!   shown is a source bug corner (it would index out of range);
//!   it is unreachable at `animation_frame ≥ 1` (a shown id
//!   implies an active hold, which ignores the event), and the
//!   generator resolves it as keep-current with no draw.
//! - **Enablement.** The source gates on `blinkIds` / `lipSyncIds`
//!   presence (`setupBlink` / `setupLipSync`); the `blinkKind` /
//!   `lipSyncKind` fields are parts-kind data. On the censused
//!   pose data the two readings coincide (kind −1 ⟺ ids null).
//!
//! Frame convention: frame `f` is the display state after `f`
//! updates (frame 0 is post-setup). Each transition runs the
//! timers first (`updateBlink`, then the lip countdown), then the
//! pronounce events at that frame — so a blink draw and a lip draw
//! on the same frame consume blink-first, and an event on the
//! exact frame a hold expires draws fresh.
//!
//! Two tiers (DESIGN §5): the Tier-1 [`SkitTake`] document carries
//! the stochastic block + pronounce event track and evaluates
//! live; the Tier-2 freeze ([`bake`]) runs the generator once and
//! materialises ordinary `torogao-motion-clip/2` step channels.
//! Randomness exists only at authoring time; a frozen clip's
//! evaluator never runs an RNG (estate D-1397).

use crate::SeededRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

/// The PRNG id named in the stochastic block and the provenance.
pub const SKIT_PRNG_ID: &str = "xorshift64*";
/// Format string of the Tier-1 authoring document.
pub const SKIT_TAKE_FORMAT: &str = "torogao-skit-take/1";
/// Format string of the Tier-2 frozen document.
pub const FROZEN_CLIP_FORMAT: &str = "torogao-motion-clip/2";
/// The one event kind the faithful path carries.
pub const PRONOUNCE_EVENT: &str = "pronounce";
/// Bound on a take's frame count (Tiger Style: bounded inputs).
pub const TAKE_FRAMES_MAX: i64 = 1_000_000;

/// The four plugin parameters, at frame grain. The measured
/// values are the plugin author's defaults; the title ships no
/// per-title tuning (RECORD.md §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkitParams {
    /// Minimum blink wait, frames.
    pub min_frame: u32,
    /// Exclusive maximum blink wait, frames.
    pub max_frame: u32,
    /// Frames per blink step (`blinkFrame`).
    pub blink_frame: u32,
    /// Frames a drawn lip-sync id is held (`animationFrame`).
    pub animation_frame: u32,
}

impl SkitParams {
    /// The measured plugin defaults (20 / 240 / 4 / 9).
    pub fn measured() -> Self {
        Self {
            min_frame: 20,
            max_frame: 240,
            blink_frame: 4,
            animation_frame: 9,
        }
    }

    fn check(&self) -> Result<(), SkitError> {
        if self.min_frame < 1 || self.max_frame <= self.min_frame {
            return Err(SkitError::BadParams(format!(
                "wait range [{}, {}) is empty or starts below 1",
                self.min_frame, self.max_frame
            )));
        }
        if self.blink_frame < 1 {
            return Err(SkitError::BadParams(
                "blink_frame must be at least 1".to_string(),
            ));
        }
        Ok(())
    }
}

/// One pose's skit data, in the censused `TRPSkitData.json` shape.
/// The id lists are pose data (title content in a real take; the
/// estate fixture carries estate-authored ids in the censused
/// shape). `None` lists are the disabled channels: the source
/// never schedules them and they consume no draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoseData {
    /// Parts kind the blink ids address (data, not an enable flag).
    pub blink_kind: i64,
    /// Parts kind the lip-sync ids address.
    pub lip_sync_kind: i64,
    /// Ordered blink pose ids, or `None` when blink is disabled.
    pub blink_ids: Option<Vec<i64>>,
    /// Lip-sync pose ids, or `None` when lip-sync is disabled.
    pub lip_sync_ids: Option<Vec<i64>>,
    /// The pose id both channels show when nothing is applied.
    pub base_id: i64,
}

impl PoseData {
    fn check(&self) -> Result<(), SkitError> {
        for (what, ids) in [
            ("blink_ids", &self.blink_ids),
            ("lip_sync_ids", &self.lip_sync_ids),
        ] {
            if let Some(ids) = ids {
                if ids.is_empty() {
                    return Err(SkitError::BadPoseData(format!(
                        "{what} is present but empty"
                    )));
                }
            }
        }
        Ok(())
    }

    fn blink_enabled(&self) -> bool {
        self.blink_ids.is_some()
    }

    fn lip_enabled(&self) -> bool {
        self.lip_sync_ids.is_some()
    }
}

/// A rational frame rate, in the /2 clip dialect's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

/// An inclusive frame range, in the /2 clip dialect's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRange {
    pub start: i64,
    pub end: i64,
}

/// One pronounce event on a take's event track: at `frame`, the
/// speaking pose named by `pose` flushes text. (B5
/// motion-clip-events shape: a frame, a kind, a payload.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PronounceEvent {
    pub frame: u64,
    pub kind: String,
    pub pose: String,
}

/// The stochastic block of a Tier-1 document: everything the
/// generator needs, carried as data beside the channels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StochasticBlock {
    pub prng: String,
    pub seed: u64,
    pub params: SkitParams,
}

/// A Tier-1 skit take document: the pose table, the stochastic
/// block, and the pronounce event track for one take of one pose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkitTake {
    pub format: String,
    pub name: String,
    pub rate: Rate,
    pub range: FrameRange,
    /// Rig hierarchy hash the take freezes against (data).
    pub rig: String,
    /// The pose this take performs.
    pub pose: String,
    pub stochastic: StochasticBlock,
    pub poses: BTreeMap<String, PoseData>,
    pub events: Vec<PronounceEvent>,
}

/// The generator's output for one pose over a frame span: the
/// applied eye and mouth pose id at every frame, and the exact
/// number of RNG draws consumed (draw discipline is part of the
/// format contract; the count is provenance evidence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkitSequence {
    pub eye: Vec<i64>,
    pub mouth: Vec<i64>,
    pub draws: u64,
}

/// Typed failures of the take / bake path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkitError {
    BadFormat(String),
    BadParams(String),
    BadPoseData(String),
    BadRange(String),
    UnknownPose(String),
    UnknownEventPose(String),
    EventOutOfRange(u64),
}

impl fmt::Display for SkitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkitError::BadFormat(m) => write!(f, "bad take format: {m}"),
            SkitError::BadParams(m) => write!(f, "bad skit params: {m}"),
            SkitError::BadPoseData(m) => write!(f, "bad pose data: {m}"),
            SkitError::BadRange(m) => write!(f, "bad take range: {m}"),
            SkitError::UnknownPose(p) => write!(f, "take pose {p:?} not in the pose table"),
            SkitError::UnknownEventPose(p) => {
                write!(f, "event pose {p:?} not in the pose table")
            }
            SkitError::EventOutOfRange(fr) => {
                write!(f, "event frame {fr} outside the take range")
            }
        }
    }
}

impl std::error::Error for SkitError {}

/// One blink wait draw, exactly the source's
/// `minFrame + randomInt(maxFrame − minFrame)`: a uniform integer
/// in `[min_frame, max_frame)`, one RNG draw.
pub fn draw_wait(rng: &mut SeededRng, params: &SkitParams) -> u32 {
    params.min_frame + rng.next_below((params.max_frame - params.min_frame) as usize) as u32
}

/// The Tier-1 generator state machine: a line-by-line mirror of
/// `updateBlink` / `onPronounce` / `updateLipSyncWait`, including
/// the shared apply point (one `apply()` re-captures both channels
/// from current state, as `applyOverlay()` does).
struct Gen<'a> {
    params: &'a SkitParams,
    pose: &'a PoseData,
    rng: &'a mut SeededRng,
    draws: u64,
    // ExBlink state.
    blink_wait: u32,
    blink_count: u32,
    // ExLipSync state: -1 is the disabled / none-shown sentinel
    // pair of the source (`_lipSyncWait = -1` disables the pose;
    // `_lipSyncIdx = -1` means no lip id is shown).
    lip_wait: i64,
    lip_idx: i64,
    // Applied (displayed) channel values.
    eye: i64,
    mouth: i64,
}

impl<'a> Gen<'a> {
    fn new(params: &'a SkitParams, pose: &'a PoseData, rng: &'a mut SeededRng) -> Self {
        let mut g = Self {
            params,
            pose,
            rng,
            draws: 0,
            blink_wait: 0,
            blink_count: 0,
            lip_wait: if pose.lip_enabled() { 0 } else { -1 },
            lip_idx: -1,
            eye: pose.base_id,
            mouth: pose.base_id,
        };
        // setupBlink: the initial wait is drawn by the same
        // setBlinkWait path as every later wait (open check O2).
        if pose.blink_enabled() {
            g.blink_wait = g.draw_wait();
        }
        g
    }

    fn draw_wait(&mut self) -> u32 {
        self.draws += 1;
        draw_wait(self.rng, self.params)
    }

    fn draw_below(&mut self, n: usize) -> usize {
        self.draws += 1;
        self.rng.next_below(n)
    }

    /// The eye id the current blink state would display if an
    /// overlay were applied right now (`overlayName` +
    /// `blinkOverlayParts`, with the parts-id clamp).
    fn eye_now(&self) -> i64 {
        if self.blink_wait == 0 && self.blink_count > 0 {
            let ids = self.pose.blink_ids.as_ref().expect("blink enabled");
            let bf = u64::from(self.params.blink_frame);
            let count = u64::from(self.blink_count);
            let k = (count.div_ceil(bf) - 1) as usize;
            ids[k.min(ids.len() - 1)]
        } else {
            self.pose.base_id
        }
    }

    fn mouth_now(&self) -> i64 {
        if self.lip_idx >= 0 {
            let ids = self.pose.lip_sync_ids.as_ref().expect("lip enabled");
            ids[self.lip_idx as usize]
        } else {
            self.pose.base_id
        }
    }

    /// `applyOverlay()`: re-capture both channels from state.
    fn apply(&mut self) {
        self.eye = self.eye_now();
        self.mouth = self.mouth_now();
    }

    /// `updateBlink`, mirrored statement for statement.
    fn update_blink(&mut self) {
        if !self.pose.blink_enabled() {
            return;
        }
        if self.blink_wait == 0 {
            let bf = self.params.blink_frame;
            if self.blink_count % bf == 0 {
                let blink_idx = self.blink_count / bf;
                if blink_idx as usize > self.pose.blink_ids.as_ref().expect("enabled").len() {
                    self.blink_count = 0;
                    self.blink_wait = self.draw_wait();
                }
                self.apply();
            }
            if self.blink_wait == 0 {
                self.blink_count += 1;
            }
        } else {
            self.blink_wait -= 1;
            if self.blink_wait == 0 {
                self.blink_count = 1;
                self.apply();
            }
        }
    }

    /// `updateLipSyncWait`, mirrored.
    fn update_lip_wait(&mut self) {
        if self.lip_wait > 0 {
            self.lip_wait -= 1;
            if self.lip_wait <= 0 {
                self.lip_wait = 0;
                self.lip_idx = -1;
                self.apply();
            }
        }
    }

    /// `onPronounce`, mirrored: ignored unless the pose is idle
    /// (`_lipSyncWait == 0`); one draw, exclusion by construction.
    fn on_pronounce(&mut self) {
        if self.lip_wait != 0 {
            return;
        }
        let ids = self
            .pose
            .lip_sync_ids
            .as_ref()
            .expect("idle implies enabled");
        let idx = if self.lip_idx >= 0 {
            if ids.len() >= 2 {
                let d = self.draw_below(ids.len() - 1) as i64;
                if d >= self.lip_idx { d + 1 } else { d }
            } else {
                // One-id list with an id shown: the source would
                // index out of range. Unreachable at
                // animation_frame >= 1; resolved keep-current,
                // no draw (see module docs).
                self.lip_idx
            }
        } else {
            self.draw_below(ids.len()) as i64
        };
        self.lip_idx = idx;
        self.lip_wait = i64::from(self.params.animation_frame);
        self.apply();
    }

    /// One frame transition: timers first, then the frame's
    /// pronounce events.
    fn transition(&mut self, events_here: usize) {
        self.update_blink();
        self.update_lip_wait();
        for _ in 0..events_here {
            self.on_pronounce();
        }
    }
}

/// Run the Tier-1 generator for one pose over `frames` frames,
/// with pronounce events at the given frames (any order; events
/// at or beyond `frames` are ignored). Pure function of
/// `(params, pose, seed, frames, event_frames)`.
pub fn generate(
    params: &SkitParams,
    pose: &PoseData,
    seed: u64,
    frames: u64,
    event_frames: &[u64],
) -> SkitSequence {
    let mut rng = SeededRng::new(seed);
    generate_with_rng(params, pose, &mut rng, frames, event_frames)
}

/// [`generate`] over a caller-supplied stream, for hosts running
/// several poses off one interleaved draw stream. The returned
/// draw count covers only this call's draws.
pub fn generate_with_rng(
    params: &SkitParams,
    pose: &PoseData,
    rng: &mut SeededRng,
    frames: u64,
    event_frames: &[u64],
) -> SkitSequence {
    params
        .check()
        .expect("skit params must satisfy the wait-range contract");
    pose.check()
        .expect("pose data must satisfy the non-empty-list contract");
    let mut events: Vec<u64> = event_frames.to_vec();
    events.sort_unstable();
    let mut g = Gen::new(params, pose, rng);
    // Events on frame 0 fire immediately after setup, before the
    // first recorded frame (the blink wait draw precedes them:
    // blink-first).
    let mut next = 0usize;
    while next < events.len() && events[next] == 0 {
        g.on_pronounce();
        next += 1;
    }
    let mut eye = Vec::with_capacity(frames as usize);
    let mut mouth = Vec::with_capacity(frames as usize);
    for frame in 0..frames {
        if frame > 0 {
            let mut here = 0usize;
            while next < events.len() && events[next] == frame {
                here += 1;
                next += 1;
            }
            g.transition(here);
        }
        eye.push(g.eye);
        mouth.push(g.mouth);
    }
    SkitSequence {
        eye,
        mouth,
        draws: g.draws,
    }
}

/// The outcome of a Tier-2 bake: the frozen document, its exact
/// bytes, its freeze-hash, and the generator evidence behind it.
#[derive(Debug, Clone)]
pub struct BakeOutcome {
    /// The frozen `torogao-motion-clip/2` document.
    pub document: serde_json::Value,
    /// The document's serialized bytes (the freeze-hash input).
    pub bytes: Vec<u8>,
    /// sha256 of `bytes`, hex.
    pub freeze_hash: String,
    /// Draws the bake's generator run consumed.
    pub draws: u64,
    /// sha256 of the Tier-1 source document's bytes, hex.
    pub source_hash: String,
    /// The materialised id sequences (frame order).
    pub sequence: SkitSequence,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Step keys for one channel: a key at the take's first frame and
/// at exactly each frame where the id changes — no other keys.
fn step_keys(start: i64, seq: &[i64]) -> Vec<serde_json::Value> {
    let mut keys = Vec::new();
    for (i, id) in seq.iter().enumerate() {
        if i == 0 || seq[i - 1] != *id {
            keys.push(serde_json::json!({
                "frame": start + i as i64,
                "interp": "step",
                "value": id,
            }));
        }
    }
    keys
}

/// The Tier-2 freeze (DESIGN §5): run the take's generator once
/// with the take's seed over the take's range and materialise the
/// eye / mouth pose-id channels as ordinary /2 step channels.
/// Provenance (seed, PRNG id, parameter set, draw count, Tier-1
/// source hash) is recorded as evidence, never evaluated content.
///
/// # Errors
/// Typed [`SkitError`] on a malformed take (format, params, pose
/// table, range, or event track), before any generation happens.
pub fn bake(take: &SkitTake) -> Result<BakeOutcome, SkitError> {
    if take.format != SKIT_TAKE_FORMAT {
        return Err(SkitError::BadFormat(format!(
            "expected {SKIT_TAKE_FORMAT:?}, found {:?}",
            take.format
        )));
    }
    if take.stochastic.prng != SKIT_PRNG_ID {
        return Err(SkitError::BadParams(format!(
            "prng must be {SKIT_PRNG_ID:?}, found {:?}",
            take.stochastic.prng
        )));
    }
    let params = &take.stochastic.params;
    params.check()?;
    if params.animation_frame < 1 {
        return Err(SkitError::BadParams(
            "a frozen take requires animation_frame >= 1".to_string(),
        ));
    }
    let pose = take
        .poses
        .get(&take.pose)
        .ok_or_else(|| SkitError::UnknownPose(take.pose.clone()))?;
    pose.check()?;
    for p in take.poses.values() {
        p.check()?;
    }
    if take.rate.den == 0 {
        return Err(SkitError::BadRange("rate denominator is zero".to_string()));
    }
    let frames = take.range.end - take.range.start + 1;
    if !(1..=TAKE_FRAMES_MAX).contains(&frames) || take.range.start < 0 {
        return Err(SkitError::BadRange(format!(
            "range [{}, {}] must start at >= 0 and span 1..={TAKE_FRAMES_MAX} frames",
            take.range.start, take.range.end
        )));
    }
    let mut event_frames: Vec<u64> = Vec::new();
    for ev in &take.events {
        if ev.kind != PRONOUNCE_EVENT {
            return Err(SkitError::BadFormat(format!(
                "event kind must be {PRONOUNCE_EVENT:?}, found {:?}",
                ev.kind
            )));
        }
        if !take.poses.contains_key(&ev.pose) {
            return Err(SkitError::UnknownEventPose(ev.pose.clone()));
        }
        let f = i64::try_from(ev.frame).map_err(|_| SkitError::EventOutOfRange(ev.frame))?;
        if !(take.range.start..=take.range.end).contains(&f) {
            return Err(SkitError::EventOutOfRange(ev.frame));
        }
        if ev.pose == take.pose {
            event_frames.push(ev.frame - take.range.start as u64);
        }
    }

    let source_bytes = serde_json::to_vec(take).expect("a take always serializes");
    let source_hash = sha256_hex(&source_bytes);

    let sequence = generate(
        params,
        pose,
        take.stochastic.seed,
        frames as u64,
        &event_frames,
    );

    let channel = |name: &str, seq: &[i64]| {
        serde_json::json!({
            "target": { "kind": "parameter", "name": name, "property": "value" },
            "keys": step_keys(take.range.start, seq),
        })
    };
    let document = serde_json::json!({
        "format": FROZEN_CLIP_FORMAT,
        "name": take.name,
        "rate": { "num": take.rate.num, "den": take.rate.den },
        "range": { "start": take.range.start, "end": take.range.end },
        "loop": { "start": take.range.start, "end": take.range.end },
        "rig": take.rig,
        "channels": [
            channel(&format!("{}.eye", take.pose), &sequence.eye),
            channel(&format!("{}.mouth", take.pose), &sequence.mouth),
        ],
        "provenance": {
            "seed": take.stochastic.seed,
            "prng": take.stochastic.prng,
            "params": {
                "min_frame": params.min_frame,
                "max_frame": params.max_frame,
                "blink_frame": params.blink_frame,
                "animation_frame": params.animation_frame,
            },
            "draws": sequence.draws,
            "source_hash": source_hash,
        },
    });
    let bytes = serde_json::to_vec(&document).expect("a clip document always serializes");
    let freeze_hash = sha256_hex(&bytes);
    Ok(BakeOutcome {
        document,
        bytes,
        freeze_hash,
        draws: sequence.draws,
        source_hash,
        sequence,
    })
}
