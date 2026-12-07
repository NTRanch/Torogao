//! Facestate player hookup: the thin adapter that drives a
//! character's `Fac_` panel from the shared facestate surface
//! (`torogao_format::facestate`) inside the render loop.
//!
//! The adapter owns no facestate semantics. Recipe
//! application, blink suppression, baked-line verification,
//! and sampling are the format crate's player, called as-is;
//! this module only binds a validated panel census and recipe
//! table to a render session, merges the player's per-time
//! channel values with the recipe state, and hands the result
//! out in panel census order, ready for
//! [`crate::pose::mesh_weights`].
//!
//! Composition policy (host policy, stated once here): while
//! a baked line is loaded, the line owns the channels named
//! in its own channel set — the player's sampled value wins
//! over the recipe state on those channels. Every other
//! panel channel reads from the recipe state (all zeros
//! until a recipe is applied). Loading a line never clears
//! the recipe state, and applying a recipe never unloads the
//! line.

use std::collections::BTreeMap;

use torogao_format::TorogaoError;
use torogao_format::facestate::{self, BakedLine, PanelCensus, RecipeTable};

use crate::error::RenderError;

/// A render session's facestate drive: one character's panel
/// census and recipe table, the live recipe state, and at
/// most one loaded baked line.
pub struct FacestateDrive {
    panel: PanelCensus,
    table: RecipeTable,
    state: BTreeMap<String, f64>,
    line: Option<BakedLine>,
}

impl FacestateDrive {
    /// Binds a panel census and recipe table into a drive.
    /// The pair is validated by the surface
    /// ([`facestate::require_valid`]): a table bound to a
    /// different census, or one naming channels the panel
    /// does not carry, is refused before any frame is driven.
    /// The recipe state starts at zero on every channel.
    pub fn new(panel: PanelCensus, table: RecipeTable) -> Result<FacestateDrive, RenderError> {
        facestate::require_valid(&panel, &table).map_err(RenderError::Facestate)?;
        let state = panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect();
        Ok(FacestateDrive {
            panel,
            table,
            state,
            line: None,
        })
    }

    /// The bound panel census.
    pub fn panel(&self) -> &PanelCensus {
        &self.panel
    }

    /// The live recipe state: every panel channel, by name.
    pub fn state(&self) -> &BTreeMap<String, f64> {
        &self.state
    }

    /// Loads a baked lip-sync line. Two checks, in order:
    /// every channel the line drives must exist on the bound
    /// panel (refused by name), then the player's own
    /// verification runs ([`facestate::player_load`] — the
    /// asset hash must match the manifest, so a tampered line
    /// is refused with the surface's refusal, unchanged). A
    /// refused load leaves the previously loaded line, if
    /// any, in place.
    pub fn load_line(&mut self, baked: BakedLine) -> Result<(), RenderError> {
        for channel in &baked.asset.channels {
            if self
                .panel
                .channels
                .iter()
                .all(|panel| &panel.name != channel)
            {
                return Err(RenderError::Facestate(TorogaoError::new(
                    "TG-FACESTATE-REFUSED",
                    format!("line channel {channel} is not on the bound panel"),
                )));
            }
        }
        facestate::player_load(&baked).map_err(RenderError::Facestate)?;
        self.line = Some(baked);
        Ok(())
    }

    /// Unloads the current line, if any. The recipe state is
    /// untouched.
    pub fn clear_line(&mut self) {
        self.line = None;
    }

    /// Applies a recipe through the surface's protocol path
    /// (reset, pause, apply — the order is the surface's
    /// declaration, checked by the surface; a table whose
    /// declared order differs is refused by the surface,
    /// unchanged). The new state replaces the old only when
    /// the surface accepts the application.
    pub fn apply_recipe(&mut self, name: &str) -> Result<(), RenderError> {
        let next = facestate::apply_recipe(&self.state, &self.panel, &self.table, name, true)
            .map_err(RenderError::Facestate)?;
        // The surface reads missing channels as 0.0; the drive
        // keeps the state total over the panel so hosts never
        // have to repeat that rule.
        let mut state: BTreeMap<String, f64> = self
            .panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect();
        for (channel, value) in next {
            state.insert(channel, value);
        }
        self.state = state;
        Ok(())
    }

    /// Whether the current recipe state suppresses blinking,
    /// per the table's declared blink rules (the surface's
    /// [`facestate::blink_suppressed`], unchanged).
    pub fn blink_suppressed(&self) -> bool {
        facestate::blink_suppressed(&self.state, &self.table)
    }

    /// The panel values at time `t` in seconds, in panel
    /// census order: the recipe state with the loaded line's
    /// channels overwritten by the player's sample at `t`
    /// ([`facestate::player_sample`]). With no line loaded
    /// this is the recipe state alone. The player's sampling
    /// refusals (a negative or non-finite `t`) surface
    /// unchanged.
    pub fn channels_at(&self, t: f64) -> Result<Vec<(String, f64)>, RenderError> {
        let sample = match &self.line {
            Some(line) => Some(facestate::player_sample(line, t).map_err(RenderError::Facestate)?),
            None => None,
        };
        Ok(self
            .panel
            .channels
            .iter()
            .map(|channel| {
                let value = match &sample {
                    Some(sample) => sample
                        .get(&channel.name)
                        .copied()
                        .unwrap_or_else(|| self.state[&channel.name]),
                    None => self.state[&channel.name],
                };
                (channel.name.clone(), value)
            })
            .collect())
    }
}
