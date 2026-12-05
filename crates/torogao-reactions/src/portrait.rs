//! System 1 — timed portrait expression overrides (game #16 mechanism).
//!
//! Measured shape (RECORD.md §3, from decompiled `IngameAnnikaState.cs` /
//! `PlayerStats.cs` / `Player.cs`): an in-game portrait carries an
//! expression index; gameplay events set an index *temporarily* for a
//! fixed duration, after which the portrait returns to its base index.
//! Measured trigger table: damage → hurt for 0.5 s; dash → excited for
//! 0.4 s; death → grim for 999 s (effectively until respawn). The record
//! names 7+ indices (normal / excited / hurt / grim / surprised / scared
//! / …) without a full numeric assignment, so indices here are
//! data-driven table entries, not hard-coded numbers.

use serde::{Deserialize, Serialize};

/// One expression in the portrait's index table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionEntry {
    pub index: u32,
    pub name: String,
}

/// A timed trigger: when `event` fires, show `expression` for
/// `duration_s` seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedTrigger {
    pub event: String,
    pub expression: String,
    pub duration_s: f64,
}

/// The data-driven portrait expression table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortraitTable {
    pub expressions: Vec<ExpressionEntry>,
    pub triggers: Vec<TimedTrigger>,
    /// Name of the resting expression.
    pub base: String,
}

impl PortraitTable {
    pub fn index_of(&self, name: &str) -> Option<u32> {
        self.expressions
            .iter()
            .find(|e| e.name == name)
            .map(|e| e.index)
    }

    pub fn trigger_for(&self, event: &str) -> Option<&TimedTrigger> {
        self.triggers.iter().find(|t| t.event == event)
    }
}

/// Runtime: the portrait's current expression under timed overrides.
///
/// Semantics: the most recent trigger wins; when its duration elapses
/// the portrait returns to base (measured behaviour — overrides are
/// temporary, there is no queue in the source system as recorded).
#[derive(Debug, Clone)]
pub struct PortraitRuntime {
    table: PortraitTable,
    active: Option<(u32, f64)>, // (expression index, expiry time)
}

impl PortraitRuntime {
    pub fn new(table: PortraitTable) -> Self {
        Self {
            table,
            active: None,
        }
    }

    pub fn table(&self) -> &PortraitTable {
        &self.table
    }

    /// Fire a gameplay event at time `now_s`. Unknown events are a no-op
    /// and return `false`.
    pub fn fire(&mut self, event: &str, now_s: f64) -> bool {
        match self.table.trigger_for(event) {
            Some(t) => {
                let idx = self
                    .table
                    .index_of(&t.expression)
                    .expect("trigger expression must exist in the table");
                self.active = Some((idx, now_s + t.duration_s));
                true
            }
            None => false,
        }
    }

    /// The expression index to display at time `now_s`.
    pub fn current_index(&mut self, now_s: f64) -> u32 {
        if let Some((idx, expiry)) = self.active {
            if now_s < expiry {
                return idx;
            }
            self.active = None;
        }
        self.table
            .index_of(&self.table.base)
            .expect("base expression must exist in the table")
    }
}
