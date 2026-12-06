//! System 5 — meter-driven character reaction (game #7 mechanism).
//!
//! Measured shape (RECORD.md §4): the shop carries a loyalty meter
//! (`ShopLoyality`): a `loyalty` value read against `maxValueGold`,
//! and the shopkeeper's character reacts as the meter fills. The
//! record carries the meter's two fields and the reaction coupling,
//! but no numeric tier thresholds — so the tiering here is a
//! data-driven band table over the meter fraction
//! `loyalty / maxValueGold`, and the gate asserts the measured
//! relation (fraction-bounded, reaction driven by the fraction),
//! not invented source thresholds.

use serde::{Deserialize, Serialize};

/// One reaction band: fractions in `[min_fraction, next band's
/// min_fraction)` select `reaction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoyaltyBand {
    pub min_fraction: f64,
    pub reaction: String,
}

/// The loyalty meter: current loyalty against its gold-denominated cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoyaltyMeter {
    pub loyalty: f64,
    pub max_value_gold: f64,
    pub bands: Vec<LoyaltyBand>, // sorted by min_fraction, first at 0.0
}

impl LoyaltyMeter {
    /// Meter fraction in `[0, 1]`; a non-positive cap reads as empty.
    pub fn fraction(&self) -> f64 {
        if self.max_value_gold <= 0.0 {
            return 0.0;
        }
        (self.loyalty / self.max_value_gold).clamp(0.0, 1.0)
    }

    /// Add loyalty (e.g. gold spent in the shop), clamped at the cap's
    /// fraction — loyalty beyond the cap does not change the reaction.
    pub fn add(&mut self, amount: f64) {
        self.loyalty = (self.loyalty + amount).max(0.0);
    }

    /// The shopkeeper reaction selected by the current fraction: the
    /// last band whose `min_fraction` the fraction reaches.
    pub fn reaction(&self) -> Option<&str> {
        let f = self.fraction();
        self.bands
            .iter()
            .rev()
            .find(|b| f >= b.min_fraction)
            .map(|b| b.reaction.as_str())
    }
}
