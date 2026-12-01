//! The skin material extension (Vulkan shader assets
//! V1): dynamic, parameter-driven skin response layered
//! over the toon model — a subsurface-scattering
//! approximation (wrap lighting + thickness
//! transmission), arousal-driven flush, and a
//! sweat/wetness sheen.
//!
//! The parameter block is data: every field below is
//! named, typed and ranged here, serialized as JSON at
//! the scene surface, and uploaded to the character
//! shader as six vec4s appended to the uniform block
//! (layout table in `uniforms()`). The same fields are
//! the hand surface: the render bins take them as a
//! JSON file or flags, and an editor surface reads and
//! writes the same struct — there is no second,
//! shader-only parameter set.
//!
//! Binding contract (by name; torogao consumes values,
//! it does not compute them):
//!
//! - `arousal` — the scene's arousal value in 0..=1:
//!   the facestate channel of the same name, fed by
//!   ache Play Time's arousal model output where a
//!   scene wires it. Ache computes its own model in
//!   its own tree; nothing here reaches into it.
//! - `wetness` — the scene's wetness value in 0..=1,
//!   supplied by the scene author (no estate system
//!   computes wetness today; the shader-side
//!   consumption and this mapping are the contract).
//! - The static per-ID grammar (SSS transition tint,
//!   rim, specular shape) stays in the toon parameter
//!   table (`crate::toon::ToonMaterialParams`); this
//!   block is the *dynamic* layer over it and applies
//!   to the skin classes only (material ids 0 body
//!   skin and 1 face). Garment and hair never read it.
//!
//! Neutral identity: at the default block (disabled,
//! or enabled with arousal / wetness / wrap /
//! transmission strength all zero) every term reduces
//! to exactly zero or an exact identity, so the frame
//! is bit-identical to the pre-extension render. The
//! skin proving gate measures this; it is a property
//! of the arithmetic, not a promise.
//!
//! Determinism: fixed parameters + fixed scene + the
//! same GPU and driver give byte-identical frame
//! hashes across runs (the pipeline's standing D-1397
//! witness). Cross-device variation is a named limit:
//! floating-point contraction in the new terms may
//! differ across vendors, so hashes are compared per
//! adapter, never across adapters.

use serde::{Deserialize, Serialize};

use crate::error::RenderError;

/// Where the transmission term reads its thickness:
/// one constant for the whole character, or the
/// thickness map (UV1 space, R channel) the scene
/// packet carries beside the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThicknessSource {
    /// `thickness_constant` everywhere.
    Constant,
    /// The packet's thickness map, R channel at UV1.
    Map,
}

/// The skin parameter block (see the module docs for
/// the binding contract). All colours are linear.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkinSettings {
    /// Master switch. A scene that authors no skin
    /// block renders exactly as before the extension.
    pub enabled: bool,
    /// Arousal value, 0..=1 (binding contract above).
    pub arousal: f32,
    /// Wetness value, 0..=1 (binding contract above).
    pub wetness: f32,
    /// SSS wrap amount for body skin (class 0), 0..=1:
    /// the ramp's lighting term wraps by this much, so
    /// the terminator softens the way light wraps
    /// through skin. The face (class 1) keeps its
    /// painted SDF term — the SDF already encodes the
    /// face's wrap, authored.
    pub sss_wrap: f32,
    /// Transmission strength, 0..=2. Zero disables the
    /// term exactly.
    pub transmission_strength: f32,
    /// Transmission normal distortion, 0..=1: how far
    /// the effective light direction bends along the
    /// surface normal (thin parts glow around rims).
    pub transmission_distortion: f32,
    /// Transmission lobe power, 1..=16.
    pub transmission_power: f32,
    /// Transmission tint (linear): the colour light
    /// takes passing through skin.
    pub transmission_tint: [f32; 3],
    /// Thickness source for the transmission term.
    pub thickness_source: ThicknessSource,
    /// Constant thickness, 0..=1 (1 = fully thin /
    /// transmissive), read when the source is Constant.
    pub thickness_constant: f32,
    /// Flush strength, 0..=1: the albedo mix toward
    /// `flush_color` at mask 1 and arousal 1.
    pub flush_strength: f32,
    /// Flush colour (linear).
    pub flush_color: [f32; 3],
    /// Body-skin flush mask weight, 0..=1: class 0 has
    /// no painted mask, so its flush weight is this
    /// authored constant (chest/ears read it as
    /// authored). The face (class 1) flushes through
    /// its painted blush mask (face SDF, G channel)
    /// instead — mask texture where one exists,
    /// authored constant where none does.
    pub flush_body_weight: f32,
    /// Flush specular scale, 0..=2: flushed skin's
    /// specular mask scales by
    /// `1 + flush_specular_scale * arousal * mask` —
    /// the toon model's roughness modulation (its
    /// specular reads mask and per-ID exponent).
    pub flush_specular_scale: f32,
    /// Wet specular boost, 0..=4: the wet lobe's
    /// strength at wetness 1, before the flow factor.
    pub wet_specular_boost: f32,
    /// Wet albedo darkening, 0..=0.5: skin albedo
    /// scales by `1 - wet_darken * wetness` (wet skin
    /// reads darker under the sheen).
    pub wet_darken: f32,
    /// Drip direction (world space, unit): the wet
    /// sheen concentrates where the surface runs along
    /// it (see `skin_flow_factor` in skinfx.glsl).
    pub drip_direction: [f32; 3],
    /// Drip strength, 0..=1: 0 = uniform sheen,
    /// 1 = fully flow-shaped.
    pub drip_strength: f32,
}

impl Default for SkinSettings {
    /// The neutral block: disabled, every dynamic
    /// value at zero, the authored constants at their
    /// starting values. Renders bit-identical to the
    /// pre-extension frame (module docs).
    fn default() -> Self {
        SkinSettings {
            enabled: false,
            arousal: 0.0,
            wetness: 0.0,
            sss_wrap: 0.0,
            transmission_strength: 0.0,
            transmission_distortion: 0.5,
            transmission_power: 4.0,
            transmission_tint: [0.85, 0.25, 0.18],
            thickness_source: ThicknessSource::Constant,
            thickness_constant: 0.5,
            flush_strength: 0.85,
            flush_color: [0.70, 0.22, 0.18],
            flush_body_weight: 0.6,
            flush_specular_scale: 0.5,
            wet_specular_boost: 1.5,
            wet_darken: 0.25,
            drip_direction: [0.0, -1.0, 0.0],
            drip_strength: 0.5,
        }
    }
}

impl SkinSettings {
    /// Range checks: every value lands in a shader
    /// uniform, so an out-of-range setting is a typed
    /// error here, never a silent visual corruption
    /// (the ToonSettings rule).
    pub fn validate(&self) -> Result<(), RenderError> {
        let bad = |what: &str| RenderError::Document(format!("skin setting {what} out of range"));
        if !(0.0..=1.0).contains(&self.arousal) {
            return Err(bad("arousal"));
        }
        if !(0.0..=1.0).contains(&self.wetness) {
            return Err(bad("wetness"));
        }
        if !(0.0..=1.0).contains(&self.sss_wrap) {
            return Err(bad("sss_wrap"));
        }
        if !(0.0..=2.0).contains(&self.transmission_strength) {
            return Err(bad("transmission_strength"));
        }
        if !(0.0..=1.0).contains(&self.transmission_distortion) {
            return Err(bad("transmission_distortion"));
        }
        if !(1.0..=16.0).contains(&self.transmission_power) {
            return Err(bad("transmission_power"));
        }
        if self
            .transmission_tint
            .iter()
            .any(|v| !(0.0..=1.0).contains(v))
        {
            return Err(bad("transmission_tint"));
        }
        if !(0.0..=1.0).contains(&self.thickness_constant) {
            return Err(bad("thickness_constant"));
        }
        if !(0.0..=1.0).contains(&self.flush_strength) {
            return Err(bad("flush_strength"));
        }
        if self.flush_color.iter().any(|v| !(0.0..=1.0).contains(v)) {
            return Err(bad("flush_color"));
        }
        if !(0.0..=1.0).contains(&self.flush_body_weight) {
            return Err(bad("flush_body_weight"));
        }
        if !(0.0..=2.0).contains(&self.flush_specular_scale) {
            return Err(bad("flush_specular_scale"));
        }
        if !(0.0..=4.0).contains(&self.wet_specular_boost) {
            return Err(bad("wet_specular_boost"));
        }
        if !(0.0..=0.5).contains(&self.wet_darken) {
            return Err(bad("wet_darken"));
        }
        let drip_len = (self.drip_direction[0] * self.drip_direction[0]
            + self.drip_direction[1] * self.drip_direction[1]
            + self.drip_direction[2] * self.drip_direction[2])
            .sqrt();
        if (drip_len - 1.0).abs() > 1e-3 {
            return Err(bad("drip_direction length"));
        }
        if !(0.0..=1.0).contains(&self.drip_strength) {
            return Err(bad("drip_strength"));
        }
        Ok(())
    }

    /// The uniform layout: six vec4s appended to the
    /// character shader's uniform block after the
    /// gap-fix fields (character.frag declares them in
    /// this order; the backend fills from here so the
    /// two cannot drift apart silently — the proving
    /// gate's parameter-response measurements are the
    /// check that they agree).
    ///
    /// - skin0: enabled, arousal, wetness, sss_wrap
    /// - skin1: transmission strength / distortion /
    ///   power, thickness constant
    /// - skin2: transmission tint, thickness source
    ///   (0 constant, 1 map)
    /// - skin3: flush strength, flush body weight,
    ///   flush specular scale, wet specular boost
    /// - skin4: flush colour, wet darken
    /// - skin5: drip direction, drip strength
    pub fn uniforms(&self) -> [[f32; 4]; 6] {
        [
            [
                if self.enabled { 1.0 } else { 0.0 },
                self.arousal,
                self.wetness,
                self.sss_wrap,
            ],
            [
                self.transmission_strength,
                self.transmission_distortion,
                self.transmission_power,
                self.thickness_constant,
            ],
            [
                self.transmission_tint[0],
                self.transmission_tint[1],
                self.transmission_tint[2],
                match self.thickness_source {
                    ThicknessSource::Constant => 0.0,
                    ThicknessSource::Map => 1.0,
                },
            ],
            [
                self.flush_strength,
                self.flush_body_weight,
                self.flush_specular_scale,
                self.wet_specular_boost,
            ],
            [
                self.flush_color[0],
                self.flush_color[1],
                self.flush_color[2],
                self.wet_darken,
            ],
            [
                self.drip_direction[0],
                self.drip_direction[1],
                self.drip_direction[2],
                self.drip_strength,
            ],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // -- validation half -----------------------------------

    #[test]
    fn neutral_default_validates() {
        assert!(SkinSettings::default().validate().is_ok());
    }

    #[test]
    fn full_range_block_validates() {
        let settings = SkinSettings {
            enabled: true,
            arousal: 1.0,
            wetness: 1.0,
            sss_wrap: 1.0,
            transmission_strength: 2.0,
            transmission_distortion: 1.0,
            transmission_power: 16.0,
            transmission_tint: [1.0, 1.0, 1.0],
            thickness_source: ThicknessSource::Map,
            thickness_constant: 1.0,
            flush_strength: 1.0,
            flush_color: [1.0, 0.0, 0.0],
            flush_body_weight: 1.0,
            flush_specular_scale: 2.0,
            wet_specular_boost: 4.0,
            wet_darken: 0.5,
            drip_direction: [0.0, 0.0, -1.0],
            drip_strength: 1.0,
        };
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn neutral_block_has_zero_dynamic_terms() {
        // The neutral-identity property (module docs)
        // rests on these being exactly zero.
        let u = SkinSettings::default().uniforms();
        assert_eq!(u[0], [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(u[1][0], 0.0, "transmission strength");
        // Enabled with zero dynamics is the proving
        // gate's control state: only skin0.x may differ.
        let enabled = SkinSettings {
            enabled: true,
            ..SkinSettings::default()
        }
        .uniforms();
        assert_eq!(enabled[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(enabled[1..], u[1..]);
    }

    #[test]
    fn json_round_trips() {
        let settings = SkinSettings {
            enabled: true,
            arousal: 0.5,
            wetness: 0.25,
            thickness_source: ThicknessSource::Map,
            ..SkinSettings::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        let back: SkinSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(settings, back);
        // The data surface names the contract fields.
        assert!(text.contains("\"arousal\":0.5"), "{text}");
        assert!(text.contains("\"thickness_source\":\"map\""), "{text}");
    }

    // -- adversarial half ----------------------------------

    #[test]
    fn out_of_range_settings_are_typed_errors() {
        let base = SkinSettings::default();
        for settings in [
            SkinSettings {
                arousal: 1.5,
                ..base
            },
            SkinSettings {
                arousal: f32::NAN,
                ..base
            },
            SkinSettings {
                wetness: -0.1,
                ..base
            },
            SkinSettings {
                sss_wrap: 2.0,
                ..base
            },
            SkinSettings {
                transmission_strength: 2.5,
                ..base
            },
            SkinSettings {
                transmission_power: 0.5,
                ..base
            },
            SkinSettings {
                transmission_tint: [1.2, 0.0, 0.0],
                ..base
            },
            SkinSettings {
                thickness_constant: -1.0,
                ..base
            },
            SkinSettings {
                flush_color: [0.0, f32::INFINITY, 0.0],
                ..base
            },
            SkinSettings {
                wet_darken: 0.75,
                ..base
            },
            SkinSettings {
                drip_direction: [0.0, -2.0, 0.0],
                ..base
            },
            SkinSettings {
                drip_direction: [0.0, 0.0, 0.0],
                ..base
            },
        ] {
            assert!(settings.validate().is_err(), "{settings:?}");
        }
    }

    #[test]
    fn unknown_json_fields_are_refused() {
        // A misspelled parameter must fail loudly at
        // the data surface, never shade silently with
        // the default (deny_unknown_fields).
        let text = r#"{"enabled": true, "arousl": 0.5}"#;
        assert!(serde_json::from_str::<SkinSettings>(text).is_err());
    }
}
