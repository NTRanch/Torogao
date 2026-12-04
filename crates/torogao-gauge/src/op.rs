//! Surface operations: the script vocabulary both gauge
//! surfaces and every script drive the host through.
//!
//! An `Op` is a *surface* act, not a core command: edit
//! ops translate to exactly one core command each (the
//! stack stays the only mutation path), time ops drive the
//! session's tick, and preset ops go through the host's
//! preset directory. A script is a JSON array of ops — the
//! same array the parity gate feeds all three faces (core
//! direct, GUI callbacks, TUI key events).

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

use expression_gauge_core::GaugeError;

/// One surface operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Op {
    /// Set one key's target value (one `set-key` command).
    Set {
        /// Channel name.
        key: String,
        /// Commanded value (clamps at the core).
        value: f32,
    },
    /// Set one key's smoothing (one `set-smoothing`
    /// command).
    SetSmoothing {
        /// Channel name.
        key: String,
        /// Smoothing in `[0, 1)`.
        value: f32,
    },
    /// Advance time by `n` ticks (not an edit; never on
    /// the stack).
    Tick {
        /// Tick count.
        n: u32,
    },
    /// Tick until settled (bounded by the core).
    Settle,
    /// Apply the named preset from the preset directory
    /// (one composite `apply-preset` command).
    ApplyPreset {
        /// Preset name.
        name: String,
    },
    /// Capture the current targets as the named preset and
    /// write it to the preset directory (not an edit).
    SavePreset {
        /// Preset name.
        name: String,
    },
    /// Undo one command.
    Undo,
    /// Redo one command.
    Redo,
    /// Reset every key to neutral (one `reset-all`
    /// command).
    ResetAll,
}

impl Op {
    /// Parse a script: a JSON array of ops.
    ///
    /// # Errors
    /// [`GaugeError`] (`GAUGE-SCRIPT-FORMAT`) on malformed
    /// JSON.
    pub fn script_from_json(bytes: &[u8]) -> Result<Vec<Op>, GaugeError> {
        serde_json::from_slice(bytes)
            .map_err(|e| GaugeError::new("GAUGE-SCRIPT-FORMAT", format!("op script JSON: {e}")))
    }
}
