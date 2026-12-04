//! Inspection — the read-only query surface over [`ActorMachine`],
//! added under the Owner commission of 2026-12-04 (which supersedes
//! the T7 plan's library-only deferral for this crate).
//!
//! Three faces share this one core: the library API (this module),
//! the `actor-inspect` CLI, and the `actor-mcp` server. Every query
//! renders its answer as a canonical `combat_data::json` document —
//! the tranche-1 crate's strict JSON, reused, not forked — so the
//! three faces return byte-identical documents by construction.
//!
//! HARD INVARIANT: inspection never mutates the inspected machine.
//! Every query takes `&ActorMachine`; the dry-run evaluates on a
//! [`ActorMachine::fork`] and drops it. The gate suite asserts the
//! machine's [`state_hash`] is unchanged across every query class.
//!
//! GUARD MODEL: the base machine has no transition table — a change
//! request applies unless one of the machine's own preconditions
//! refuses it. Inspection names those preconditions as guards and
//! evaluates each with its observed input value, in the order the
//! machine itself checks them (request-time checks first, then
//! apply-time), which is what answers "why didn't it fire": the
//! first failing guard, by name, with the offending value.

use std::fmt;

use combat_data::json::{self, Value};
use combat_data::templates::StateKind;

use crate::machine::{
    ActorMachine, ChangeRequest, MachineError, Registry, StateInstance, TransitionMode,
    DIRECTOR_STATE, MAX_HISTORY, MAX_QUEUE,
};
use crate::strategy::{
    BossHitStrategy, ConnectionStrategy, DefaultConnectionStrategy, DefaultHitStrategy, HitContext,
    HitPacket, HitStrategy, ProjectileConnectionStrategy,
};

/// Format id of the snapshot document.
pub const SNAPSHOT_FORMAT: &str = "actor-snapshot/1";
/// Format id of the current-state document.
pub const CURRENT_FORMAT: &str = "actor-current/1";
/// Format id of the history document.
pub const HISTORY_FORMAT: &str = "actor-history/1";
/// Format id of the pending-requests document.
pub const PENDING_FORMAT: &str = "actor-pending/1";
/// Format id of the guard-evaluation document.
pub const EVALUATION_FORMAT: &str = "actor-evaluation/1";
/// Format id of the dry-run document.
pub const DRY_RUN_FORMAT: &str = "actor-dry-run/1";
/// Format id of the strategy document.
pub const STRATEGY_FORMAT: &str = "actor-strategy/1";
/// Format id of the trace document.
pub const TRACE_FORMAT: &str = "actor-trace/1";

/// Every refusal the inspection layer can make, each naming what was
/// refused. Machine refusals pass through unchanged so all three
/// faces refuse in the machine's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectError {
    /// A refusal from the machine itself.
    Machine(MachineError),
    /// The document is not valid strict JSON, or not the expected
    /// format.
    BadDocument { message: String },
    /// A required field is absent or has the wrong shape.
    BadField { field: String, message: String },
    /// A strategy assignment names a strategy the crate does not have.
    UnknownStrategy { name: String },
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Machine(e) => write!(f, "{e}"),
            Self::BadDocument { message } => {
                write!(f, "bad document: {message}")
            }
            Self::BadField { field, message } => {
                write!(f, "bad field '{field}': {message}")
            }
            Self::UnknownStrategy { name } => {
                write!(
                    f,
                    "unknown strategy: '{name}' is not a strategy this crate has"
                )
            }
        }
    }
}

impl std::error::Error for InspectError {}

impl From<MachineError> for InspectError {
    fn from(e: MachineError) -> Self {
        Self::Machine(e)
    }
}

fn bad_field(field: &str, message: &str) -> InspectError {
    InspectError::BadField {
        field: field.to_owned(),
        message: message.to_owned(),
    }
}

/// A caller-side strategy assignment, as carried in a snapshot
/// document. Selection lives with the caller in this crate (MEC-5:
/// the boss hit strategy is a distinct *type*, chosen because the
/// actor is a boss); the snapshot records the assignment and its
/// stated reason so inspection can report what is active and what
/// selected it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrategyAssignment {
    /// Connection strategy name (`default-connection` or
    /// `projectile-connection`).
    pub connection: String,
    /// Range limit of the connection strategy, milli-units.
    pub connection_max_range_milli: i64,
    /// Hit strategy name (`default-hit` or `boss-hit`).
    pub hit: String,
    /// What selected this assignment, in the caller's words.
    pub selected_by: String,
}

/// One probe hit for the strategy branch evaluation: the context and
/// packet a caller would hand to `resolve_hit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeHit {
    pub context: HitContext,
    pub packet: HitPacket,
}

/// A machine snapshot: the complete runtime state as plain data,
/// plus the document-carried strategy assignment (caller data, not
/// machine state — it is excluded from [`Snapshot::state_hash`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub frame: u64,
    pub current: StateInstance,
    /// History stack, oldest interrupted state first.
    pub history: Vec<StateInstance>,
    /// Queued change requests, oldest first.
    pub queue: Vec<ChangeRequest>,
    pub trace: Vec<String>,
    pub strategies: Option<StrategyAssignment>,
}

impl Snapshot {
    /// Capture a live machine. The strategy assignment is caller
    /// data the machine does not hold, so it starts unset.
    #[must_use]
    pub fn from_machine(machine: &ActorMachine) -> Self {
        Self {
            frame: machine.frame(),
            current: machine.current().clone(),
            history: machine.history().to_vec(),
            queue: machine.pending_requests().into_iter().cloned().collect(),
            trace: machine.trace().to_vec(),
            strategies: None,
        }
    }

    /// Rebuild the machine this snapshot describes, over `registry`.
    ///
    /// # Errors
    ///
    /// Propagates the [`ActorMachine::from_parts`] refusals
    /// (unknown state, kind mismatch, bound violations).
    pub fn to_machine(&self, registry: Registry) -> Result<ActorMachine, InspectError> {
        Ok(ActorMachine::from_parts(
            registry,
            self.current.clone(),
            self.history.clone(),
            self.queue.clone(),
            self.frame,
            self.trace.clone(),
        )?)
    }

    /// The snapshot as a canonical JSON document value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut doc = vec![
            ("format".to_owned(), Value::Str(SNAPSHOT_FORMAT.to_owned())),
            ("frame".to_owned(), int_value(self.frame)),
            ("current".to_owned(), instance_value(&self.current)),
            (
                "history".to_owned(),
                Value::Array(self.history.iter().map(instance_value).collect()),
            ),
            (
                "queue".to_owned(),
                Value::Array(self.queue.iter().map(request_value).collect()),
            ),
            (
                "trace".to_owned(),
                Value::Array(self.trace.iter().map(|l| Value::Str(l.clone())).collect()),
            ),
        ];
        doc.push((
            "strategies".to_owned(),
            self.strategies
                .as_ref()
                .map_or(Value::Null, assignment_value),
        ));
        Value::Object(doc)
    }

    /// The snapshot as canonical JSON text (trailing newline not
    /// included; faces add presentation framing, never content).
    #[must_use]
    pub fn to_json(&self) -> String {
        json::write(&self.to_value())
    }

    /// The machine-state rendering the state hash covers: the
    /// snapshot document minus the caller-carried strategy
    /// assignment.
    fn state_value(&self) -> Value {
        let mut bare = self.clone();
        bare.strategies = None;
        bare.to_value()
    }

    /// FNV-1a 64-bit hash of the canonical machine-state rendering —
    /// the non-mutation digest the gates assert across queries.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        fnv1a(json::write(&self.state_value()).as_bytes())
    }

    /// Parse a snapshot document.
    ///
    /// # Errors
    ///
    /// Returns [`InspectError::BadDocument`] for non-JSON input or a
    /// wrong `format` id, and [`InspectError::BadField`] for a
    /// missing or mistyped field, naming the field.
    pub fn from_json(text: &str) -> Result<Self, InspectError> {
        let value = json::parse(text).map_err(|e| InspectError::BadDocument {
            message: e.to_string(),
        })?;
        Self::from_value(&value)
    }

    /// Build a snapshot from a parsed document value.
    ///
    /// # Errors
    ///
    /// As [`Snapshot::from_json`].
    pub fn from_value(value: &Value) -> Result<Self, InspectError> {
        let format = req_str(value, "format")?;
        if format != SNAPSHOT_FORMAT {
            return Err(InspectError::BadDocument {
                message: format!("expected format '{SNAPSHOT_FORMAT}', found '{format}'"),
            });
        }
        let strategies = match value.get("strategies") {
            None | Some(Value::Null) => None,
            Some(v) => Some(assignment_from_value(v)?),
        };
        Ok(Self {
            frame: req_u64(value, "frame")?,
            current: instance_from_value(req_field(value, "current")?, "current")?,
            history: {
                let arr = req_array(value, "history")?;
                arr.iter()
                    .map(|v| instance_from_value(v, "history"))
                    .collect::<Result<_, _>>()?
            },
            queue: {
                let arr = req_array(value, "queue")?;
                arr.iter()
                    .map(|v| request_from_value(v, "queue"))
                    .collect::<Result<_, _>>()?
            },
            trace: {
                let arr = req_array(value, "trace")?;
                arr.iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| bad_field("trace", "trace lines must be strings"))
                    })
                    .collect::<Result<_, _>>()?
            },
            strategies,
        })
    }
}

/// The state hash of a live machine (see [`Snapshot::state_hash`]).
#[must_use]
pub fn state_hash(machine: &ActorMachine) -> u64 {
    Snapshot::from_machine(machine).state_hash()
}

/// Render a document value as canonical JSON text.
#[must_use]
pub fn render(value: &Value) -> String {
    json::write(value)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn int_value(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn kind_value(kind: Option<StateKind>) -> Value {
    kind.map_or(Value::Null, |k| Value::Str(k.as_str().to_owned()))
}

fn kind_from_str(text: &str) -> Option<StateKind> {
    StateKind::ALL.into_iter().find(|k| k.as_str() == text)
}

fn instance_value(instance: &StateInstance) -> Value {
    Value::Object(vec![
        ("name".to_owned(), Value::Str(instance.name.clone())),
        ("kind".to_owned(), kind_value(instance.kind)),
        (
            "entered_frame".to_owned(),
            int_value(instance.entered_frame),
        ),
        (
            "frames_in_state".to_owned(),
            int_value(instance.frames_in_state),
        ),
    ])
}

fn mode_str(mode: TransitionMode) -> &'static str {
    match mode {
        TransitionMode::Replace => "replace",
        TransitionMode::Push => "push",
        TransitionMode::Pop => "pop",
        TransitionMode::EnterDirector => "enter_director",
        TransitionMode::ExitDirector => "exit_director",
    }
}

fn mode_from_str(text: &str) -> Option<TransitionMode> {
    match text {
        "replace" => Some(TransitionMode::Replace),
        "push" => Some(TransitionMode::Push),
        "pop" => Some(TransitionMode::Pop),
        "enter_director" => Some(TransitionMode::EnterDirector),
        "exit_director" => Some(TransitionMode::ExitDirector),
        _ => None,
    }
}

fn request_value(request: &ChangeRequest) -> Value {
    Value::Object(vec![
        ("target".to_owned(), Value::Str(request.target.clone())),
        (
            "mode".to_owned(),
            Value::Str(mode_str(request.mode).to_owned()),
        ),
        ("reason".to_owned(), Value::Str(request.reason.clone())),
    ])
}

fn assignment_value(assignment: &StrategyAssignment) -> Value {
    Value::Object(vec![
        (
            "connection".to_owned(),
            Value::Object(vec![
                ("name".to_owned(), Value::Str(assignment.connection.clone())),
                (
                    "max_range_milli".to_owned(),
                    Value::Int(assignment.connection_max_range_milli),
                ),
            ]),
        ),
        (
            "hit".to_owned(),
            Value::Object(vec![(
                "name".to_owned(),
                Value::Str(assignment.hit.clone()),
            )]),
        ),
        (
            "selected_by".to_owned(),
            Value::Str(assignment.selected_by.clone()),
        ),
    ])
}

fn req_field<'v>(value: &'v Value, field: &str) -> Result<&'v Value, InspectError> {
    value
        .get(field)
        .ok_or_else(|| bad_field(field, "field is required"))
}

fn req_str(value: &Value, field: &str) -> Result<String, InspectError> {
    req_field(value, field)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| bad_field(field, "must be a string"))
}

fn req_u64(value: &Value, field: &str) -> Result<u64, InspectError> {
    let n = req_field(value, field)?
        .as_int()
        .ok_or_else(|| bad_field(field, "must be an integer"))?;
    u64::try_from(n).map_err(|_| bad_field(field, "must be a non-negative integer"))
}

fn req_array<'v>(value: &'v Value, field: &str) -> Result<&'v [Value], InspectError> {
    req_field(value, field)?
        .as_array()
        .ok_or_else(|| bad_field(field, "must be an array"))
}

fn instance_from_value(value: &Value, field: &str) -> Result<StateInstance, InspectError> {
    let name = req_str(value, "name")
        .map_err(|_| bad_field(field, "state instance needs a string 'name'"))?;
    let kind = match value.get("kind") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let text = v
                .as_str()
                .ok_or_else(|| bad_field(field, "'kind' must be a string or null"))?;
            Some(
                kind_from_str(text)
                    .ok_or_else(|| bad_field(field, &format!("unknown state kind '{text}'")))?,
            )
        }
    };
    Ok(StateInstance {
        name,
        kind,
        entered_frame: req_u64(value, "entered_frame")
            .map_err(|_| bad_field(field, "state instance needs integer 'entered_frame'"))?,
        frames_in_state: req_u64(value, "frames_in_state")
            .map_err(|_| bad_field(field, "state instance needs integer 'frames_in_state'"))?,
    })
}

/// Parse one change-request document (`{target, mode, reason}`).
///
/// # Errors
///
/// Returns [`InspectError::BadField`] naming the offending field.
pub fn request_from_value(value: &Value, field: &str) -> Result<ChangeRequest, InspectError> {
    let target = req_str(value, "target")
        .map_err(|_| bad_field(field, "request needs a string 'target'"))?;
    let mode_text =
        req_str(value, "mode").map_err(|_| bad_field(field, "request needs a string 'mode'"))?;
    let mode = mode_from_str(&mode_text)
        .ok_or_else(|| bad_field(field, &format!("unknown transition mode '{mode_text}'")))?;
    let reason = req_str(value, "reason")
        .map_err(|_| bad_field(field, "request needs a string 'reason'"))?;
    Ok(ChangeRequest {
        target,
        mode,
        reason,
    })
}

fn assignment_from_value(value: &Value) -> Result<StrategyAssignment, InspectError> {
    let connection = req_field(value, "connection")
        .map_err(|_| bad_field("strategies", "assignment needs a 'connection' object"))?;
    let hit = req_field(value, "hit")
        .map_err(|_| bad_field("strategies", "assignment needs a 'hit' object"))?;
    Ok(StrategyAssignment {
        connection: req_str(connection, "name")
            .map_err(|_| bad_field("strategies.connection", "needs a string 'name'"))?,
        connection_max_range_milli: req_field(connection, "max_range_milli").and_then(|v| {
            v.as_int().ok_or_else(|| {
                bad_field(
                    "strategies.connection",
                    "'max_range_milli' must be an integer",
                )
            })
        })?,
        hit: req_str(hit, "name")
            .map_err(|_| bad_field("strategies.hit", "needs a string 'name'"))?,
        selected_by: req_str(value, "selected_by")
            .map_err(|_| bad_field("strategies", "assignment needs a string 'selected_by'"))?,
    })
}

/// Parse a probe-hit document (`{context: {...}, packet: {...}}`).
///
/// # Errors
///
/// Returns [`InspectError::BadField`] naming the offending field.
pub fn probe_from_value(value: &Value) -> Result<ProbeHit, InspectError> {
    let context = req_field(value, "context")?;
    let packet = req_field(value, "packet")?;
    let get_int = |v: &Value, f: &str| -> Result<i64, InspectError> {
        req_field(v, f)?
            .as_int()
            .ok_or_else(|| bad_field("probe", &format!("'{f}' must be an integer")))
    };
    let get_bool = |v: &Value, f: &str| -> Result<bool, InspectError> {
        req_field(v, f)?
            .as_bool()
            .ok_or_else(|| bad_field("probe", &format!("'{f}' must be a boolean")))
    };
    let get_u64 = |v: &Value, f: &str| -> Result<u64, InspectError> {
        let n = get_int(v, f)?;
        u64::try_from(n).map_err(|_| bad_field("probe", &format!("'{f}' must be non-negative")))
    };
    Ok(ProbeHit {
        context: HitContext {
            range_milli: get_int(context, "range_milli")?,
            facing_milli: get_int(context, "facing_milli")?,
            target_guarding: get_bool(context, "target_guarding")?,
            target_airborne: get_bool(context, "target_airborne")?,
        },
        packet: HitPacket {
            hp_damage: get_int(packet, "hp_damage")?,
            poise_damage: get_int(packet, "poise_damage")?,
            knockdown: get_bool(packet, "knockdown")?,
            stun_frames: get_u64(packet, "stun_frames")?,
        },
    })
}

// ---------------------------------------------------------------------
// Guard evaluation
// ---------------------------------------------------------------------

/// One named precondition, evaluated with its observed input value.
struct Guard {
    name: &'static str,
    phase: &'static str,
    passed: bool,
    observed: Value,
    requirement: String,
}

fn guard_value(guard: &Guard) -> Value {
    Value::Object(vec![
        ("name".to_owned(), Value::Str(guard.name.to_owned())),
        ("phase".to_owned(), Value::Str(guard.phase.to_owned())),
        ("passed".to_owned(), Value::Bool(guard.passed)),
        ("observed".to_owned(), guard.observed.clone()),
        (
            "requirement".to_owned(),
            Value::Str(guard.requirement.clone()),
        ),
    ])
}

/// The full evaluation of one request against a machine: every
/// guard in machine-check order, the verdict, the first failing
/// guard, and — when the request applies — the transition it makes.
struct Evaluation {
    verdict_applies: bool,
    blocked_by: Option<&'static str>,
    guards: Vec<Guard>,
    effect: Option<Value>,
}

fn request_guards(machine: &ActorMachine, request: &ChangeRequest) -> Vec<Guard> {
    let mut guards: Vec<Guard> = Vec::new();
    if matches!(request.mode, TransitionMode::Replace | TransitionMode::Push) {
        guards.push(Guard {
            name: "target-registered",
            phase: "request",
            passed: machine.state_facts(&request.target).is_some(),
            observed: Value::Str(request.target.clone()),
            requirement: "target is a registered state".to_owned(),
        });
    }
    guards.push(Guard {
        name: "queue-capacity",
        phase: "request",
        passed: machine.pending_requests().len() < MAX_QUEUE,
        observed: Value::Int(i64::try_from(machine.pending_requests().len()).unwrap_or(i64::MAX)),
        requirement: format!("pending requests < {MAX_QUEUE}"),
    });
    guards
}

fn apply_guards(machine: &ActorMachine, request: &ChangeRequest) -> Vec<Guard> {
    let current = machine.current();
    let depth = machine.history().len();
    let depth_i = i64::try_from(depth).unwrap_or(i64::MAX);
    match request.mode {
        TransitionMode::Replace => Vec::new(),
        TransitionMode::Push | TransitionMode::EnterDirector => vec![Guard {
            name: "history-capacity",
            phase: "apply",
            passed: depth < MAX_HISTORY,
            observed: Value::Int(depth_i),
            requirement: format!("history depth < {MAX_HISTORY}"),
        }],
        TransitionMode::Pop => vec![Guard {
            name: "history-nonempty",
            phase: "apply",
            passed: depth >= 1,
            observed: Value::Int(depth_i),
            requirement: "history depth >= 1".to_owned(),
        }],
        TransitionMode::ExitDirector => vec![
            Guard {
                name: "current-is-director",
                phase: "apply",
                passed: current.name == DIRECTOR_STATE,
                observed: Value::Str(current.name.clone()),
                requirement: format!("current state is '{DIRECTOR_STATE}'"),
            },
            Guard {
                name: "history-nonempty",
                phase: "apply",
                passed: depth >= 1,
                observed: Value::Int(depth_i),
                requirement: "history depth >= 1".to_owned(),
            },
        ],
    }
}

fn effect_value(machine: &ActorMachine, request: &ChangeRequest) -> Value {
    let current = machine.current();
    let depth_i = i64::try_from(machine.history().len()).unwrap_or(i64::MAX);
    let (to, depth_after, extra) = match request.mode {
        TransitionMode::Replace => (request.target.clone(), depth_i, None),
        TransitionMode::Push => (request.target.clone(), depth_i + 1, None),
        TransitionMode::EnterDirector => (
            DIRECTOR_STATE.to_owned(),
            depth_i + 1,
            Some(("preserves", current.name.clone())),
        ),
        TransitionMode::Pop | TransitionMode::ExitDirector => {
            let restored = machine
                .history()
                .last()
                .map_or_else(String::new, |i| i.name.clone());
            (restored.clone(), depth_i - 1, Some(("restores", restored)))
        }
    };
    let mut fields = vec![
        (
            "transition".to_owned(),
            Value::Str(mode_str(request.mode).to_owned()),
        ),
        ("from".to_owned(), Value::Str(current.name.clone())),
        ("to".to_owned(), Value::Str(to)),
        ("history_depth_after".to_owned(), Value::Int(depth_after)),
    ];
    if let Some((key, val)) = extra {
        fields.push((key.to_owned(), Value::Str(val)));
    }
    Value::Object(fields)
}

fn evaluate(machine: &ActorMachine, request: &ChangeRequest) -> Evaluation {
    let mut guards = request_guards(machine, request);
    guards.extend(apply_guards(machine, request));
    let blocked_by = guards.iter().find(|g| !g.passed).map(|g| g.name);
    let verdict_applies = blocked_by.is_none();
    let effect = if verdict_applies {
        Some(effect_value(machine, request))
    } else {
        None
    };
    Evaluation {
        verdict_applies,
        blocked_by,
        guards,
        effect,
    }
}

fn evaluation_value(evaluation: &Evaluation) -> Value {
    Value::Object(vec![
        (
            "verdict".to_owned(),
            Value::Str(
                if evaluation.verdict_applies {
                    "applies"
                } else {
                    "blocked"
                }
                .to_owned(),
            ),
        ),
        (
            "blocked_by".to_owned(),
            evaluation
                .blocked_by
                .map_or(Value::Null, |n| Value::Str(n.to_owned())),
        ),
        (
            "guards".to_owned(),
            Value::Array(evaluation.guards.iter().map(guard_value).collect()),
        ),
        (
            "effect".to_owned(),
            evaluation.effect.clone().unwrap_or(Value::Null),
        ),
    ])
}

// ---------------------------------------------------------------------
// Query documents
// ---------------------------------------------------------------------

fn expiry_value(machine: &ActorMachine, instance: &StateInstance) -> Value {
    let Some(facts) = machine.state_facts(&instance.name) else {
        return Value::Null;
    };
    let Some(duration) = facts.duration_frames else {
        return Value::Null;
    };
    let elapsed = instance.frames_in_state;
    Value::Object(vec![
        ("duration_frames".to_owned(), int_value(duration)),
        ("frames_in_state".to_owned(), int_value(elapsed)),
        (
            "frames_remaining".to_owned(),
            int_value(duration.saturating_sub(elapsed)),
        ),
        (
            "expiry_target".to_owned(),
            facts.expiry_target.map_or(Value::Null, Value::Str),
        ),
        (
            "guard".to_owned(),
            Value::Object(vec![
                ("name".to_owned(), Value::Str("duration-elapsed".to_owned())),
                ("phase".to_owned(), Value::Str("tick".to_owned())),
                ("passed".to_owned(), Value::Bool(elapsed >= duration)),
                ("observed".to_owned(), int_value(elapsed)),
                (
                    "requirement".to_owned(),
                    Value::Str(format!("frames_in_state >= {duration}")),
                ),
            ]),
        ),
    ])
}

/// Query: the snapshot document, with its state hash.
#[must_use]
pub fn snapshot_doc(machine: &ActorMachine) -> Value {
    let snapshot = Snapshot::from_machine(machine);
    let mut doc = snapshot.to_value();
    if let Value::Object(entries) = &mut doc {
        entries.push((
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", snapshot.state_hash())),
        ));
    }
    doc
}

/// Query: the current state, with its expiry evaluation.
#[must_use]
pub fn current_doc(machine: &ActorMachine) -> Value {
    let current = machine.current();
    Value::Object(vec![
        ("format".to_owned(), Value::Str(CURRENT_FORMAT.to_owned())),
        ("frame".to_owned(), int_value(machine.frame())),
        ("state".to_owned(), instance_value(current)),
        ("expiry".to_owned(), expiry_value(machine, current)),
        (
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", state_hash(machine))),
        ),
    ])
}

/// Query: the history stack, oldest interrupted state first.
#[must_use]
pub fn history_doc(machine: &ActorMachine) -> Value {
    Value::Object(vec![
        ("format".to_owned(), Value::Str(HISTORY_FORMAT.to_owned())),
        ("frame".to_owned(), int_value(machine.frame())),
        (
            "depth".to_owned(),
            Value::Int(i64::try_from(machine.history().len()).unwrap_or(i64::MAX)),
        ),
        (
            "stack".to_owned(),
            Value::Array(machine.history().iter().map(instance_value).collect()),
        ),
        (
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", state_hash(machine))),
        ),
    ])
}

/// Query: the pending change requests, each with its guard
/// evaluation verdict — the stuck-request diagnosis surface.
#[must_use]
pub fn pending_doc(machine: &ActorMachine) -> Value {
    let entries: Vec<Value> = machine
        .pending_requests()
        .iter()
        .enumerate()
        .map(|(index, request)| {
            let evaluation = evaluate(machine, request);
            Value::Object(vec![
                (
                    "index".to_owned(),
                    Value::Int(i64::try_from(index).unwrap_or(i64::MAX)),
                ),
                ("request".to_owned(), request_value(request)),
                (
                    "verdict".to_owned(),
                    Value::Str(
                        if evaluation.verdict_applies {
                            "applies"
                        } else {
                            "blocked"
                        }
                        .to_owned(),
                    ),
                ),
                (
                    "blocked_by".to_owned(),
                    evaluation
                        .blocked_by
                        .map_or(Value::Null, |n| Value::Str(n.to_owned())),
                ),
            ])
        })
        .collect();
    Value::Object(vec![
        ("format".to_owned(), Value::Str(PENDING_FORMAT.to_owned())),
        ("frame".to_owned(), int_value(machine.frame())),
        (
            "count".to_owned(),
            Value::Int(i64::try_from(entries.len()).unwrap_or(i64::MAX)),
        ),
        ("pending".to_owned(), Value::Array(entries)),
        (
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", state_hash(machine))),
        ),
    ])
}

/// Query: the full guard evaluation of one named request — which
/// transitions were candidates, which guard failed on which value.
#[must_use]
pub fn evaluate_doc(machine: &ActorMachine, request: &ChangeRequest) -> Value {
    let evaluation = evaluate(machine, request);
    let mut doc = vec![
        (
            "format".to_owned(),
            Value::Str(EVALUATION_FORMAT.to_owned()),
        ),
        ("request".to_owned(), request_value(request)),
    ];
    if let Value::Object(fields) = evaluation_value(&evaluation) {
        doc.extend(fields);
    }
    doc.push((
        "state_hash".to_owned(),
        Value::Str(format!("{:016x}", state_hash(machine))),
    ));
    Value::Object(doc)
}

/// Query: dry-run one hypothetical request. The request is queued
/// on a fork of the machine and one tick is evaluated there; the
/// inspected machine is never touched. The outcome reports the
/// predicted post-tick state hash — a real commit of the same
/// request (queue + one tick) on an identical machine produces
/// exactly that hash.
///
/// # Errors
///
/// Never errors for a blocked request (that is a verdict, not a
/// refusal); errors only if the fork itself cannot be built, which
/// the machine's invariants make unreachable in practice.
pub fn dry_run_doc(machine: &ActorMachine, request: &ChangeRequest) -> Result<Value, InspectError> {
    let evaluation = evaluate(machine, request);
    let source_hash = state_hash(machine);
    let mut fork = machine.fork();
    let trace_before = fork.trace().len();

    let mut applied = false;
    let mut tick_error: Option<String> = None;
    if evaluation.verdict_applies {
        fork.request(request.clone())?;
        match fork.tick() {
            Ok(()) => applied = true,
            Err(e) => tick_error = Some(e.to_string()),
        }
    }
    let new_lines: Vec<Value> = fork.trace()[trace_before.min(fork.trace().len())..]
        .iter()
        .map(|l| Value::Str(l.clone()))
        .collect();
    let outcome = Value::Object(vec![
        ("applied".to_owned(), Value::Bool(applied)),
        (
            "tick_error".to_owned(),
            tick_error.map_or(Value::Null, Value::Str),
        ),
        (
            "state_hash_after".to_owned(),
            Value::Str(format!("{:016x}", state_hash(&fork))),
        ),
        ("current_after".to_owned(), instance_value(fork.current())),
        (
            "history_depth_after".to_owned(),
            Value::Int(i64::try_from(fork.history().len()).unwrap_or(i64::MAX)),
        ),
        ("new_trace_lines".to_owned(), Value::Array(new_lines)),
    ]);
    let mut doc = vec![
        ("format".to_owned(), Value::Str(DRY_RUN_FORMAT.to_owned())),
        ("request".to_owned(), request_value(request)),
    ];
    if let Value::Object(fields) = evaluation_value(&evaluation) {
        doc.push(("evaluation".to_owned(), Value::Object(fields)));
    }
    doc.push(("outcome".to_owned(), outcome));
    doc.push((
        "source_state_hash".to_owned(),
        Value::Str(format!("{source_hash:016x}")),
    ));
    Ok(Value::Object(doc))
}

/// Query: the recorded trace, with both hashes.
#[must_use]
pub fn trace_doc(machine: &ActorMachine) -> Value {
    Value::Object(vec![
        ("format".to_owned(), Value::Str(TRACE_FORMAT.to_owned())),
        ("source".to_owned(), Value::Str("machine".to_owned())),
        ("frame".to_owned(), int_value(machine.frame())),
        (
            "lines".to_owned(),
            Value::Array(
                machine
                    .trace()
                    .iter()
                    .map(|l| Value::Str(l.clone()))
                    .collect(),
            ),
        ),
        (
            "trace_hash".to_owned(),
            Value::Str(format!("{:016x}", machine.trace_hash())),
        ),
        (
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", state_hash(machine))),
        ),
    ])
}

// ---------------------------------------------------------------------
// Strategy branch evaluation
// ---------------------------------------------------------------------

fn outcome_str(outcome: crate::strategy::ConnectionOutcome) -> &'static str {
    use crate::strategy::ConnectionOutcome;
    match outcome {
        ConnectionOutcome::Connected => "connected",
        ConnectionOutcome::OutOfRange => "out_of_range",
        ConnectionOutcome::OffFacing => "off_facing",
    }
}

fn resolution_value(resolution: &crate::strategy::HitResolution) -> Value {
    Value::Object(vec![
        ("hp_damage".to_owned(), Value::Int(resolution.hp_damage)),
        (
            "poise_damage".to_owned(),
            Value::Int(resolution.poise_damage),
        ),
        ("knockdown".to_owned(), Value::Bool(resolution.knockdown)),
        ("stun_frames".to_owned(), int_value(resolution.stun_frames)),
        ("guarded".to_owned(), Value::Bool(resolution.guarded)),
    ])
}

fn resolve_with(
    hit_name: &str,
    ctx: &HitContext,
    packet: &HitPacket,
) -> crate::strategy::HitResolution {
    if hit_name == BossHitStrategy.name() {
        BossHitStrategy.resolve(ctx, packet)
    } else {
        DefaultHitStrategy.resolve(ctx, packet)
    }
}

/// The connection half of a strategy evaluation: the assigned
/// connection strategy's name, its outcome on the probe, and its
/// guards with observed values.
struct ConnectionEval {
    name: &'static str,
    outcome: crate::strategy::ConnectionOutcome,
    guards: Vec<Guard>,
}

fn connection_eval(
    assignment: &StrategyAssignment,
    probe: Option<&ProbeHit>,
) -> Result<ConnectionEval, InspectError> {
    let max_range = assignment.connection_max_range_milli;
    let range_guard = |p: &ProbeHit| Guard {
        name: "range-within",
        phase: "connect",
        passed: p.context.range_milli <= max_range,
        observed: Value::Int(p.context.range_milli),
        requirement: format!("range_milli <= {max_range}"),
    };
    match assignment.connection.as_str() {
        "default-connection" => {
            let strategy = DefaultConnectionStrategy {
                max_range_milli: max_range,
            };
            Ok(ConnectionEval {
                name: "default-connection",
                outcome: probe.map_or(crate::strategy::ConnectionOutcome::Connected, |p| {
                    strategy.evaluate(&p.context)
                }),
                guards: probe.map_or_else(Vec::new, |p| {
                    vec![
                        range_guard(p),
                        Guard {
                            name: "facing-nonnegative",
                            phase: "connect",
                            passed: p.context.facing_milli >= 0,
                            observed: Value::Int(p.context.facing_milli),
                            requirement: "facing_milli >= 0".to_owned(),
                        },
                    ]
                }),
            })
        }
        "projectile-connection" => {
            let strategy = ProjectileConnectionStrategy {
                max_range_milli: max_range,
            };
            Ok(ConnectionEval {
                name: "projectile-connection",
                outcome: probe.map_or(crate::strategy::ConnectionOutcome::Connected, |p| {
                    strategy.evaluate(&p.context)
                }),
                guards: probe.map_or_else(Vec::new, |p| vec![range_guard(p)]),
            })
        }
        other => Err(InspectError::UnknownStrategy {
            name: other.to_owned(),
        }),
    }
}

fn probe_value(
    assignment: &StrategyAssignment,
    connection: &ConnectionEval,
    probe: &ProbeHit,
) -> Value {
    let connected = connection.outcome.connected();
    let resolution = if connected {
        resolution_value(&resolve_with(
            &assignment.hit,
            &probe.context,
            &probe.packet,
        ))
    } else {
        Value::Null
    };
    let other_hit = if assignment.hit == BossHitStrategy.name() {
        DefaultHitStrategy.name()
    } else {
        BossHitStrategy.name()
    };
    let counterfactual = if connected {
        Value::Object(vec![
            ("hit_strategy".to_owned(), Value::Str(other_hit.to_owned())),
            (
                "resolution".to_owned(),
                resolution_value(&resolve_with(other_hit, &probe.context, &probe.packet)),
            ),
        ])
    } else {
        Value::Null
    };
    Value::Object(vec![
        (
            "context".to_owned(),
            Value::Object(vec![
                (
                    "range_milli".to_owned(),
                    Value::Int(probe.context.range_milli),
                ),
                (
                    "facing_milli".to_owned(),
                    Value::Int(probe.context.facing_milli),
                ),
                (
                    "target_guarding".to_owned(),
                    Value::Bool(probe.context.target_guarding),
                ),
                (
                    "target_airborne".to_owned(),
                    Value::Bool(probe.context.target_airborne),
                ),
            ]),
        ),
        (
            "packet".to_owned(),
            Value::Object(vec![
                ("hp_damage".to_owned(), Value::Int(probe.packet.hp_damage)),
                (
                    "poise_damage".to_owned(),
                    Value::Int(probe.packet.poise_damage),
                ),
                ("knockdown".to_owned(), Value::Bool(probe.packet.knockdown)),
                (
                    "stun_frames".to_owned(),
                    int_value(probe.packet.stun_frames),
                ),
            ]),
        ),
        (
            "connection".to_owned(),
            Value::Object(vec![
                (
                    "strategy".to_owned(),
                    Value::Str(connection.name.to_owned()),
                ),
                (
                    "outcome".to_owned(),
                    Value::Str(outcome_str(connection.outcome).to_owned()),
                ),
                (
                    "guards".to_owned(),
                    Value::Array(connection.guards.iter().map(guard_value).collect()),
                ),
            ]),
        ),
        ("resolution".to_owned(), resolution),
        ("counterfactual".to_owned(), counterfactual),
    ])
}

/// Query: the strategy selection state — the assignment the
/// snapshot carries (which strategies are active and what selected
/// them) — plus, when a probe hit is supplied, the branch
/// evaluation: the connection guards with their observed values,
/// the assigned hit strategy's resolution, and the counterfactual
/// resolution under the other hit strategy (the branch point made
/// visible).
///
/// # Errors
///
/// Returns [`InspectError::UnknownStrategy`] when the assignment
/// names a strategy this crate does not have, and
/// [`InspectError::BadField`] when a probe is supplied without an
/// assignment to evaluate it under.
pub fn strategy_doc(
    snapshot: &Snapshot,
    machine: &ActorMachine,
    probe: Option<&ProbeHit>,
) -> Result<Value, InspectError> {
    let mut doc = vec![
        ("format".to_owned(), Value::Str(STRATEGY_FORMAT.to_owned())),
        (
            "assignment".to_owned(),
            snapshot
                .strategies
                .as_ref()
                .map_or(Value::Null, assignment_value),
        ),
        (
            "current_state".to_owned(),
            instance_value(machine.current()),
        ),
    ];
    let Some(assignment) = &snapshot.strategies else {
        if probe.is_some() {
            return Err(bad_field(
                "probe",
                "a probe hit needs a strategy assignment in the snapshot",
            ));
        }
        doc.push(("probe".to_owned(), Value::Null));
        doc.push((
            "state_hash".to_owned(),
            Value::Str(format!("{:016x}", state_hash(machine))),
        ));
        return Ok(Value::Object(doc));
    };
    if assignment.hit != DefaultHitStrategy.name() && assignment.hit != BossHitStrategy.name() {
        return Err(InspectError::UnknownStrategy {
            name: assignment.hit.clone(),
        });
    }
    let connection = connection_eval(assignment, probe)?;
    let probe_doc = probe.map_or(Value::Null, |p| probe_value(assignment, &connection, p));
    doc.push(("probe".to_owned(), probe_doc));
    doc.push((
        "state_hash".to_owned(),
        Value::Str(format!("{:016x}", state_hash(machine))),
    ));
    Ok(Value::Object(doc))
}

// ---------------------------------------------------------------------
// Trace-file support (the actor-inspect CLI's second input kind)
// ---------------------------------------------------------------------

/// The final state a recorded trace ends in, and the frame of its
/// last line — derived by replaying the transition lines. `None`
/// when the trace carries no transition line.
#[must_use]
pub fn trace_final_state(lines: &[String]) -> Option<(String, u64)> {
    let mut current: Option<String> = None;
    let mut last_frame = 0_u64;
    for line in lines {
        let Some(rest) = line.strip_prefix("f=") else {
            continue;
        };
        let Some((frame_text, event)) = rest.split_once(' ') else {
            continue;
        };
        if let Ok(frame) = frame_text.parse::<u64>() {
            last_frame = frame;
        }
        if let Some(name) = event.strip_prefix("enter ") {
            current = Some(name.trim_end_matches(" (initial)").to_owned());
        } else if let Some(name) = event.strip_prefix("director enter") {
            let _ = name;
            current = Some(DIRECTOR_STATE.to_owned());
        } else {
            for prefix in ["replace ", "push ", "pop ", "expire "] {
                if let Some(tail) = event.strip_prefix(prefix) {
                    if let Some((_, to)) = tail.split_once(" -> ") {
                        let name = to
                            .split_once(" (")
                            .map_or(to, |(head, _)| head)
                            .trim()
                            .to_owned();
                        current = Some(name);
                    }
                }
            }
        }
    }
    current.map(|name| (name, last_frame))
}

/// A trace document over raw trace lines (a `trace_dump` output
/// file): the lines, the recomputed FNV-1a hash, and whether a
/// recorded `trace-hash` line agrees.
#[must_use]
pub fn trace_file_doc(lines: &[String], recorded_hash: Option<u64>) -> Value {
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    let recomputed = fnv1a(text.as_bytes());
    Value::Object(vec![
        ("format".to_owned(), Value::Str(TRACE_FORMAT.to_owned())),
        ("source".to_owned(), Value::Str("trace".to_owned())),
        (
            "lines".to_owned(),
            Value::Array(lines.iter().map(|l| Value::Str(l.clone())).collect()),
        ),
        (
            "trace_hash".to_owned(),
            Value::Str(format!("{recomputed:016x}")),
        ),
        (
            "recorded_hash".to_owned(),
            recorded_hash.map_or(Value::Null, |h| Value::Str(format!("{h:016x}"))),
        ),
        (
            "hash_matches".to_owned(),
            recorded_hash.map_or(Value::Null, |h| Value::Bool(h == recomputed)),
        ),
    ])
}

/// A current-state document over raw trace lines: the final state
/// name and the last event's frame. Frame bookkeeping inside the
/// state is not carried by a trace, so those fields are null —
/// the document says so by shape (`"source": "trace"`).
#[must_use]
pub fn trace_current_doc(lines: &[String]) -> Value {
    let (name, frame) = trace_final_state(lines).unwrap_or_default();
    Value::Object(vec![
        ("format".to_owned(), Value::Str(CURRENT_FORMAT.to_owned())),
        ("source".to_owned(), Value::Str("trace".to_owned())),
        ("frame".to_owned(), int_value(frame)),
        (
            "state".to_owned(),
            Value::Object(vec![
                ("name".to_owned(), Value::Str(name)),
                ("kind".to_owned(), Value::Null),
                ("entered_frame".to_owned(), Value::Null),
                ("frames_in_state".to_owned(), Value::Null),
            ]),
        ),
        ("expiry".to_owned(), Value::Null),
    ])
}

/// Parse one change-request document from JSON text.
///
/// # Errors
///
/// Returns [`InspectError::BadDocument`] for non-JSON input and
/// [`InspectError::BadField`] for a malformed request.
pub fn request_from_json(text: &str) -> Result<ChangeRequest, InspectError> {
    let value = json::parse(text).map_err(|e| InspectError::BadDocument {
        message: e.to_string(),
    })?;
    request_from_value(&value, "request")
}

/// Parse a probe-hit document from JSON text.
///
/// # Errors
///
/// Returns [`InspectError::BadDocument`] for non-JSON input and
/// [`InspectError::BadField`] for a malformed probe.
pub fn probe_from_json(text: &str) -> Result<ProbeHit, InspectError> {
    let value = json::parse(text).map_err(|e| InspectError::BadDocument {
        message: e.to_string(),
    })?;
    probe_from_value(&value)
}
