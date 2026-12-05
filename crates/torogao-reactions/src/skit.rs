//! System 3 — skit blink / lip-sync timing (game #17 mechanism).
//!
//! Measured shape (RECORD.md §§2–3): the TRP_SkitMZ skit layer is ON
//! and populated in this title (data file `dataEx/TRPSkitData.json`,
//! 19 top-level keys, extracted + censused in the seat), with the
//! ExBlink and ExLipSync extensions: standing-picture characters blink
//! on a timer while a skit plays, and their mouth (lip-sync) channel
//! is driven while their line is being delivered.
//!
//! Evidence limit, stated plainly: the numeric blink/lip-sync
//! parameters live in the seat's extracted JSON on primo, which was
//! unreachable from this lane (SSH connection reset on every attempt,
//! 2026-12-05). The mechanism is implemented with its parameters as
//! data; the fixture values below are estate defaults, NOT measured
//! source values, and the source-parameter fidelity gate is recorded
//! NOT RUN for this system — see the harvest addendum in the game's
//! RECORD.md.

use serde::{Deserialize, Serialize};

/// Blink timing parameters (data, supplied by the host's fixture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkParams {
    /// Seconds between the starts of successive blinks.
    pub interval_s: f64,
    /// Seconds the eyes stay closed per blink.
    pub closed_s: f64,
}

/// Lip-sync parameters (data, supplied by the host's fixture).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LipSyncParams {
    /// Mouth-open amplitude while speaking, in `[0, 1]`.
    pub open_amplitude: f64,
    /// Oscillation rate of the mouth channel while speaking, Hz.
    pub rate_hz: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkitFaceParams {
    pub blink: BlinkParams,
    pub lip_sync: LipSyncParams,
}

/// The two skit face channels at one instant.
#[derive(Debug, Clone, PartialEq)]
pub struct SkitFaceState {
    /// Eye openness in `[0, 1]` (1 = fully open).
    pub eye_open: f64,
    /// Mouth openness in `[0, 1]`.
    pub mouth_open: f64,
}

/// Deterministic blink + lip-sync evaluation: a pure function of time
/// and whether the character is currently speaking.
#[derive(Debug, Clone)]
pub struct SkitFace {
    params: SkitFaceParams,
}

impl SkitFace {
    pub fn new(params: SkitFaceParams) -> Self {
        Self { params }
    }

    pub fn evaluate(&self, t_s: f64, speaking: bool) -> SkitFaceState {
        let b = &self.params.blink;
        let phase = if b.interval_s > 0.0 {
            t_s.rem_euclid(b.interval_s)
        } else {
            f64::INFINITY
        };
        let eye_open = if phase < b.closed_s { 0.0 } else { 1.0 };

        let mouth_open = if speaking {
            let l = &self.params.lip_sync;
            let wave = (t_s * l.rate_hz * std::f64::consts::TAU).sin() * 0.5 + 0.5;
            l.open_amplitude * wave
        } else {
            0.0
        };

        SkitFaceState {
            eye_open,
            mouth_open,
        }
    }
}
