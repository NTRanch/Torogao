//! torogao-secondary-springs — the consumption path for the
//! GAP-05 `torogao-secondary-motion/1` sidecar format (authored
//! by `torogao-secondary`, tranche T11) into the estate's spring
//! runtime of record, `torogao-springs` (G-6).
//!
//! Estate ownership, per the G-6 record and the 2026-12-18
//! corpus review: `torogao-springs` owns spring solving. This
//! crate is a **format adapter**, not a solver: it validates a
//! sidecar with the landed GAP-05 validator, binds its chains
//! to a candidate GLB's rest geometry, maps the authored
//! pendulum parameters onto the springs payload parameter
//! space, and emits a springs `Payload` + `ChainRest` set that
//! `SpringWorld` consumes unchanged. No integrator lives here.
//!
//! # The authored semantics being consumed
//!
//! The sidecar is a parameter census (the GAP-05 validator's
//! own words): components with bone chains, per-vertex
//! attribute classes and connection distances in millimetres,
//! plus sphere colliders. It carries no spring constants. The
//! dynamics of record are defined by the authoring crate's
//! derivation and probe (`torogao_secondary::author`,
//! `torogao_secondary::probe`):
//!
//! - per segment `s`, length `L_s` from the previous bone (or
//!   the root joint, for the first segment);
//! - natural frequency `omega_s = sqrt(g / L_s)`, `g = 9.81`;
//! - one damping ratio for the whole document, `zeta = 0.25`;
//! - the behavioural oracle (the probe) models each chain's
//!   **tip segment only**, as a unit-mass translational spring
//!   point with `k = omega_tip^2`, `c = 2 * zeta * omega_tip`,
//!   driven by rotating the root (parent) joint `0.35 rad` at
//!   `0.5 Hz` about world X for 2 s, integrated semi-implicit
//!   Euler at `dt = 1/480` over 7 s.
//!
//! # The parameter mapping
//!
//! One sidecar component becomes one springs region (springs
//! parameters are per-region; sidecar components carry
//! distinct lengths, so they must not share a region). The
//! component's chain becomes the region's single chain: joints
//! are all bones but the tip; the tip is the payload's
//! `end_offset` segment.
//!
//! - `stiffness = g / (SPRING_SCALE * L_tip)`. A springs
//!   segment is an angular oscillator with
//!   `omega^2 = stiffness * SPRING_SCALE` (the spring term is
//!   length-independent), so this makes the tip segment's
//!   angular frequency equal the authored `omega_tip`.
//! - `drag = (1 - exp(-2 * zeta * omega_tip / RATE)) /
//!   DRAG_SHAPE` with `RATE = 480 Hz`
//!   ([`adapt::CALIBRATION_RATE_HZ`], the authoring probe's own
//!   integration rate). Springs damping is a per-step velocity
//!   retention `1 - drag * DRAG_SHAPE`; because only the
//!   velocity component is damped, the discrete oscillator's
//!   amplitude multiplier per step is `sqrt(r)`, so
//!   envelope-matching the probe's continuous viscous decay
//!   `exp(-zeta * omega * t)` needs `r = exp(-2 * zeta * omega
//!   * dt)`. (Gate-measured: omitting the factor of 2 yields
//!     effective zeta 0.127 for an authored 0.25.)
//! - `gravity_power = 0`. Gravity enters the authored model
//!   only inside the pendulum derivation of `omega`; the
//!   springs gravity-torque channel (pull toward world-down)
//!   has no counterpart in the authored model and is mapped
//!   off, not tuned.
//! - `inert = 0`. The sidecar carries no anchor-acceleration
//!   coupling parameter; the channel is mapped off.
//! - `limit_angle_deg = 180`, the payload band maximum. The
//!   authored model is unclamped; a 180-degree clamp cannot
//!   bind a unit direction, so this is the unclamped case
//!   expressed exactly.
//! - `hit_radius` = the document's minimum collider radius,
//!   in metres. Springs v1 never reads `hit_radius` in its
//!   step path (it is parsed and band-checked only), so this
//!   is carried metadata, not a collision model.
//!
//! # The orientation channel (springs v2)
//!
//! The authored model's drive is *rotation of the root
//! joint*. Springs v1 anchors were positions only, so a root
//! rotating about its own position moved nothing through
//! this adapter — measured exactly 0.0 mm tip travel under
//! the authoring probe's drive, against the probe's 202.93 mm
//! on the T11 HairLock of record. That was a missing input
//! channel in springs, not a calibration error. Springs v2
//! supplies it: `SpringWorld::step_with_orientations` takes
//! each anchor's current orientation (unit quaternion, glTF
//! order) alongside its position and evaluates chain rest
//! directions in the anchor's rotated frame. The host
//! supplies root-joint orientations at runtime exactly as it
//! already supplies their positions; the sidecar carries no
//! motion data, so nothing further is owed by the mapping.
//! The former S2S-LOSS-ROOT-ORIENTATION is discharged, and
//! the gate battery's probe gate now runs the oracle's drive
//! through the springs path and compares figures
//! (`probe_drive_reproduces_oracle_figures_through_springs_v2`).
//!
//! # Named mapping losses
//!
//! The mapping is faithful where the springs model has a
//! channel for the authored semantics, and loses the
//! following, by name (also carried in every
//! [`adapt::MappingReport`]):
//!
//! - **S2S-LOSS-PER-SEGMENT-OMEGA** — the authored `omega`
//!   varies per segment; springs applies one stiffness per
//!   region. The adapter calibrates on the tip segment (the
//!   probe's segment); intermediate segments inherit it.
//! - **S2S-LOSS-DAMPING-RATE** — `zeta` is realised as
//!   per-step retention, envelope-matched at 480 Hz. Stepping
//!   the adapted world at another rate drifts the effective
//!   damping ratio; the calibration rate is part of this
//!   adapter's contract.
//! - **S2S-LOSS-UNREPRESENTED-CHANNELS** — `gravity_power`
//!   and `inert` are mapped to 0 (off), per above. A host may
//!   raise them as tuning, but that is no longer the admitted
//!   semantics.
//! - **S2S-LOSS-COLLIDERS** — the sidecar's per-bone sphere
//!   colliders have no consumer in springs v1 (no collision
//!   response exists there); they are validated, counted, and
//!   their minimum radius is carried as `hit_radius`
//!   metadata. Nothing collides.
//!
//! Constants note: the authoring derivation uses
//! `g = 9.81`; springs' own gravity constant is `9.8`. The
//! mapping derives stiffness with the sidecar's `9.81` (the
//! admitted semantics govern), and with `gravity_power = 0`
//! the springs gravity term is inert, so the difference does
//! not act anywhere in the adapted dynamics.
//!
//! # Determinism
//!
//! Adaptation is a pure function of the two input byte
//! strings: same sidecar + same GLB, byte-identical payload
//! and rests. Evaluation inherits springs' D-1397 law
//! (fixed-step, integer frames, `state_hash` SHA-256 twin-run
//! proof); the battery adds the adapter-level twin-run.
//!
//! # Failure discipline
//!
//! Every refusal is a typed [`AdapterError`] with a stable
//! code. A document the GAP-05 validator refuses is refused
//! (TG-S2S-001, upstream code carried in the message). A
//! document that does not claim simulation, or that names a
//! different solver dialect, is refused rather than silently
//! upgraded or reinterpreted. Geometry that disagrees with
//! the sidecar's own connection distances, and parameters
//! whose mapped values fall outside the springs payload
//! bands, are refused by name — never clamped, never
//! approximated silently.

#![forbid(unsafe_code)]

pub mod adapt;

pub use adapt::{Adapted, CALIBRATION_RATE_HZ, ComponentMapping, MappingReport, adapt};

/// Error type for every refusal in this crate. `code` is the
/// stable machine-readable code named in gate records.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterError {
    pub code: &'static str,
    pub message: String,
}

impl AdapterError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        AdapterError {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for AdapterError {}

pub type AdapterResult<T> = Result<T, AdapterError>;

/// The sidecar document was refused — by the GAP-05 validator
/// (its code is carried in the message) or by this adapter's
/// own document checks (non-positive or non-finite connection
/// distances, missing colliders).
pub const TG_S2S_DOCUMENT: &str = "TG-S2S-001";
/// The document does not claim simulation (`sim_claimed` is
/// false): it is a census, and consuming it as dynamics would
/// be a silent upgrade.
pub const TG_S2S_NOT_SIM_CLAIMED: &str = "TG-S2S-002";
/// Binding/geometry refusal: the candidate GLB cannot supply
/// the geometry the sidecar names (missing or duplicate node,
/// degenerate segment, single-bone component, malformed GLB).
pub const TG_S2S_BINDING: &str = "TG-S2S-003";
/// The mapped parameters fall outside the springs payload
/// bands (e.g. a tip segment so short that the derived
/// stiffness reaches the refused value 150).
pub const TG_S2S_PARAM_BAND: &str = "TG-S2S-004";
/// The document names a solver dialect other than the
/// authoring crate's pendulum-chain dialect — a different
/// semantics, not consumable here.
pub const TG_S2S_DIALECT: &str = "TG-S2S-005";
/// The candidate GLB's geometry disagrees with the sidecar's
/// own connection distances beyond tolerance: the two inputs
/// are not the pair the sidecar was authored against.
pub const TG_S2S_GEOMETRY_DISAGREE: &str = "TG-S2S-006";
