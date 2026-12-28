//! torogao-avatar-shell: Torogao's avatar shell — the AIRI
//! shell architecture (VTuber grill item 9) re-derived
//! natively in torogao's idiom. No dependency on the AIRI
//! repo, no code shared with any other engine tree.
//!
//! Two mechanisms:
//!
//! - **Driver abstraction** ([`AvatarDriver`]): one
//!   [`CharacterCore`] drives a character through a single
//!   interface; the backend behind it is swappable at
//!   runtime without the core changing. Two real in-tree
//!   backends ship: [`Live2dDriver`] (torogao-live2d's
//!   parameter evaluator over a loaded Cubism model) and
//!   [`SpineDriver`] (torogao-spine-pose's evaluator over a
//!   Spine skeleton, driven by animation name + time).
//!   Every frame returns a [`FrameOutcome`] naming what
//!   applied and what was refused, per channel, with the
//!   reason — nothing is silently dropped.
//! - **Turn pipeline** ([`TurnPipeline`]): a turn runs
//!   hearing → thinking → speaking in that order, enforced
//!   by [`StageGate`]. Hearing is the consumer-supplied
//!   input text (a transcript; this crate carries no ASR),
//!   thinking is the consumer's [`Reasoner`] (this crate
//!   carries no LLM), and speaking drives the current
//!   backend with the utterance's mouth frame. Every stage
//!   emits a typed [`TurnEvent`] to subscribers and to a
//!   bounded in-pipeline log.
//!
//! Failure discipline (Tiger Style): every failure is a
//! named value, never a panic or a hang. A backend erroring
//! mid-turn fails that turn at the speaking stage by name
//! and the pipeline stays usable; an out-of-order stage is
//! refused by [`ShellError::OutOfOrder`]; a subscriber
//! whose handler errors is dropped by name and the turn
//! completes for the rest. All collections are bounded:
//! [`MAX_INPUT_CHARS`], [`MAX_SUBSCRIBERS`], [`EVENT_LOG_CAP`].

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

// ------------------------------------------------------------------
// Driver abstraction
// ------------------------------------------------------------------

/// One scalar channel a backend accepts: a named parameter
/// with its range and default, in the backend's own census.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelDef {
    /// Channel id (the backend's own parameter vocabulary).
    pub id: String,
    /// Minimum accepted value.
    pub min: f32,
    /// Maximum accepted value.
    pub max: f32,
    /// Value the channel rests at when not driven.
    pub default: f32,
}

/// One frame of drive input to a character: named scalar
/// parameters, an optional named motion/animation, and the
/// pose time. A backend applies the parts it owns and
/// refuses the rest by name in its [`FrameOutcome`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterFrame {
    /// Named scalar parameters, by channel id.
    pub params: BTreeMap<String, f32>,
    /// A named motion/animation to play, if any.
    pub motion: Option<String>,
    /// Pose time in seconds (finite, >= 0; the core refuses
    /// anything else by name).
    pub at_secs: f32,
}

impl CharacterFrame {
    /// An empty frame at t=0.
    pub fn new() -> CharacterFrame {
        CharacterFrame::default()
    }

    /// Set one scalar parameter.
    pub fn with_param(mut self, id: &str, value: f32) -> CharacterFrame {
        self.params.insert(id.to_string(), value);
        self
    }

    /// Set the named motion/animation.
    pub fn with_motion(mut self, name: &str) -> CharacterFrame {
        self.motion = Some(name.to_string());
        self
    }

    /// Set the pose time.
    pub fn at(mut self, secs: f32) -> CharacterFrame {
        self.at_secs = secs;
        self
    }
}

/// What one backend did with one frame: what applied, what
/// was refused (channel id → reason), and a deterministic
/// digest of the driven output so a caller can tell the
/// character actually moved.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameOutcome {
    /// The backend that produced this outcome.
    pub backend: String,
    /// Channel ids (or `motion:<name>`) that applied, in
    /// sorted order.
    pub applied: Vec<String>,
    /// Refused channels, by id, with the reason each.
    pub refused: BTreeMap<String, String>,
    /// Deterministic digest of the driven output (the sum
    /// of the evaluated geometry's coordinates).
    pub digest: f32,
    /// How many driven units the frame produced (Live2D
    /// drawables, Spine bones).
    pub units: usize,
}

/// A named driver failure. A backend returns this instead
/// of panicking; the core and the pipeline surface it
/// unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError(pub String);

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DriverError {}

/// The one driver interface every avatar backend sits
/// behind. The core and the pipeline know only this trait:
/// no consumer hard-wires to one model format.
pub trait AvatarDriver {
    /// The backend's stable name (e.g. `"live2d"`, `"spine"`).
    fn name(&self) -> &str;

    /// The scalar channels this backend accepts, from its
    /// own census. An empty list is honest: a backend
    /// driven purely by motion + time declares no channels.
    fn channels(&self) -> Vec<ChannelDef>;

    /// Drive one frame. Expected failures are
    /// [`DriverError`] values, never panics.
    fn drive(&mut self, frame: &CharacterFrame) -> Result<FrameOutcome, DriverError>;
}

/// The character core: owns the current backend and the
/// frame contract every backend is held to. Swapping the
/// backend ([`CharacterCore::swap`]) changes nothing here.
pub struct CharacterCore {
    driver: Box<dyn AvatarDriver>,
}

impl CharacterCore {
    /// A core over one backend.
    pub fn new(driver: Box<dyn AvatarDriver>) -> CharacterCore {
        CharacterCore { driver }
    }

    /// The current backend's name.
    pub fn backend_name(&self) -> &str {
        self.driver.name()
    }

    /// The current backend's channel census.
    pub fn channels(&self) -> Vec<ChannelDef> {
        self.driver.channels()
    }

    /// Replace the backend; returns the old backend's name.
    /// The core's contract is unchanged by the swap.
    pub fn swap(&mut self, driver: Box<dyn AvatarDriver>) -> String {
        let old = self.driver.name().to_string();
        self.driver = driver;
        old
    }

    /// Drive one frame through the current backend. The
    /// core validates the frame first (finite pose time,
    /// finite parameter values) and refuses by name before
    /// any backend sees it.
    pub fn drive(&mut self, frame: &CharacterFrame) -> Result<FrameOutcome, DriverError> {
        if !frame.at_secs.is_finite() || frame.at_secs < 0.0 {
            return Err(DriverError(format!(
                "frame refused: at_secs {} is not a finite, non-negative time",
                frame.at_secs
            )));
        }
        for (id, value) in &frame.params {
            if !value.is_finite() {
                return Err(DriverError(format!(
                    "frame refused: parameter {id} value {value} is not finite"
                )));
            }
        }
        self.driver.drive(frame)
    }
}

/// The Live2D backend: drives a loaded Cubism model through
/// torogao-live2d's parameter evaluator. Scalar parameters
/// are the model's own parameters; unknown ids are refused
/// by name. A named motion is refused by name in the
/// outcome: this backend, in this shell, drives parameters
/// only (motion3 playback is not wired — see the account's
/// residual line).
pub struct Live2dDriver {
    model: torogao_live2d::Model,
}

impl Live2dDriver {
    /// A driver over a loaded Live2D model.
    pub fn new(model: torogao_live2d::Model) -> Live2dDriver {
        Live2dDriver { model }
    }
}

impl AvatarDriver for Live2dDriver {
    fn name(&self) -> &str {
        "live2d"
    }

    fn channels(&self) -> Vec<ChannelDef> {
        self.model
            .moc3
            .parameters
            .iter()
            .map(|p| ChannelDef {
                id: p.id.clone(),
                min: p.min,
                max: p.max,
                default: p.default,
            })
            .collect()
    }

    fn drive(&mut self, frame: &CharacterFrame) -> Result<FrameOutcome, DriverError> {
        let mut overrides = BTreeMap::new();
        let mut applied = Vec::new();
        let mut refused = BTreeMap::new();
        for (id, value) in &frame.params {
            if self.model.moc3.parameters.iter().any(|p| &p.id == id) {
                overrides.insert(id.clone(), *value);
                applied.push(id.clone());
            } else {
                refused.insert(id.clone(), "no such Live2D parameter".to_string());
            }
        }
        if let Some(motion) = &frame.motion {
            refused.insert(
                format!("motion:{motion}"),
                "the live2d backend in this shell drives parameters only; motion3 playback is not wired".to_string(),
            );
        }
        let evaluation = torogao_live2d::evaluate(&self.model.moc3, &overrides);
        let digest = evaluation
            .drawables
            .iter()
            .flat_map(|d| d.positions.iter())
            .sum();
        Ok(FrameOutcome {
            backend: self.name().to_string(),
            applied,
            refused,
            digest,
            units: evaluation.drawables.len(),
        })
    }
}

/// The Spine backend: drives a Spine skeleton through
/// torogao-spine-pose's evaluator. It is driven by motion
/// (animation name) + pose time and declares no scalar
/// channels; scalar parameters are refused by name in the
/// outcome. A frame with no motion, or a motion the
/// skeleton does not carry, is a named [`DriverError`].
pub struct SpineDriver {
    skel: torogao_spine_pose::SkeletonData,
}

impl SpineDriver {
    /// A driver over a parsed Spine skeleton.
    pub fn new(skel: torogao_spine_pose::SkeletonData) -> SpineDriver {
        SpineDriver { skel }
    }

    /// A driver from a Spine JSON export's text.
    pub fn from_json(text: &str) -> Result<SpineDriver, DriverError> {
        torogao_spine_pose::read_json(text)
            .map(SpineDriver::new)
            .map_err(|e| DriverError(format!("spine skeleton refused: {e}")))
    }

    /// The animation names this skeleton carries, in order.
    pub fn animations(&self) -> Vec<String> {
        self.skel
            .animations
            .iter()
            .map(|a| a.name.clone())
            .collect()
    }
}

impl AvatarDriver for SpineDriver {
    fn name(&self) -> &str {
        "spine"
    }

    fn channels(&self) -> Vec<ChannelDef> {
        Vec::new()
    }

    fn drive(&mut self, frame: &CharacterFrame) -> Result<FrameOutcome, DriverError> {
        let motion = frame.motion.as_deref().ok_or_else(|| {
            DriverError("spine backend refused the frame: no motion (animation) named".to_string())
        })?;
        let anim = self
            .skel
            .animations
            .iter()
            .find(|a| a.name == motion)
            .ok_or_else(|| {
                DriverError(format!(
                    "spine backend refused the frame: no animation named {motion}"
                ))
            })?;
        let mut refused = BTreeMap::new();
        for id in frame.params.keys() {
            refused.insert(
                id.clone(),
                "the spine backend has no scalar parameter channels".to_string(),
            );
        }
        let pose = torogao_spine_pose::Evaluator::new(&self.skel).evaluate(anim, frame.at_secs);
        let digest = pose
            .world
            .iter()
            .map(|m| m.a + m.b + m.c + m.d + m.tx + m.ty)
            .sum();
        Ok(FrameOutcome {
            backend: self.name().to_string(),
            applied: vec![format!("motion:{motion}")],
            refused,
            digest,
            units: pose.world.len(),
        })
    }
}

// ------------------------------------------------------------------
// Turn pipeline
// ------------------------------------------------------------------

/// The longest input a turn accepts, in chars.
pub const MAX_INPUT_CHARS: usize = 4096;
/// The most subscribers a pipeline holds at once.
pub const MAX_SUBSCRIBERS: usize = 64;
/// The most events the pipeline log retains.
pub const EVENT_LOG_CAP: usize = 1024;

/// One stage of a turn, in pipeline order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Input arrives (a transcript; no ASR lives here).
    Hearing,
    /// The consumer's reasoner turns input into an utterance.
    Thinking,
    /// The utterance is spoken: the backend is driven.
    Speaking,
}

impl Stage {
    /// The stage's position in the turn order (0, 1, 2).
    pub fn order(self) -> usize {
        match self {
            Stage::Hearing => 0,
            Stage::Thinking => 1,
            Stage::Speaking => 2,
        }
    }

    /// The stage's name.
    pub fn name(self) -> &'static str {
        match self {
            Stage::Hearing => "hearing",
            Stage::Thinking => "thinking",
            Stage::Speaking => "speaking",
        }
    }

    fn from_order(order: usize) -> Option<Stage> {
        match order {
            0 => Some(Stage::Hearing),
            1 => Some(Stage::Thinking),
            2 => Some(Stage::Speaking),
            _ => None,
        }
    }
}

/// A named pipeline failure. Every variant names its cause;
/// a failed turn never leaves the pipeline unusable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellError {
    /// A stage was advanced out of order.
    OutOfOrder {
        /// The stage the gate expected next.
        expected: &'static str,
        /// The stage that was offered.
        got: &'static str,
    },
    /// The turn input was empty.
    EmptyInput,
    /// The turn input exceeded [`MAX_INPUT_CHARS`].
    InputTooLong {
        /// The input's length in chars.
        len: usize,
        /// The cap.
        cap: usize,
    },
    /// The consumer's reasoner failed, by its own message.
    Reasoner(String),
    /// The backend failed mid-turn, by its own message.
    Backend(String),
    /// The subscriber cap was reached.
    SubscriberCap {
        /// The cap.
        cap: usize,
    },
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellError::OutOfOrder { expected, got } => {
                write!(f, "stage out of order: expected {expected}, got {got}")
            }
            ShellError::EmptyInput => write!(f, "turn input is empty"),
            ShellError::InputTooLong { len, cap } => {
                write!(f, "turn input is {len} chars, over the {cap}-char cap")
            }
            ShellError::Reasoner(msg) => write!(f, "reasoner failed: {msg}"),
            ShellError::Backend(msg) => write!(f, "backend failed: {msg}"),
            ShellError::SubscriberCap { cap } => {
                write!(f, "subscriber cap of {cap} reached")
            }
        }
    }
}

impl std::error::Error for ShellError {}

/// The per-turn stage gate: stages advance hearing →
/// thinking → speaking, each exactly once, in order. Any
/// other offer is refused by name. The pipeline runs every
/// turn through its own gate; the gate is public so a
/// consumer staging its own turn can be held to the same
/// order.
#[derive(Debug, Clone)]
pub struct StageGate {
    next: usize,
}

impl Default for StageGate {
    fn default() -> StageGate {
        StageGate::new()
    }
}

impl StageGate {
    /// A fresh gate, expecting hearing.
    pub fn new() -> StageGate {
        StageGate { next: 0 }
    }

    /// Advance the gate with the next stage. Out-of-order
    /// (including a repeat, or speaking first) is refused
    /// by name and the gate does not move.
    pub fn advance(&mut self, stage: Stage) -> Result<(), ShellError> {
        if stage.order() != self.next {
            let expected = Stage::from_order(self.next)
                .map(|s| s.name())
                .unwrap_or("end-of-turn");
            return Err(ShellError::OutOfOrder {
                expected,
                got: stage.name(),
            });
        }
        self.next += 1;
        Ok(())
    }

    /// True once all three stages have advanced in order.
    pub fn is_complete(&self) -> bool {
        self.next == 3
    }
}

/// What a turn event carries, by stage.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnEventKind {
    /// Hearing: the input text arrived.
    Heard {
        /// The input text.
        text: String,
    },
    /// Thinking: the reasoner produced the utterance.
    Thought {
        /// The utterance text.
        text: String,
    },
    /// Speaking: the backend was driven with the utterance.
    Spoke {
        /// The utterance text.
        text: String,
        /// The backend that was driven.
        backend: String,
        /// The driven frame's digest.
        digest: f32,
    },
    /// A stage failed; the turn ended here, by name.
    Failed {
        /// The reason, from the failing leg.
        reason: String,
    },
    /// A subscriber errored on an event and was dropped;
    /// the turn continued without it.
    SubscriberDropped {
        /// The dropped subscriber's id.
        id: u64,
        /// Why its handler failed.
        reason: String,
    },
}

/// One typed event in a turn's stream: displays and tools
/// subscribe to these; the pipeline log retains them.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnEvent {
    /// The turn this event belongs to (0-based, per pipeline).
    pub turn: u64,
    /// The stage that emitted it.
    pub stage: Stage,
    /// The event's payload.
    pub kind: TurnEventKind,
}

/// The thinking leg, supplied by the consumer: heard text
/// in, utterance text out. This crate carries no LLM; a
/// failure is the reasoner's own message, surfaced by name.
pub trait Reasoner {
    /// Turn heard text into the utterance to speak.
    fn think(&mut self, heard: &str) -> Result<String, String>;
}

/// A subscriber to the turn event stream. Returning `Err`
/// disconnects the subscriber: it is dropped by name and
/// receives no further events; the turn is unaffected.
pub trait Subscriber {
    /// Handle one event.
    fn on_event(&mut self, event: &TurnEvent) -> Result<(), String>;
}

impl<F> Subscriber for F
where
    F: FnMut(&TurnEvent) -> Result<(), String>,
{
    fn on_event(&mut self, event: &TurnEvent) -> Result<(), String> {
        self(event)
    }
}

/// One turn's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnInput {
    /// The heard text (a transcript from the consumer's
    /// input leg; this crate carries no ASR).
    pub text: String,
    /// A named motion/animation for the speaking frame, if
    /// the consumer wants one.
    pub motion: Option<String>,
}

impl TurnInput {
    /// A turn from heard text alone.
    pub fn new(text: &str) -> TurnInput {
        TurnInput {
            text: text.to_string(),
            motion: None,
        }
    }

    /// A turn from heard text plus a named motion.
    pub fn with_motion(text: &str, motion: &str) -> TurnInput {
        TurnInput {
            text: text.to_string(),
            motion: Some(motion.to_string()),
        }
    }
}

/// One completed turn's record.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnRecord {
    /// The turn number.
    pub turn: u64,
    /// What was heard.
    pub heard: String,
    /// What the reasoner produced.
    pub thought: String,
    /// What was spoken (the same text as `thought`; the
    /// record keeps the stage's own name for it).
    pub spoken: String,
    /// The speaking frame's outcome from the backend.
    pub outcome: FrameOutcome,
}

/// The turn pipeline: a character core plus a consumer
/// reasoner, running staged turns and streaming typed
/// events to subscribers.
pub struct TurnPipeline<R: Reasoner> {
    core: CharacterCore,
    reasoner: R,
    subscribers: Vec<(u64, Box<dyn Subscriber>)>,
    next_subscriber: u64,
    next_turn: u64,
    log: VecDeque<TurnEvent>,
    dropped_subscribers: usize,
}

impl<R: Reasoner> TurnPipeline<R> {
    /// A pipeline over a character core and a reasoner.
    pub fn new(core: CharacterCore, reasoner: R) -> TurnPipeline<R> {
        TurnPipeline {
            core,
            reasoner,
            subscribers: Vec::new(),
            next_subscriber: 0,
            next_turn: 0,
            log: VecDeque::new(),
            dropped_subscribers: 0,
        }
    }

    /// The current backend's name.
    pub fn backend_name(&self) -> &str {
        self.core.backend_name()
    }

    /// Swap the backend behind the core; returns the old
    /// backend's name. Turns before and after the swap run
    /// through the same pipeline unchanged.
    pub fn swap_backend(&mut self, driver: Box<dyn AvatarDriver>) -> String {
        self.core.swap(driver)
    }

    /// Subscribe to the event stream; returns the
    /// subscriber's id. Refused by name at the cap.
    pub fn subscribe(&mut self, sub: Box<dyn Subscriber>) -> Result<u64, ShellError> {
        if self.subscribers.len() >= MAX_SUBSCRIBERS {
            return Err(ShellError::SubscriberCap {
                cap: MAX_SUBSCRIBERS,
            });
        }
        let id = self.next_subscriber;
        self.next_subscriber += 1;
        self.subscribers.push((id, sub));
        Ok(id)
    }

    /// How many subscribers have been dropped after erroring.
    pub fn dropped_subscribers(&self) -> usize {
        self.dropped_subscribers
    }

    /// The retained event log, oldest first (bounded at
    /// [`EVENT_LOG_CAP`]).
    pub fn events(&self) -> Vec<TurnEvent> {
        self.log.iter().cloned().collect()
    }

    fn emit(&mut self, event: TurnEvent) {
        if self.log.len() >= EVENT_LOG_CAP {
            self.log.pop_front();
        }
        self.log.push_back(event.clone());
        let mut dropped: Vec<(u64, String)> = Vec::new();
        for (id, sub) in self.subscribers.iter_mut() {
            if let Err(reason) = sub.on_event(&event) {
                dropped.push((*id, reason));
            }
        }
        if dropped.is_empty() {
            return;
        }
        let dropped_ids: Vec<u64> = dropped.iter().map(|(id, _)| *id).collect();
        self.subscribers.retain(|(id, _)| !dropped_ids.contains(id));
        self.dropped_subscribers += dropped.len();
        for (id, reason) in dropped {
            let note = TurnEvent {
                turn: event.turn,
                stage: event.stage,
                kind: TurnEventKind::SubscriberDropped { id, reason },
            };
            if self.log.len() >= EVENT_LOG_CAP {
                self.log.pop_front();
            }
            self.log.push_back(note.clone());
            // A subscriber erroring on the drop note is
            // counted and removed below, never recursed on:
            // the note is the last word for this drop.
            let mut note_dropped: Vec<u64> = Vec::new();
            for (sid, sub) in self.subscribers.iter_mut() {
                if sub.on_event(&note).is_err() {
                    note_dropped.push(*sid);
                }
            }
            if !note_dropped.is_empty() {
                self.dropped_subscribers += note_dropped.len();
                self.subscribers
                    .retain(|(sid, _)| !note_dropped.contains(sid));
            }
        }
    }

    /// Run one turn: hearing → thinking → speaking, in
    /// order, streaming every stage as an event. A failure
    /// at any stage is returned by name, recorded as a
    /// `Failed` event, and leaves the pipeline usable for
    /// the next turn.
    pub fn run_turn(&mut self, input: &TurnInput) -> Result<TurnRecord, ShellError> {
        let text = input.text.trim();
        if text.is_empty() {
            return Err(ShellError::EmptyInput);
        }
        let len = text.chars().count();
        if len > MAX_INPUT_CHARS {
            return Err(ShellError::InputTooLong {
                len,
                cap: MAX_INPUT_CHARS,
            });
        }
        let turn = self.next_turn;
        self.next_turn += 1;
        let mut gate = StageGate::new();

        gate.advance(Stage::Hearing)?;
        self.emit(TurnEvent {
            turn,
            stage: Stage::Hearing,
            kind: TurnEventKind::Heard {
                text: text.to_string(),
            },
        });

        gate.advance(Stage::Thinking)?;
        let thought = match self.reasoner.think(text) {
            Ok(thought) => thought,
            Err(reason) => {
                self.emit(TurnEvent {
                    turn,
                    stage: Stage::Thinking,
                    kind: TurnEventKind::Failed {
                        reason: reason.clone(),
                    },
                });
                return Err(ShellError::Reasoner(reason));
            }
        };
        self.emit(TurnEvent {
            turn,
            stage: Stage::Thinking,
            kind: TurnEventKind::Thought {
                text: thought.clone(),
            },
        });

        gate.advance(Stage::Speaking)?;
        // The speaking frame: the mouth opens for a
        // non-empty utterance. Backends that do not own
        // ParamMouthOpenY refuse it by name in the outcome;
        // motion-driven backends take the turn's motion.
        let mouth = if thought.is_empty() { 0.0 } else { 0.6 };
        let mut frame = CharacterFrame::new()
            .with_param("ParamMouthOpenY", mouth)
            .at(turn as f32 * 0.5);
        if let Some(motion) = &input.motion {
            frame = frame.with_motion(motion);
        }
        let outcome = match self.core.drive(&frame) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.emit(TurnEvent {
                    turn,
                    stage: Stage::Speaking,
                    kind: TurnEventKind::Failed {
                        reason: err.0.clone(),
                    },
                });
                return Err(ShellError::Backend(err.0));
            }
        };
        self.emit(TurnEvent {
            turn,
            stage: Stage::Speaking,
            kind: TurnEventKind::Spoke {
                text: thought.clone(),
                backend: outcome.backend.clone(),
                digest: outcome.digest,
            },
        });
        debug_assert!(gate.is_complete());
        Ok(TurnRecord {
            turn,
            heard: text.to_string(),
            thought: thought.clone(),
            spoken: thought,
            outcome,
        })
    }
}
