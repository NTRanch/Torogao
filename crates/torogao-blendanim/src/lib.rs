//! torogao-blendanim — the native Blender-animation data model
//! behind the torogao bench.
//!
//! The bench's conversion semantics used to live inside
//! Blender, in `tools/blender/torogao_bench/converter.py` and
//! its H2 gate scripts. This crate is their native successor:
//!
//! - [`neutral`] — the `torogao-blend-anim/1` document: the
//!   complete Action / NLA / armature state the converter
//!   reads, exported from Blender by the bench's bridge script
//!   (which carries no conversion semantics of its own);
//! - [`fcurve`] — an F-Curve evaluator reproducing Blender's
//!   interpolation semantics (constant / linear / Bézier with
//!   solved handles / the ten easing families) at the Tier 2
//!   band, gated against Blender-oracle samples;
//! - [`convert`] — the Action <-> `torogao-motion-clip/2`
//!   converter, both directions, with the stash round-trip
//!   rule, plus the evaluated flatten;
//! - [`nla`] — NLA strip/track evaluation over the neutral
//!   document (the flatten's native route);
//! - [`glb`] — the rig binding and A10.2-shape census read
//!   from a rig GLB;
//! - [`gate`] — the H2 rung gate, orchestrating the bridge,
//!   this crate, and the estate `motion-clip-check` tool.

pub mod convert;
pub mod doc;
pub mod fcurve;
pub mod gate;
pub mod glb;
pub mod neutral;
pub mod nla;

/// A named refusal, in the bench's own terms (the Python
/// converter's `ClipError`).
#[derive(Debug)]
pub struct Refusal(pub String);

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Refusal {}

pub type Result<T> = std::result::Result<T, Refusal>;

pub fn refusal<T>(message: impl Into<String>) -> Result<T> {
    Err(Refusal(message.into()))
}
