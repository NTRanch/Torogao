//! The actor state machine: current state + history stack + queued
//! state-change requests, evaluated by a deterministic integer tick.

use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use combat_data::templates::{StateKind, StateTemplate, StateTemplateLibrary};

/// Name of the machine-native director-slaved state. Entering it
/// preserves the interrupted state on the history stack; exiting
/// restores that state. (Pure Onyx's `SlavedToDirector`; the cinematic
/// scene player of lane B1 slaves actors through exactly this pair.)
pub const DIRECTOR_STATE: &str = "slaved_to_director";

/// Maximum interrupted states retained on the history stack.
pub const MAX_HISTORY: usize = 32;

/// Maximum queued, unprocessed change requests.
pub const MAX_QUEUE: usize = 64;

/// Every refusal the machine can make, each naming what was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineError {
    /// A change request (or initial state) named an unregistered state.
    UnknownState { state: String },
    /// A state name was registered twice.
    DuplicateState { state: String },
    /// A pop / director-exit was attempted with an empty history stack.
    HistoryUnderflow,
    /// A push would exceed [`MAX_HISTORY`].
    HistoryOverflow { max: usize },
    /// A request would exceed [`MAX_QUEUE`].
    QueueOverflow { max: usize },
    /// The machine was built over a registry with no states.
    EmptyRegistry,
    /// A director-exit was attempted while not in the director state.
    NotSlaved { current: String },
    /// The tranche-1 template library failed to parse.
    TemplateLibrary { message: String },
    /// A restored state instance records a kind that disagrees with
    /// the kind of the registered unit of the same name.
    KindMismatch { state: String },
}

impl fmt::Display for MachineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownState { state } => {
                write!(f, "unknown state: '{state}' is not registered")
            }
            Self::DuplicateState { state } => {
                write!(f, "duplicate state: '{state}' is already registered")
            }
            Self::HistoryUnderflow => {
                write!(f, "history underflow: state history stack is empty")
            }
            Self::HistoryOverflow { max } => {
                write!(
                    f,
                    "history overflow: state history stack is full (max {max})"
                )
            }
            Self::QueueOverflow { max } => {
                write!(
                    f,
                    "queue overflow: change-request queue is full (max {max})"
                )
            }
            Self::EmptyRegistry => write!(f, "empty registry: no states registered"),
            Self::NotSlaved { current } => {
                write!(
                    f,
                    "not slaved: current state '{current}' is not '{DIRECTOR_STATE}'"
                )
            }
            Self::TemplateLibrary { message } => {
                write!(f, "state-templates/1 library error: {message}")
            }
            Self::KindMismatch { state } => {
                write!(
                    f,
                    "kind mismatch: state '{state}' records a kind its registered unit does not have"
                )
            }
        }
    }
}

impl std::error::Error for MachineError {}

/// A named code unit the machine can run. Template states and the
/// machine-native director state both implement this one trait.
pub trait StateUnit {
    /// The state's registered name (for templates: the template id).
    fn name(&self) -> &str;
    /// The `state-templates/1` kind, or `None` for machine-native states.
    fn template_kind(&self) -> Option<StateKind>;
    /// Frames the state runs before expiring, if it expires on its own.
    fn duration_frames(&self) -> Option<u64>;
    /// Kind of the state entered on expiry, resolved through the
    /// registry, or `None` for states that never expire / are terminal.
    fn expiry_kind(&self) -> Option<StateKind>;
}

/// A state unit backed by one `state-templates/1` template.
///
/// The unextended format has no lifetime field, so duration is derived
/// from the kind's existing duration-like parameter:
///
/// | kind | duration param | expiry kind |
/// |---|---|---|
/// | `nudge` | `nudge_frames` | `leash_idle` |
/// | `turning` | `turn_frames` | `leash_idle` |
/// | `short_stun` / `long_stun` | `duration_frames` | `leash_idle` |
/// | `launched` | `air_frames` | `knocked_down` |
/// | `knocked_down` | `down_frames` | `getting_up` |
/// | `getting_up` | `getup_frames` | `leash_idle` |
/// | `defend` | `guard_frames` | `leash_idle` |
/// | all others | — (runs until a request moves it) | — |
///
/// `death` is terminal by design: its `death_frames` is a presentation
/// length, not a machine lifetime, so it never expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateUnit {
    template: StateTemplate,
}

impl TemplateUnit {
    #[must_use]
    pub fn new(template: StateTemplate) -> Self {
        Self { template }
    }

    #[must_use]
    pub fn template(&self) -> &StateTemplate {
        &self.template
    }
}

impl StateUnit for TemplateUnit {
    fn name(&self) -> &str {
        &self.template.id
    }

    fn template_kind(&self) -> Option<StateKind> {
        Some(self.template.kind)
    }

    fn duration_frames(&self) -> Option<u64> {
        let param = match self.template.kind {
            StateKind::Nudge => "nudge_frames",
            StateKind::Turning => "turn_frames",
            StateKind::ShortStun | StateKind::LongStun => "duration_frames",
            StateKind::Launched => "air_frames",
            StateKind::KnockedDown => "down_frames",
            StateKind::GettingUp => "getup_frames",
            StateKind::Defend => "guard_frames",
            _ => return None,
        };
        self.template
            .param(param)
            .map(|v| u64::try_from(v).unwrap_or(0))
    }

    fn expiry_kind(&self) -> Option<StateKind> {
        match self.template.kind {
            StateKind::Launched => Some(StateKind::KnockedDown),
            StateKind::KnockedDown => Some(StateKind::GettingUp),
            StateKind::GettingUp
            | StateKind::ShortStun
            | StateKind::LongStun
            | StateKind::Nudge
            | StateKind::Turning
            | StateKind::Defend => Some(StateKind::LeashIdle),
            _ => None,
        }
    }
}

/// The machine-native director-slaved state (see [`DIRECTOR_STATE`]).
/// It has no template kind and no duration: only a director exit
/// (a pop) leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectorUnit;

impl StateUnit for DirectorUnit {
    fn name(&self) -> &str {
        DIRECTOR_STATE
    }

    fn template_kind(&self) -> Option<StateKind> {
        None
    }

    fn duration_frames(&self) -> Option<u64> {
        None
    }

    fn expiry_kind(&self) -> Option<StateKind> {
        None
    }
}

/// The set of states a machine may enter. Registration is explicit and
/// duplicate names are refused — binding is by registry, never by
/// name-pattern (AP-9).
#[derive(Default)]
pub struct Registry {
    units: Vec<Box<dyn StateUnit>>,
}

impl Registry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one state unit.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::DuplicateState`] if the name is taken.
    pub fn register(&mut self, unit: Box<dyn StateUnit>) -> Result<(), MachineError> {
        if self.get(unit.name()).is_some() {
            return Err(MachineError::DuplicateState {
                state: unit.name().to_owned(),
            });
        }
        self.units.push(unit);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&dyn StateUnit> {
        self.units
            .iter()
            .map(AsRef::as_ref)
            .find(|u| u.name() == name)
    }

    #[must_use]
    pub fn get_by_kind(&self, kind: StateKind) -> Option<&dyn StateUnit> {
        self.units
            .iter()
            .map(AsRef::as_ref)
            .find(|u| u.template_kind() == Some(kind))
    }

    /// Registered state names, in registration order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.units.iter().map(|u| u.name()).collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// Build a registry from a parsed `state-templates/1` library, plus
    /// the machine-native director-slaved state.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::DuplicateState`] on a duplicate template id.
    pub fn from_library(library: &StateTemplateLibrary) -> Result<Self, MachineError> {
        let mut registry = Self::new();
        for template in &library.templates {
            registry.register(Box::new(TemplateUnit::new(template.clone())))?;
        }
        registry.register(Box::new(DirectorUnit))?;
        Ok(registry)
    }
}

/// Build the registry over the tranche-1 crate's built-in
/// `state-templates/1` library (the 13 templates, imported — not copied).
///
/// # Errors
///
/// Returns [`MachineError::TemplateLibrary`] if the built-in document
/// ever fails to parse (a tranche-1 crate defect, gate-tested there).
pub fn builtin_registry() -> Result<Registry, MachineError> {
    let library = combat_data::builtin_library().map_err(|e| MachineError::TemplateLibrary {
        message: e.to_string(),
    })?;
    Registry::from_library(&library)
}

/// How a change request moves the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionMode {
    /// Replace the current state; history is untouched.
    Replace,
    /// Push the current state onto the history stack, then enter.
    Push,
    /// Pop the history stack and restore the interrupted state.
    /// (`target` is ignored; the restored state is whatever was pushed.)
    Pop,
    /// Enter the director-slaved state, preserving the current state
    /// on the history stack. (`target` is ignored.)
    EnterDirector,
    /// Exit the director-slaved state, restoring the preserved state.
    /// (`target` is ignored.)
    ExitDirector,
}

/// One queued state-change request: inspectable before it is applied,
/// applied only by [`ActorMachine::tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRequest {
    pub target: String,
    pub mode: TransitionMode,
    pub reason: String,
}

impl ChangeRequest {
    #[must_use]
    pub fn replace(target: &str, reason: &str) -> Self {
        Self {
            target: target.to_owned(),
            mode: TransitionMode::Replace,
            reason: reason.to_owned(),
        }
    }

    #[must_use]
    pub fn push(target: &str, reason: &str) -> Self {
        Self {
            target: target.to_owned(),
            mode: TransitionMode::Push,
            reason: reason.to_owned(),
        }
    }

    #[must_use]
    pub fn pop(reason: &str) -> Self {
        Self {
            target: String::new(),
            mode: TransitionMode::Pop,
            reason: reason.to_owned(),
        }
    }

    #[must_use]
    pub fn enter_director(reason: &str) -> Self {
        Self {
            target: DIRECTOR_STATE.to_owned(),
            mode: TransitionMode::EnterDirector,
            reason: reason.to_owned(),
        }
    }

    #[must_use]
    pub fn exit_director(reason: &str) -> Self {
        Self {
            target: String::new(),
            mode: TransitionMode::ExitDirector,
            reason: reason.to_owned(),
        }
    }
}

/// A state the machine is in (or was in, on the history stack): the
/// unit's name and kind, plus integer frame bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateInstance {
    pub name: String,
    pub kind: Option<StateKind>,
    pub entered_frame: u64,
    pub frames_in_state: u64,
}

/// Registry facts about one state (see [`ActorMachine::state_facts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateFacts {
    /// Frames the state runs before expiring, if it expires.
    pub duration_frames: Option<u64>,
    /// Name of the state entered on expiry, if any.
    pub expiry_target: Option<String>,
}

/// The actor state machine. Deterministic: the same request sequence
/// and tick count always produce the same trace, byte for byte.
pub struct ActorMachine {
    registry: Rc<Registry>,
    current: StateInstance,
    history: Vec<StateInstance>,
    queue: VecDeque<ChangeRequest>,
    frame: u64,
    trace: Vec<String>,
}

impl ActorMachine {
    /// Start a machine in `initial`.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::EmptyRegistry`] for an empty registry and
    /// [`MachineError::UnknownState`] if `initial` is not registered.
    pub fn new(registry: Registry, initial: &str) -> Result<Self, MachineError> {
        if registry.is_empty() {
            return Err(MachineError::EmptyRegistry);
        }
        let unit = registry
            .get(initial)
            .ok_or_else(|| MachineError::UnknownState {
                state: initial.to_owned(),
            })?;
        let current = StateInstance {
            name: unit.name().to_owned(),
            kind: unit.template_kind(),
            entered_frame: 0,
            frames_in_state: 0,
        };
        let mut machine = Self {
            registry: Rc::new(registry),
            current,
            history: Vec::new(),
            queue: VecDeque::new(),
            frame: 0,
            trace: Vec::new(),
        };
        machine.log(&format!("enter {} (initial)", machine.current.name));
        Ok(machine)
    }

    /// A second machine sharing this machine's registry, holding its
    /// own copy of the runtime state (current, history, queue, frame,
    /// trace). Mutating the fork never touches the original — the
    /// inspection dry-run is built on exactly this.
    #[must_use]
    pub fn fork(&self) -> Self {
        Self {
            registry: Rc::clone(&self.registry),
            current: self.current.clone(),
            history: self.history.clone(),
            queue: self.queue.clone(),
            frame: self.frame,
            trace: self.trace.clone(),
        }
    }

    /// Rebuild a machine from restored parts — the snapshot route.
    /// Every named state is validated against the registry: unknown
    /// names are refused by name, and an instance whose recorded kind
    /// disagrees with its registered unit is refused as a kind
    /// mismatch. Stack and queue bounds are enforced as at runtime.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::EmptyRegistry`],
    /// [`MachineError::UnknownState`], [`MachineError::KindMismatch`],
    /// [`MachineError::HistoryOverflow`], or
    /// [`MachineError::QueueOverflow`] on the corresponding violation.
    pub fn from_parts(
        registry: Registry,
        current: StateInstance,
        history: Vec<StateInstance>,
        queue: Vec<ChangeRequest>,
        frame: u64,
        trace: Vec<String>,
    ) -> Result<Self, MachineError> {
        if registry.is_empty() {
            return Err(MachineError::EmptyRegistry);
        }
        if history.len() > MAX_HISTORY {
            return Err(MachineError::HistoryOverflow { max: MAX_HISTORY });
        }
        if queue.len() > MAX_QUEUE {
            return Err(MachineError::QueueOverflow { max: MAX_QUEUE });
        }
        for instance in std::iter::once(&current).chain(history.iter()) {
            let unit = registry
                .get(&instance.name)
                .ok_or_else(|| MachineError::UnknownState {
                    state: instance.name.clone(),
                })?;
            if unit.template_kind() != instance.kind {
                return Err(MachineError::KindMismatch {
                    state: instance.name.clone(),
                });
            }
        }
        for request in &queue {
            if matches!(request.mode, TransitionMode::Replace | TransitionMode::Push)
                && registry.get(&request.target).is_none()
            {
                return Err(MachineError::UnknownState {
                    state: request.target.clone(),
                });
            }
        }
        Ok(Self {
            registry: Rc::new(registry),
            current,
            history,
            queue: queue.into(),
            frame,
            trace,
        })
    }

    /// Registry facts about one state name, for inspection: the
    /// state's lifetime and the name of the state it expires into.
    /// `None` when the name is not registered.
    #[must_use]
    pub fn state_facts(&self, name: &str) -> Option<StateFacts> {
        let unit = self.registry.get(name)?;
        let expiry_target = unit
            .expiry_kind()
            .and_then(|kind| self.registry.get_by_kind(kind))
            .map(|target| target.name().to_owned());
        Some(StateFacts {
            duration_frames: unit.duration_frames(),
            expiry_target,
        })
    }

    #[must_use]
    pub fn current(&self) -> &StateInstance {
        &self.current
    }

    /// The history stack, oldest interrupted state first.
    #[must_use]
    pub fn history(&self) -> &[StateInstance] {
        &self.history
    }

    /// Queued, not-yet-applied change requests, oldest first.
    #[must_use]
    pub fn pending_requests(&self) -> Vec<&ChangeRequest> {
        self.queue.iter().collect()
    }

    /// Ticks elapsed.
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The full deterministic trace, one line per event.
    #[must_use]
    pub fn trace(&self) -> &[String] {
        &self.trace
    }

    /// The trace as one string (lines joined by `\n`, trailing `\n`).
    #[must_use]
    pub fn trace_text(&self) -> String {
        let mut out = String::new();
        for line in &self.trace {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    /// FNV-1a 64-bit hash of [`Self::trace_text`] — the twin-run
    /// determinism digest.
    #[must_use]
    pub fn trace_hash(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.trace_text().bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Queue a change request. Requests to unregistered states are
    /// refused here, by name, and never enter the queue.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::UnknownState`] for a `Replace`/`Push`
    /// request naming an unregistered state, and
    /// [`MachineError::QueueOverflow`] when the queue is full.
    pub fn request(&mut self, request: ChangeRequest) -> Result<(), MachineError> {
        match request.mode {
            TransitionMode::Replace | TransitionMode::Push => {
                if self.registry.get(&request.target).is_none() {
                    return Err(MachineError::UnknownState {
                        state: request.target,
                    });
                }
            }
            TransitionMode::Pop | TransitionMode::EnterDirector | TransitionMode::ExitDirector => {}
        }
        if self.queue.len() >= MAX_QUEUE {
            return Err(MachineError::QueueOverflow { max: MAX_QUEUE });
        }
        self.queue.push_back(request);
        Ok(())
    }

    /// Immediately enter the director-slaved state, preserving the
    /// current state on the history stack. (The queued form is
    /// [`ChangeRequest::enter_director`].)
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::HistoryOverflow`] when the stack is full.
    pub fn enter_director_slaved(&mut self) -> Result<(), MachineError> {
        self.apply_enter_director()
    }

    /// Immediately exit the director-slaved state, restoring the state
    /// preserved by [`Self::enter_director_slaved`].
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::NotSlaved`] when the current state is not
    /// the director state, and [`MachineError::HistoryUnderflow`] when
    /// no preserved state remains.
    pub fn exit_director_slaved(&mut self) -> Result<(), MachineError> {
        if self.current.name != DIRECTOR_STATE {
            return Err(MachineError::NotSlaved {
                current: self.current.name.clone(),
            });
        }
        self.apply_pop()
    }

    /// One deterministic evaluation step: apply every queued request in
    /// FIFO order, age the current state by one frame, then apply its
    /// expiry transition if its duration has run out.
    ///
    /// # Errors
    ///
    /// Returns [`MachineError::HistoryUnderflow`] if a queued pop /
    /// director-exit finds an empty history stack (the request is
    /// dropped, the refusal is traced, the state is unchanged), and
    /// [`MachineError::NotSlaved`] for a queued director-exit outside
    /// the director state.
    pub fn tick(&mut self) -> Result<(), MachineError> {
        while let Some(request) = self.queue.pop_front() {
            self.apply(&request)?;
        }
        self.current.frames_in_state += 1;
        self.apply_expiry();
        self.frame += 1;
        Ok(())
    }

    /// Tick `frames` times.
    ///
    /// # Errors
    ///
    /// Propagates the first [`MachineError`] from [`Self::tick`].
    pub fn tick_n(&mut self, frames: u64) -> Result<(), MachineError> {
        for _ in 0..frames {
            self.tick()?;
        }
        Ok(())
    }

    fn apply(&mut self, request: &ChangeRequest) -> Result<(), MachineError> {
        match request.mode {
            TransitionMode::Replace => {
                let from = self.current.name.clone();
                self.enter(&request.target);
                self.log(&format!(
                    "replace {from} -> {} ({})",
                    request.target, request.reason
                ));
                Ok(())
            }
            TransitionMode::Push => {
                if self.history.len() >= MAX_HISTORY {
                    return Err(MachineError::HistoryOverflow { max: MAX_HISTORY });
                }
                let from = self.current.name.clone();
                self.history.push(self.current.clone());
                self.enter(&request.target);
                self.log(&format!(
                    "push {from} -> {} (history depth {}) ({})",
                    request.target,
                    self.history.len(),
                    request.reason
                ));
                Ok(())
            }
            TransitionMode::Pop => self.apply_pop(),
            TransitionMode::EnterDirector => self.apply_enter_director(),
            TransitionMode::ExitDirector => self.exit_director_slaved(),
        }
    }

    fn apply_pop(&mut self) -> Result<(), MachineError> {
        let Some(restored) = self.history.pop() else {
            self.log("refused pop: history underflow");
            return Err(MachineError::HistoryUnderflow);
        };
        let from = self.current.name.clone();
        self.current = StateInstance {
            entered_frame: self.frame,
            frames_in_state: 0,
            ..restored
        };
        self.log(&format!("pop {from} -> {}", self.current.name));
        Ok(())
    }

    fn apply_enter_director(&mut self) -> Result<(), MachineError> {
        if self.history.len() >= MAX_HISTORY {
            return Err(MachineError::HistoryOverflow { max: MAX_HISTORY });
        }
        let preserved = self.current.name.clone();
        self.history.push(self.current.clone());
        self.enter(DIRECTOR_STATE);
        self.log(&format!(
            "director enter (preserved {preserved}, history depth {})",
            self.history.len()
        ));
        Ok(())
    }

    fn apply_expiry(&mut self) {
        let (duration, expiry_kind) = {
            let Some(unit) = self.registry.get(&self.current.name) else {
                return;
            };
            (unit.duration_frames(), unit.expiry_kind())
        };
        let Some(duration) = duration else { return };
        if self.current.frames_in_state < duration {
            return;
        }
        let Some(kind) = expiry_kind else { return };
        let Some(target) = self.registry.get_by_kind(kind) else {
            self.log(&format!(
                "expire {} (no {} state registered; stays)",
                self.current.name,
                kind.as_str()
            ));
            return;
        };
        let from = self.current.name.clone();
        let target_name = target.name().to_owned();
        self.enter(&target_name);
        self.log(&format!("expire {from} -> {target_name}"));
    }

    fn enter(&mut self, name: &str) {
        let kind = self.registry.get(name).and_then(StateUnit::template_kind);
        self.current = StateInstance {
            name: name.to_owned(),
            kind,
            entered_frame: self.frame,
            frames_in_state: 0,
        };
    }

    fn log(&mut self, event: &str) {
        self.trace.push(format!("f={} {event}", self.frame));
    }
}

/// A fixed scripted scenario over the built-in registry — the shared
/// input of the determinism twin-run gate and the `trace_dump` binary.
/// Exercises replace, push/pop, the stun expiry, the launched →
/// knocked-down → getting-up expiry chain, and a director slave/restore.
///
/// # Errors
///
/// Propagates any [`MachineError`] the scripted requests produce.
pub fn demo_scenario() -> Result<ActorMachine, MachineError> {
    let mut machine = ActorMachine::new(builtin_registry()?, "tpl-leash-idle")?;
    machine.tick_n(3)?;
    machine.request(ChangeRequest::push("tpl-engage", "target in range"))?;
    machine.tick_n(2)?;
    machine.request(ChangeRequest::pop("engagement over"))?;
    machine.tick_n(1)?;
    machine.request(ChangeRequest::replace("tpl-short-stun", "hit connects"))?;
    machine.tick_n(30)?; // short stun expires back to leash idle
    machine.enter_director_slaved()?;
    machine.tick_n(5)?;
    machine.exit_director_slaved()?;
    machine.request(ChangeRequest::replace("tpl-launched", "launch hit"))?;
    machine.tick_n(36)?; // launched expires to knocked_down
    machine.tick_n(48)?; // knocked_down expires to getting_up
    machine.tick_n(24)?; // getting_up expires to leash_idle
    machine.tick_n(2)?;
    Ok(machine)
}
