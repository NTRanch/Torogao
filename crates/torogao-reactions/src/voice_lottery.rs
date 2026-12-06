//! System 2 — voice lottery / sequence machines over profile packs,
//! plus the 5-level stat scale (game #15 mechanism).
//!
//! Measured shape (RECORD.md §3, from the metadata slice): voice
//! playback is selected from per-profile packs (`CV_Profile`) by two
//! machines — a *lottery* (random draw from the pack) and a *sequence*
//! (ordered stepping through the pack). The game's favourability and
//! nympho stats each render as a **5-level scale** whose levels carry
//! per-level text and slider colours (`favorabilityPo…` layout).
//!
//! Evidence limit, stated plainly: the serialized *values* inside the
//! packs and scales sit behind the programme's `unity_expand` IL2CPP
//! gap (standing commission ④). This module adapts the mechanism and
//! the scale structure from the metadata layouts; fixture texts/colours
//! are estate-authored placeholders in the measured structure, NOT
//! source values, and no value-level fidelity is claimed.

use serde::{Deserialize, Serialize};

use crate::SeededRng;

/// A voice profile pack: an ordered list of estate-side clip slots.
/// (Slot ids are estate data; the mechanism is the pack + machines.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoicePack {
    pub profile: String,
    pub clips: Vec<String>,
}

/// Lottery machine: uniform random draw from the pack, seeded
/// (deterministic under D-1397; the source draws at runtime, the estate
/// adaptation makes the draw reproducible).
#[derive(Debug, Clone)]
pub struct Lottery {
    pack: VoicePack,
    rng: SeededRng,
}

impl Lottery {
    pub fn new(pack: VoicePack, seed: u64) -> Self {
        Self {
            pack,
            rng: SeededRng::new(seed),
        }
    }

    pub fn draw(&mut self) -> Option<&str> {
        if self.pack.clips.is_empty() {
            return None;
        }
        let i = self.rng.next_below(self.pack.clips.len());
        Some(&self.pack.clips[i])
    }

    pub fn pack(&self) -> &VoicePack {
        &self.pack
    }
}

/// Sequence machine: steps through the pack in order, wrapping.
#[derive(Debug, Clone)]
pub struct Sequence {
    pack: VoicePack,
    cursor: usize,
}

impl Sequence {
    pub fn new(pack: VoicePack) -> Self {
        Self { pack, cursor: 0 }
    }

    pub fn step(&mut self) -> Option<&str> {
        if self.pack.clips.is_empty() {
            return None;
        }
        let clip = &self.pack.clips[self.cursor];
        self.cursor = (self.cursor + 1) % self.pack.clips.len();
        Some(clip)
    }

    pub fn reset(&mut self) {
        self.cursor = 0;
    }
}

/// One level of a 5-level stat scale: the level's display text and its
/// slider colour (RGB, 0–1 per channel).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScaleLevel {
    pub text: String,
    pub slider_rgb: [f32; 3],
}

/// A 5-level scale over a stat value in `[0, max]`: the value's level
/// is `floor(value / max * 5)`, clamped to the top level at `max`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FiveLevelScale {
    pub stat: String,
    pub max: f64,
    pub levels: Vec<ScaleLevel>, // exactly 5 in the measured structure
}

impl FiveLevelScale {
    pub fn level_index(&self, value: f64) -> usize {
        assert_eq!(self.levels.len(), 5, "measured scale has exactly 5 levels");
        if self.max <= 0.0 || value <= 0.0 {
            return 0;
        }
        let frac = (value / self.max).clamp(0.0, 1.0);
        ((frac * 5.0) as usize).min(4)
    }

    pub fn level(&self, value: f64) -> &ScaleLevel {
        &self.levels[self.level_index(value)]
    }
}
