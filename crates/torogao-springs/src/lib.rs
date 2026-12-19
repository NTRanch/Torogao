//! torogao-springs — spring/softbody **runtime evaluation** and
//! **aux-chain authoring** (animation gap G-6, layer 7).
//!
//! What this crate is:
//! - The scene-runtime evaluator for the estate's softbody
//!   payload (`ai.qompass.torogao.softbody` v1), the artefact the
//!   gate-5b derivers emit (Lux pattern; fleet-buildout springs
//!   records). Payload *derivation* lives with the derivers and
//!   is NOT re-implemented here — this crate consumes payloads.
//!   The evaluator's input surface is v2: alongside anchor
//!   positions, `SpringWorld::step_with_orientations` takes
//!   each anchor's current orientation (unit quaternion,
//!   glTF order) and evaluates chain rest directions in the
//!   anchor's rotated frame, so root-joint rotation drives
//!   chains. The payload document is unchanged (still v1).
//! - The parametric builder's aux-chain authoring surface:
//!   hair / skirt / breast chains authored against a skeleton's
//!   joint names, emitting both the skeleton additions and the
//!   payload region that binds them.
//!
//! Determinism law (estate D-1397): evaluation is fixed-step,
//! integer-frame integration at a declared rate. No wall clock,
//! no randomness, no hash-map iteration order anywhere in the
//! step path (all collections are `Vec` / `BTreeMap`). Two runs
//! of the same payload + same anchor trajectory produce
//! byte-identical state hashes (`SpringWorld::state_hash`).

pub mod authoring;
pub mod payload;
pub mod probe;
pub mod sim;

pub use authoring::{author_aux_chains, AuthoredAux, AuxChainSpec, AuxKind};
pub use payload::{Chain, Payload, Region, RegionKind, SpringParams};
pub use probe::{measure_step_response, ProbeReport};
pub use sim::{ChainRest, SpringWorld};

/// Error type for every refusal in this crate. `code` is the
/// stable machine-readable code named in gate records.
#[derive(Debug, Clone, PartialEq)]
pub struct SpringError {
    pub code: &'static str,
    pub message: String,
}

impl SpringError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        SpringError { code, message: message.into() }
    }
}

impl std::fmt::Display for SpringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SpringError {}

pub type SpringResult<T> = Result<T, SpringError>;

/// Payload document was malformed (bad JSON shape, wrong version,
/// missing fields).
pub const TG_SPR_MALFORMED: &str = "TG-SPR-003";
/// A payload region kind this runtime does not know — typed
/// refusal, never a silent substitution (gate-5b control C1).
pub const TG_SPR_UNKNOWN_KIND: &str = "TG-SPR-002";
/// A payload parameter outside its declared valid band
/// (gate-5b control C1: stiffness 150 is refused by name).
pub const TG_SPR_PARAM_BAND: &str = "TG-SPR-001";
/// Authoring refusal (missing root joint, name collision,
/// out-of-range chain shape).
pub const TG_SPR_AUTHORING: &str = "TG-SPR-004";
