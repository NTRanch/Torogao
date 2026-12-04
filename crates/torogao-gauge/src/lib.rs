//! torogao-gauge: the expression gauge — a Slint GUI and
//! a ratatui TUI over one `expression-gauge-core` session,
//! rendering through torogao-render3d.
//!
//! The gauge is the VTube-Studio-shaped hand surface for
//! the estate's facestate: a live character view beside a
//! scrollable stack of parameter cards, one per `Fac_`
//! panel channel of the loaded character, each card
//! carrying the channel name, a slider, IN (target) and
//! OUT (current) readouts with a range graph, and a
//! smoothing control. Drive the expression by hand and
//! see it, live; or drive it by script — the same
//! [`Op`](op::Op) vocabulary serves both, and every edit
//! lands on the core's command stack (the editor
//! command-stack standard: named commands, data payloads,
//! inspectable history, no direct-mutation path; a GUI
//! slider drag previews as view state and commits as one
//! command on release).
//!
//! Why this is not the trial viewer: torogao-trial-ui's
//! charter is preview-only — it carries no write path by
//! design. The gauge is an editor surface (presets are
//! writes; the stack is an artefact), so it is its own
//! crate over the same render path, following the
//! standalone-crate precedent (toolbench, trial-ui,
//! creator-ui).
//!
//! UI motion: NONE. This is a high-frequency workbench
//! surface; per the estate's Slint motion standards the
//! .slint declares no animate blocks and no transitions.
//! What moves is the character (content, driven by the
//! core's smoothing ticks), never the chrome.
//!
//! Bloch: SFW mechanism. The Wrenna panel data shipped in
//! `panels/` is NTRanch character data inside the NTRanch
//! tree; the core crate carries none.

// No crate-level `forbid(unsafe_code)`: the Slint-generated
// module carries its own `allow(unsafe_code)` items, which
// a crate-level forbid would reject (the creator-ui /
// toolbench precedent). Hand-written modules forbid unsafe
// at module scope.
pub mod gui;
pub mod host;
pub mod op;
pub mod tui;

slint::include_modules!();

/// The host crate's typed error.
#[derive(Debug)]
pub enum GaugeHostError {
    /// A core failure, carried verbatim (its stable code
    /// is part of the message).
    Core(expression_gauge_core::GaugeError),
    /// The renderer or model loader refused.
    Render(String),
    /// A filesystem failure.
    Io(String),
}

impl std::fmt::Display for GaugeHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GaugeHostError::Core(e) => write!(f, "{e}"),
            GaugeHostError::Render(d) => write!(f, "render: {d}"),
            GaugeHostError::Io(d) => write!(f, "io: {d}"),
        }
    }
}

impl std::error::Error for GaugeHostError {}

impl From<expression_gauge_core::GaugeError> for GaugeHostError {
    fn from(e: expression_gauge_core::GaugeError) -> GaugeHostError {
        GaugeHostError::Core(e)
    }
}
