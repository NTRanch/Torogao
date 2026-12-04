//! A preset: a named facestate, as data
//! (`torogao-expression-preset/1`).
//!
//! A preset names a subset of a panel's channels and the
//! target value for each. It is the evaluated-facestate
//! shape (channel→value, the face solve's output shape)
//! restricted to the named subset, plus its name and the
//! panel it belongs to.
//!
//! Load posture mirrors the face contract's: validation is
//! total at load — an unknown key, a non-finite or
//! out-of-range value, a panel mismatch, or an iris pattern
//! sum over the contract bound refuses the document by
//! name. Nothing is clamped or dropped silently; clamping
//! is the live gesture's behaviour (the session's set
//! path), never a repair applied to data of record.

use serde::{Deserialize, Serialize};

use crate::error::{GaugeError, GaugeResult};
use crate::panel::{PATTERN_CHANNELS, PATTERN_SUM_TOLERANCE, Panel};

/// The one preset format string this crate accepts.
pub const PRESET_FORMAT: &str = "torogao-expression-preset/1";

/// One named facestate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// The preset's name (its identity on disk and in the
    /// surfaces' preset lists).
    pub name: String,
    /// The character whose panel this preset addresses.
    pub character: String,
    /// `(channel, target value)` pairs, in the order the
    /// document carried them; application re-orders to
    /// panel order.
    pub values: Vec<(String, f32)>,
}

impl Preset {
    /// Parse a `torogao-expression-preset/1` document and
    /// validate it against `panel`.
    ///
    /// # Errors
    /// [`GaugeError`] on malformed JSON, a wrong format
    /// string, a character mismatch with the panel, a
    /// duplicate or unknown key, a non-finite or
    /// out-of-range value, or an iris pattern sum over the
    /// contract bound.
    pub fn from_json(bytes: &[u8], panel: &Panel) -> GaugeResult<Preset> {
        #[derive(Deserialize)]
        struct PresetDoc {
            format: String,
            name: String,
            character: String,
            values: Vec<(String, f32)>,
        }
        let doc: PresetDoc = serde_json::from_slice(bytes)
            .map_err(|e| GaugeError::new("GAUGE-PRESET-FORMAT", format!("preset JSON: {e}")))?;
        if doc.format != PRESET_FORMAT {
            return Err(GaugeError::new(
                "GAUGE-PRESET-FORMAT",
                format!("preset format {:?} is not {PRESET_FORMAT:?}", doc.format),
            ));
        }
        let preset = Preset {
            name: doc.name,
            character: doc.character,
            values: doc.values,
        };
        preset.validate(panel)?;
        Ok(preset)
    }

    /// Serialize the preset in its document format.
    ///
    /// # Errors
    /// Infallible in practice; serde's error is mapped to
    /// `GAUGE-PRESET-FORMAT` for signature uniformity.
    pub fn to_json(&self) -> GaugeResult<Vec<u8>> {
        #[derive(Serialize)]
        struct PresetDoc<'a> {
            format: &'a str,
            name: &'a str,
            character: &'a str,
            values: &'a [(String, f32)],
        }
        serde_json::to_vec_pretty(&PresetDoc {
            format: PRESET_FORMAT,
            name: &self.name,
            character: &self.character,
            values: &self.values,
        })
        .map_err(|e| GaugeError::new("GAUGE-PRESET-FORMAT", format!("preset write: {e}")))
    }

    /// Validate the preset against a panel.
    ///
    /// # Errors
    /// The first violation found, in document order (the
    /// pattern-sum check runs last, over the whole set).
    pub fn validate(&self, panel: &Panel) -> GaugeResult<()> {
        if self.name.is_empty() {
            return Err(GaugeError::new(
                "GAUGE-PRESET-FORMAT",
                "preset name is empty",
            ));
        }
        if self.character != panel.character {
            return Err(GaugeError::new(
                "GAUGE-PRESET-FORMAT",
                format!(
                    "preset is for character {:?}, panel is {:?}",
                    self.character, panel.character
                ),
            ));
        }
        for (i, (key, value)) in self.values.iter().enumerate() {
            if self.values[..i].iter().any(|(k, _)| k == key) {
                return Err(GaugeError::new(
                    "GAUGE-PRESET-FORMAT",
                    format!("duplicate key {key:?} in preset {:?}", self.name),
                ));
            }
            let Some(ch) = panel.channel(key) else {
                return Err(GaugeError::new(
                    "GAUGE-UNKNOWN-KEY",
                    format!(
                        "preset {:?} names key {key:?}, which the panel does not carry",
                        self.name
                    ),
                ));
            };
            if !value.is_finite() {
                return Err(GaugeError::new(
                    "GAUGE-NON-FINITE",
                    format!(
                        "preset {:?} key {key:?} value {value} is not finite",
                        self.name
                    ),
                ));
            }
            if *value < ch.min || *value > ch.max {
                return Err(GaugeError::new(
                    "GAUGE-VALUE-RANGE",
                    format!(
                        "preset {:?} key {key:?} value {value} is outside {}..={}",
                        self.name, ch.min, ch.max
                    ),
                ));
            }
        }
        // The iris pattern-sum rule, over the preset's own
        // named pattern values; an unnamed pattern channel
        // contributes its panel neutral. (Apply time checks
        // the sum again against the session's live targets.)
        let sum: f32 = PATTERN_CHANNELS
            .iter()
            .map(|id| {
                self.values
                    .iter()
                    .find(|(k, _)| k == id)
                    .map_or_else(|| panel.channel(id).map_or(0.0, |c| c.neutral), |(_, v)| *v)
            })
            .sum();
        if sum > 1.0 + PATTERN_SUM_TOLERANCE {
            return Err(GaugeError::new(
                "GAUGE-PATTERN-SUM",
                format!(
                    "preset {:?} iris pattern weights sum to {sum}, over 1 + {PATTERN_SUM_TOLERANCE}",
                    self.name
                ),
            ));
        }
        Ok(())
    }
}
