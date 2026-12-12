//! torogao-behaviour — behaviour trees, hierarchical state
//! machines, and Harel statecharts over a typed scoped blackboard.
//!
//! A clean-room adaptation of the LimboAI (behaviour trees + HSM)
//! and godot-statecharts designs, re-implemented in Rust from a
//! studied mechanism spec (see the adaptation record's DESIGN.md).
//! The studied projects are MIT-licensed; see NOTICE.
//!
//! Properties, by construction:
//! - **Data-driven**: trees, plans, machines, and charts are text
//!   data (`blackboard-plan/1`, `behaviour-tree/1`, `hsm/1`,
//!   `statechart/1`) with canonical serialisation — parse ∘
//!   serialise is byte-stable, and machine state saves/restores
//!   byte-stably.
//! - **Deterministic**: integer tick time, no wall clock, no
//!   threads, a runtime-owned seeded PRNG, and fixed evaluation
//!   order everywhere. Same data + same host script + same inputs
//!   ⇒ same trace, byte for byte.
//! - **Bounded**: every limit is named in
//!   [`runtime::limits`]; exceeding one is a named refusal
//!   ([`error::Error`] / [`error::LoadError`]), never a panic or
//!   silent truncation.
//! - **Dual surface**: the same data files are hand-authorable
//!   text, and the API below drives everything from code.
//! - **std only**: no runtime dependencies.
//!
//! Leaf behaviour is host code registered by name through
//! [`runtime::Host`]; estate leaf tasks register the same way.

pub mod blackboard;
pub mod bt;
pub mod chart;
pub mod error;
pub mod expr;
pub mod format;
pub mod hsm;
pub mod runtime;
pub mod value;

pub use blackboard::{Blackboard, Plan, PlanSet, PlanVar};
pub use bt::{BtInstance, Status, Tree, TreeSet};
pub use chart::{Chart, ChartDef, ChartRt};
pub use error::{Error, LoadError};
pub use expr::Expr;
pub use hsm::{Hsm, HsmDef, HsmRt};
pub use runtime::{Host, NullHost, Trace};
pub use value::{TypeTag, Value};
