//! actor-machine — B2 of the Pure Onyx audit commissions (2026-12-04):
//! the shared-core actor state machine PATTERNS MEC-6 assumed, plus the
//! MEC-5 strategy traits.
//!
//! The machine mirrors the measured Pure Onyx shape (the
//! `ActorStateMachine`, `ActorState`, `StateHistoryStack` and
//! `StateChangeRequest` types, PACK-pure-onyx §3.4): one current state,
//! a history stack of interrupted states, and state-change *requests*
//! that are queued, inspectable, and applied only by the deterministic
//! tick. States are named code units ([`StateUnit`]); the 13 built-in
//! `state-templates/1` templates are imported from the tranche-1
//! `combat-data` crate's data — the format is reused, not forked.
//!
//! FLOAT POLICY (house style, as tranche-1): no floating-point values
//! anywhere in the deterministic core. Frames are integer counts;
//! continuous quantities are integer milli-units.
//!
//! FORMAT GAP (named, not papered over): `state-templates/1` carries
//! id + kind + integer params only — no expiry target, no transition
//! rules, no interruptibility, and no director-slaved kind. The machine
//! therefore derives each template state's lifetime from its existing
//! duration-like parameter (see [`machine::TemplateUnit`]) and supplies
//! expiry targets and the director-slaved state at the registry layer.
//! The exact format extension that would move this into data is named
//! in the lane record (B2-RECORD §"Format extension").

#![forbid(unsafe_code)]

pub mod inspect;
pub mod machine;
pub mod strategy;

pub use inspect::{
    current_doc, dry_run_doc, evaluate_doc, history_doc, pending_doc, probe_from_json,
    probe_from_value, render, request_from_json, request_from_value, snapshot_doc, state_hash,
    strategy_doc, trace_current_doc, trace_doc, trace_file_doc, InspectError, ProbeHit, Snapshot,
    StrategyAssignment,
};
pub use machine::{
    builtin_registry, demo_scenario, ActorMachine, ChangeRequest, DirectorUnit, MachineError,
    Registry, StateFacts, StateInstance, StateUnit, TemplateUnit, TransitionMode, DIRECTOR_STATE,
    MAX_HISTORY, MAX_QUEUE,
};
pub use strategy::{
    resolve_hit, BossHitStrategy, ConnectionOutcome, ConnectionStrategy, DefaultConnectionStrategy,
    DefaultHitStrategy, HitContext, HitPacket, HitResolution, HitStrategy,
    ProjectileConnectionStrategy,
};
