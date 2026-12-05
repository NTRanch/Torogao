//! System 4 — per-character voicebox reaction routing (game #5
//! mechanism).
//!
//! Measured shape (RECORD.md §§2–3): every character carries a
//! `voicebox` field naming a voice pack; the pack is a directory of
//! reaction categories. The censused pack set is
//! `{GhostFemale, female01, female02, male01}` and the censused
//! category set is `{damage, laugh, moan}` — routing is
//! (character.voicebox, reaction event) → that pack's category.
//!
//! Bloch note: the routing mechanism is estate-general and lives in
//! this NTRanch-side crate with the measured pack/category data; no
//! parameter content from this system is carried into lumen.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The reaction categories a voicebox routes (measured census set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReactionCategory {
    Damage,
    Laugh,
    Moan,
}

impl ReactionCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReactionCategory::Damage => "damage",
            ReactionCategory::Laugh => "laugh",
            ReactionCategory::Moan => "moan",
        }
    }
}

/// Voicebox routing table: pack name → category → clip slots in that
/// category (estate-side slot ids; the mechanism is the routing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceboxTable {
    pub packs: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

impl VoiceboxTable {
    /// Route a reaction event for a character whose `voicebox` field
    /// names a pack. Returns the pack's slots for the category, or
    /// `None` when the pack or category is absent (the source routes
    /// by field + category name; an unknown pack has no voice).
    pub fn route(&self, voicebox: &str, category: ReactionCategory) -> Option<&[String]> {
        self.packs
            .get(voicebox)
            .and_then(|cats| cats.get(category.as_str()))
            .map(|v| v.as_slice())
    }

    pub fn pack_names(&self) -> impl Iterator<Item = &str> {
        self.packs.keys().map(|s| s.as_str())
    }
}
