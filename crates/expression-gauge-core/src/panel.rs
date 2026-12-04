//! The panel: the ordered channel list a gauge session
//! exposes for one character, as data
//! (`torogao-expression-panel/1`).
//!
//! Channel classes and ranges are the facestate contract's
//! (see the crate documentation): a panel morph channel is
//! a `Fac_*` morph weight in the facecurves range `[0, 1]`;
//! a material channel is a `mat.*` id from the closed
//! contract table, at the table's range. Validation mirrors
//! the contract's load-time posture: a material id outside
//! the table, a morph range outside the facecurves range, a
//! duplicate name, or a non-finite bound refuses the whole
//! panel by name — never a repair, never a silent drop.

use serde::{Deserialize, Serialize};

use crate::error::{GaugeError, GaugeResult};

/// The one panel format string this crate accepts.
pub const PANEL_FORMAT: &str = "torogao-expression-panel/1";

/// Inclusive lower bound of a panel morph channel (the
/// facecurves value range).
pub const FACE_VALUE_MIN: f32 = 0.0;
/// Inclusive upper bound of a panel morph channel.
pub const FACE_VALUE_MAX: f32 = 1.0;
/// Tolerance on the iris pattern weights summing to <= 1
/// (the facestate contract's tolerance).
pub const PATTERN_SUM_TOLERANCE: f32 = 1e-6;

/// What a panel channel is, under the facestate contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChannelClass {
    /// A panel morph channel (`Fac_*`): a morph weight.
    Morph,
    /// A material channel (`mat.*`) from the contract table.
    Material,
}

/// One row of the material channel table of record: a
/// scalar face-group channel under the `mat.` prefix, bound
/// by name to a material property, with its value range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialChannel {
    /// The reserved channel id.
    pub id: &'static str,
    /// Inclusive lower bound of the channel's value.
    pub min: f32,
    /// Inclusive upper bound of the channel's value.
    pub max: f32,
}

/// The material channels of record, copied from the
/// facestate contract's table (torogao-motion-clip's
/// facetrack specification; lumen-engine's `face.rs`
/// carries the same table). The three pattern weights must
/// additionally sum to <= 1 + tolerance in any facestate.
pub const MATERIAL_CHANNELS: &[MaterialChannel] = &[
    MaterialChannel {
        id: "mat.iris_emissive_hue",
        min: 0.0,
        max: 360.0,
    },
    MaterialChannel {
        id: "mat.iris_emissive_intensity",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_natural",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_heart",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_spiral",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.flush",
        min: 0.0,
        max: 1.0,
    },
];

/// The three iris pattern channel ids, in table order.
pub const PATTERN_CHANNELS: [&str; 3] = [
    "mat.iris_pattern_natural",
    "mat.iris_pattern_heart",
    "mat.iris_pattern_spiral",
];

/// The contract table entry for one material channel id.
#[must_use]
pub fn material_channel(id: &str) -> Option<&'static MaterialChannel> {
    MATERIAL_CHANNELS.iter().find(|entry| entry.id == id)
}

/// One channel of a panel: a name, its class, its inclusive
/// value range, the neutral (reset) value, and the
/// smoothing a fresh session starts with for this key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelDef {
    /// Channel name (`Fac_*` or a table `mat.*` id).
    pub name: String,
    /// Morph or material, per the contract.
    pub class: ChannelClass,
    /// Inclusive lower bound of the value.
    pub min: f32,
    /// Inclusive upper bound of the value.
    pub max: f32,
    /// The value reset returns this key to (within range).
    pub neutral: f32,
    /// Per-tick smoothing this key starts with, in `[0, 1)`.
    pub default_smoothing: f32,
}

/// A character's panel: provenance plus the ordered channel
/// list. Order is panel order everywhere (cards, facestate
/// serialization, stack payloads).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    /// The character this panel belongs to.
    pub character: String,
    /// Where the panel was censused from (artefact path and
    /// hash, as recorded by the census that produced it).
    pub source: String,
    /// The channels, in panel order.
    pub channels: Vec<ChannelDef>,
}

impl Panel {
    /// Parse and validate a `torogao-expression-panel/1`
    /// document.
    ///
    /// # Errors
    /// [`GaugeError`] on malformed JSON, a wrong format
    /// string, an empty or duplicate channel list, a morph
    /// channel outside the facecurves range, a material
    /// channel outside the contract table or at a range
    /// other than the table's, a neutral outside its range,
    /// or a default smoothing outside `[0, 1)`.
    pub fn from_json(bytes: &[u8]) -> GaugeResult<Panel> {
        #[derive(Deserialize)]
        struct PanelDoc {
            format: String,
            character: String,
            source: String,
            channels: Vec<ChannelDef>,
        }
        let doc: PanelDoc = serde_json::from_slice(bytes)
            .map_err(|e| GaugeError::new("GAUGE-PANEL-FORMAT", format!("panel JSON: {e}")))?;
        if doc.format != PANEL_FORMAT {
            return Err(GaugeError::new(
                "GAUGE-PANEL-FORMAT",
                format!("panel format {:?} is not {PANEL_FORMAT:?}", doc.format),
            ));
        }
        let panel = Panel {
            character: doc.character,
            source: doc.source,
            channels: doc.channels,
        };
        panel.validate()?;
        Ok(panel)
    }

    /// Serialize the panel in its document format.
    ///
    /// # Errors
    /// Infallible in practice; serde's error is mapped to
    /// `GAUGE-PANEL-FORMAT` for signature uniformity.
    pub fn to_json(&self) -> GaugeResult<Vec<u8>> {
        #[derive(Serialize)]
        struct PanelDoc<'a> {
            format: &'a str,
            character: &'a str,
            source: &'a str,
            channels: &'a [ChannelDef],
        }
        serde_json::to_vec(&PanelDoc {
            format: PANEL_FORMAT,
            character: &self.character,
            source: &self.source,
            channels: &self.channels,
        })
        .map_err(|e| GaugeError::new("GAUGE-PANEL-FORMAT", format!("panel write: {e}")))
    }

    /// The channel definition for one name.
    #[must_use]
    pub fn channel(&self, name: &str) -> Option<&ChannelDef> {
        self.channels.iter().find(|c| c.name == name)
    }

    /// Validate the panel against the contract.
    ///
    /// # Errors
    /// The first violation found, in panel order.
    pub fn validate(&self) -> GaugeResult<()> {
        if self.channels.is_empty() {
            return Err(GaugeError::new(
                "GAUGE-PANEL-FORMAT",
                "panel carries no channels",
            ));
        }
        for (i, ch) in self.channels.iter().enumerate() {
            if self.channels[..i].iter().any(|c| c.name == ch.name) {
                return Err(GaugeError::new(
                    "GAUGE-PANEL-FORMAT",
                    format!("duplicate channel name {:?}", ch.name),
                ));
            }
            if !ch.min.is_finite() || !ch.max.is_finite() || ch.min > ch.max {
                return Err(GaugeError::new(
                    "GAUGE-VALUE-RANGE",
                    format!(
                        "channel {:?} range {}..={} is not a finite range",
                        ch.name, ch.min, ch.max
                    ),
                ));
            }
            match ch.class {
                ChannelClass::Morph => {
                    if !ch.name.starts_with("Fac_") {
                        return Err(GaugeError::new(
                            "GAUGE-UNKNOWN-CHANNEL",
                            format!("morph channel {:?} is not a Fac_* panel channel", ch.name),
                        ));
                    }
                    if ch.min < FACE_VALUE_MIN || ch.max > FACE_VALUE_MAX {
                        return Err(GaugeError::new(
                            "GAUGE-VALUE-RANGE",
                            format!(
                                "morph channel {:?} range {}..={} leaves the facecurves range {FACE_VALUE_MIN}..={FACE_VALUE_MAX}",
                                ch.name, ch.min, ch.max
                            ),
                        ));
                    }
                }
                ChannelClass::Material => {
                    let Some(entry) = material_channel(&ch.name) else {
                        return Err(GaugeError::new(
                            "GAUGE-UNKNOWN-CHANNEL",
                            format!(
                                "material channel {:?} is not in the material channel table",
                                ch.name
                            ),
                        ));
                    };
                    if ch.min != entry.min || ch.max != entry.max {
                        return Err(GaugeError::new(
                            "GAUGE-VALUE-RANGE",
                            format!(
                                "material channel {:?} range {}..={} is not the table range {}..={}",
                                ch.name, ch.min, ch.max, entry.min, entry.max
                            ),
                        ));
                    }
                }
            }
            if !ch.neutral.is_finite() || ch.neutral < ch.min || ch.neutral > ch.max {
                return Err(GaugeError::new(
                    "GAUGE-VALUE-RANGE",
                    format!(
                        "channel {:?} neutral {} is outside its range",
                        ch.name, ch.neutral
                    ),
                ));
            }
            validate_smoothing(&ch.name, ch.default_smoothing)?;
        }
        Ok(())
    }
}

/// Validate one smoothing value: finite, in `[0, 1)`.
/// (1 would freeze the key forever; the VTube panel's
/// smoothing is a per-tick approach factor here.)
///
/// # Errors
/// `GAUGE-SMOOTHING-RANGE` on a violation.
pub fn validate_smoothing(key: &str, value: f32) -> GaugeResult<()> {
    if !value.is_finite() || !(0.0..1.0).contains(&value) {
        return Err(GaugeError::new(
            "GAUGE-SMOOTHING-RANGE",
            format!("smoothing for {key:?} is {value}, outside [0, 1)"),
        ));
    }
    Ok(())
}
