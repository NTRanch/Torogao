//! torogao-particles — deterministic particle system (animation
//! gap B4, 2026-12-27).
//!
//! What this crate is:
//! - The runtime for the frozen `torogao-particles/1` spec: an
//!   emitter (rate + bursts) over a shape, particle lifetime,
//!   initial velocity + spread, gravity / damping modifiers,
//!   size-over-life and colour-over-life key curves, and billboard
//!   sprite draw output.
//! - A fixed-step deterministic stepper (estate D-1397 law):
//!   integer-frame stepping at the spec's declared `step_hz`,
//!   seeded SplitMix64 sampling from the spec's `seed`, no wall
//!   clock, no map iteration order in the step path. Two runs of
//!   the same spec produce byte-identical `state_hash` values and
//!   byte-identical frame geometry.
//! - Output is emitted in the spine-compositor geometry form
//!   (`torogao_spine_compositor::FrameGeometry` / `DrawItem`:
//!   vertices / UVs / indices / light colour per item, in spawn
//!   order), so existing 2D surfaces consume it unchanged.
//!
//! Scope is the Yusha-proven module subset only (87 Unity
//! ParticleSystems, fully typetree-decoded 2026-12-24; census in
//! the B4 account). Unity modules the census evidences but this
//! crate does not build are refused BY NAME at load when a spec
//! tries to carry one under `extensions` — see
//! [`REFUSED_MODULES`]. Effekseer (`.efkefc`) playback is a named
//! residual of the B4 programme, not part of this crate.

pub mod sim;
pub mod spec;

pub use sim::{Particle, ParticleWorld};
pub use spec::{
    Burst, ColorOverLife, EmitterSpec, InitialSpec, ParticleSpec, Range, ShapeGeometry, ShapeSpec,
    SpriteSpec, VelocityOverLife,
};

/// Unity ParticleSystem modules evidenced by the Yusha census
/// that this crate does NOT build. Naming one under a spec's
/// `extensions` object is a load-time refusal (`TG-PART-004`)
/// that names the module — never a silent drop.
pub const REFUSED_MODULES: &[&str] = &[
    "NoiseModule",
    "CollisionModule",
    "TrailModule",
    "SubModule",
    "TriggerModule",
    "LightsModule",
    "CustomDataModule",
    "RotationModule",
    "RotationBySpeedModule",
    "ForceModule",
    "ExternalForcesModule",
    "InheritVelocityModule",
    "LifetimeByEmitterSpeedModule",
    "SizeBySpeedModule",
    "ColorBySpeedModule",
    "UVModule",
    "TextureModule",
];

/// Error type for every refusal in this crate. `code` is the
/// stable machine-readable code named in gate records.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleError {
    pub code: &'static str,
    pub message: String,
}

impl ParticleError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        ParticleError {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ParticleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ParticleError {}

pub type ParticleResult<T> = Result<T, ParticleError>;
