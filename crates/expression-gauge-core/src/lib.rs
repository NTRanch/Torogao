//! Expression gauge core: the session one expression
//! gauge holds — a character's panel of face channels, the
//! facestate it currently evaluates to, per-key smoothing,
//! presets, and the command stack every mutation flows
//! through.
//!
//! What a face channel is, this crate does not decide: the
//! facestate contract of record does (torogao-motion-clip/2's
//! face group — specification in torogao-format's
//! FORMATS.md; classification in torogao-motion-clip's
//! facetrack module; lumen-engine's `face.rs` carries the
//! same contract). A face channel is a rig-declared face
//! morph, a `Fac_*` panel morph in the facecurves range
//! `[0, 1]`, or a `mat.*` material channel from the
//! contract's closed table. An evaluated facestate is a
//! channel→value list in panel order — the face solve's
//! output shape. The gauge holds that list steady and lets
//! a hand (or a script) drive it.
//!
//! Architecture, per the commission:
//!
//! - **Mechanism only.** No character data lives in this
//!   crate; a panel is data a surface loads. The crate is
//!   built to be vendored byte-identically into lumen for
//!   tranche 2 (the canon-core discipline): each engine
//!   bundles its own copy, neither depends on the other.
//! - **Dual usability.** Every gauge action is an exact
//!   code call on [`GaugeSession`] — set key, set smoothing,
//!   apply preset, reset, undo, redo, tick, read the
//!   facestate — and the surfaces issue those same calls.
//! - **The command stack is the only mutation path** (the
//!   editor command-stack standard): commands are data,
//!   the stack is inspectable, and it serializes and
//!   restores with its before-values verified.
//!
//! Determinism: a session is a pure function of its panel
//! and its command history plus tick count. The same
//! sequence, run twice, produces byte-identical facestate
//! bytes and byte-identical stack bytes.

#![forbid(unsafe_code)]

pub mod error;
pub mod panel;
pub mod preset;
pub mod session;

pub use error::{GaugeError, GaugeResult};
pub use panel::{
    ChannelClass, ChannelDef, FACE_VALUE_MAX, FACE_VALUE_MIN, MATERIAL_CHANNELS, MaterialChannel,
    PANEL_FORMAT, PATTERN_CHANNELS, PATTERN_SUM_TOLERANCE, Panel, material_channel,
};
pub use preset::{PRESET_FORMAT, Preset};
pub use session::{Command, GaugeSession, SETTLE_TICKS_MAX, SNAP_EPSILON, StackEntry};
