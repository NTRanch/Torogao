//! The cel shading mode's data contract (SK-0702 law,
//! landed 2026-12-24): the frozen cel spec — steps,
//! thresholds, gain, ratios, outline — as serde data with
//! a `validate()`, plus the CPU mirrors of the cel.glsl
//! pure functions. Spec of record: hatch
//! `anime-style-intake-20261223/RECORD.md` and the
//! SK-0702/SK-0703 bundles; design of record: hatch
//! `cel-capability-torogao-ardor-20261223/RECORD.md`.
//!
//! The spec is DATA the still route consumes — never
//! per-render hand-tuning. A human edits the same
//! named fields in a spec file that this API writes
//! (the engine's scene-data convention); `cel_still`
//! is the CLI surface over exactly this structure.
//!
//! Determinism: nothing here reads a clock, a file, or
//! an image codec; identical specs shade identically.

use serde::{Deserialize, Serialize};

use crate::error::RenderError;

/// The law's threshold tables, in normalised post-gain
/// space (SK-0702 §3): the first `steps - 1` entries
/// are the terminator thresholds; the remaining entries
/// are 0.0 and never read by the quantiser.
pub fn law_thresholds(steps: u32) -> Option<[f32; 3]> {
    match steps {
        2 => Some([0.18, 0.0, 0.0]),
        3 => Some([0.12, 0.30, 0.0]),
        4 => Some([0.12, 0.22, 0.38]),
        _ => None,
    }
}

/// The law's band ratios: (mid, shadow, deep); the lit
/// band is 1.00 by definition (SK-0702 §3).
pub const LAW_RATIOS: [f32; 3] = [0.78, 0.58, 0.36];

/// The gain law's normalisation target: G is authored
/// so that G x (measured raw maximum) = 0.85 (SK-0702
/// §2: G = 0.85 / measured sub-light maximum).
pub const GAIN_TARGET: f32 = 0.85;

/// One cel material: a name and its linear base colour.
/// The per-material base colours of the frozen spec;
/// the fixture route authors its subjects from these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelMaterial {
    pub name: String,
    /// Linear RGB base colour, 0..=1 per channel.
    pub base: [f32; 3],
}

/// The frozen cel spec (the `cel` block of a
/// `cel-spec/1` file). Field-for-field the uniform
/// extension of `shaders/cel.glsl`: cel0/cel1/cel2 in
/// [`CelSpec::uniforms`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelSpec {
    /// Master gate: false (or the spec's absence)
    /// reproduces the pre-cel shading exactly — the V2
    /// surface-states identity pattern.
    pub enabled: bool,
    /// Band count per material: 2, 3, or 4 (3 = the
    /// law's default).
    pub steps: u32,
    /// Terminator thresholds t1..t3 in normalised
    /// post-gain space; only the first `steps - 1`
    /// entries are read.
    pub thresholds: [f32; 3],
    /// Normalisation gain G (see [`GAIN_TARGET`]).
    pub gain: f32,
    /// The measured raw diffuse-factor maximum the gain
    /// was derived from, stated as data (the
    /// measurement discipline: an unmeasured ramp
    /// collapses to one band).
    pub raw_max: f32,
    /// Band ratios (mid, shadow, deep); lit is 1.00.
    pub ratios: [f32; 3],
    /// Banded-specular threshold on the lobe term;
    /// above 1.0 disables the spec band for any
    /// lobe <= 1 (specular absent, the law's other
    /// lawful state).
    pub spec_threshold: f32,
    /// Shadow-band hue rotation in degrees (the law's
    /// optional 5–10 toward blue/violet; 0 holds hue).
    pub shadow_hue_shift_deg: f32,
    /// Inverted-hull outline width in metres at vertex
    /// alpha 1 (Amendment A4 channel; the law's band is
    /// 0.4–1.0 % of subject height).
    pub outline_width_m: f32,
    /// Outline ink factor: retained for the spec's
    /// record of the A4 darkening convention (the hull
    /// ink colour below is the cel mode's flat ink;
    /// the factor documents the pre-cel relation
    /// ink = paint x factor for non-cel scenes).
    pub outline_ink_factor: f32,
    /// The cel mode's flat outline ink colour (linear
    /// RGB): ONE ink for the whole figure, so the
    /// value census counts materials x bands + 1.
    pub outline_color: [f32; 3],
    /// Per-material base colours, 1..=16 (the toon
    /// model's material-ID bound).
    pub materials: Vec<CelMaterial>,
    /// The elected register bound into this spec
    /// (programme Phase 2, Phase 1 residual 3): `None`
    /// for an unbound spec (the pre-binding form every
    /// existing spec carries); when present it must be
    /// `"cel"` — cel-spec/1 IS the cel register's law,
    /// and `validate()` refuses any other register by
    /// name. Binding is `crate::register_bind`.
    #[serde(default)]
    pub register: Option<String>,
}

impl Default for CelSpec {
    /// The law's default spec: enabled, 3 steps at the
    /// law thresholds, ratios of record, hue held,
    /// spec banded at 0.5, no materials. The gain pair
    /// is the identity measurement (raw_max 1.0,
    /// G = 0.85); a real fixture states its own
    /// measured pair.
    fn default() -> Self {
        CelSpec {
            enabled: true,
            steps: 3,
            thresholds: [0.12, 0.30, 0.0],
            gain: GAIN_TARGET,
            raw_max: 1.0,
            ratios: LAW_RATIOS,
            spec_threshold: 0.5,
            shadow_hue_shift_deg: 0.0,
            outline_width_m: 0.006,
            outline_ink_factor: 0.22,
            outline_color: [0.02, 0.02, 0.03],
            materials: Vec::new(),
            register: None,
        }
    }
}

impl CelSpec {
    /// The uniform rows of the family block extension
    /// (paramblocks.json, cel extension):
    /// cel0 = (enabled, gain, steps, spec threshold),
    /// cel1 = (t1, t2, t3, outline ink factor),
    /// cel2 = (ratio mid, ratio shadow, ratio deep,
    /// shadow hue shift degrees),
    /// cel3 = (outline ink colour rgb, reserved).
    /// cel3 is the one row beyond the design's named
    /// three: the spec's outline colour needs a slot
    /// of its own, because the A4 channel it might
    /// have ridden (the mesh push's base_color) is the
    /// body's albedo factor and cannot carry ink
    /// without tinting the body. The disabled spec
    /// uploads all-zero rows, so a scene without cel
    /// data carries the pre-cel block tail exactly.
    pub fn uniforms(&self) -> [[f32; 4]; 4] {
        if !self.enabled {
            return [[0.0; 4]; 4];
        }
        [
            [1.0, self.gain, self.steps as f32, self.spec_threshold],
            [
                self.thresholds[0],
                self.thresholds[1],
                self.thresholds[2],
                self.outline_ink_factor,
            ],
            [
                self.ratios[0],
                self.ratios[1],
                self.ratios[2],
                self.shadow_hue_shift_deg,
            ],
            [
                self.outline_color[0],
                self.outline_color[1],
                self.outline_color[2],
                0.0,
            ],
        ]
    }

    /// Range and law checks: every value lands in a
    /// shader uniform or a fixture, so an out-of-law
    /// spec is a typed error here, never a silent
    /// gradient. NaN fails every range test by
    /// construction (all comparisons are false).
    pub fn validate(&self) -> Result<(), RenderError> {
        let bad = |what: &str| RenderError::Document(format!("cel spec {what} out of range"));
        // The register binding (Phase 2): a bound spec
        // must elect cel — cel-spec/1 is cel law, and a
        // non-cel register bound into it is refused by
        // name (register law §2.3).
        if let Some(register) = &self.register {
            if register != "cel" {
                return Err(RenderError::Document(format!(
                    "REFUSED CelSpecRegisterMismatch: register {register}, key                      \"register\": cel-spec/1 is the cel register's law (SK-0702)"
                )));
            }
        }
        let law =
            law_thresholds(self.steps).ok_or_else(|| bad("steps (the law admits 2, 3, or 4)"))?;
        // Thresholds: the used prefix strictly
        // increasing inside (0, 1); the unused tail
        // exactly the law table's 0.0 sentinel.
        let used = (self.steps - 1) as usize;
        let mut prev = 0.0_f32;
        for (i, t) in self.thresholds.iter().enumerate() {
            if i < used {
                if !(0.0..1.0).contains(t) || *t <= prev {
                    return Err(bad("thresholds (strictly increasing in (0, 1))"));
                }
                prev = *t;
            } else if *t != law[i] {
                return Err(bad("thresholds (unused entries carry the law sentinel)"));
            }
        }
        // The gain discipline: G x raw_max = 0.85
        // within the stated tolerance, raw_max a real
        // measurement in (0, 1].
        if !(0.0..=1.0).contains(&self.raw_max) || self.raw_max <= 0.0 {
            return Err(bad("raw_max (a measured maximum in (0, 1])"));
        }
        if !self.gain.is_finite() || self.gain <= 0.0 {
            return Err(bad("gain (positive, finite)"));
        }
        if (self.gain * self.raw_max - GAIN_TARGET).abs() > 0.01 {
            return Err(bad("gain (G x raw_max must equal 0.85, the gain law)"));
        }
        // Ratios strictly decreasing inside (0, 1]:
        // mid > shadow > deep, or the bands are not
        // bands.
        let [mid, shadow, deep] = self.ratios;
        if !(0.0..=1.0).contains(&mid)
            || !(0.0..=1.0).contains(&shadow)
            || !(0.0..=1.0).contains(&deep)
            || !(mid > shadow && shadow > deep && deep > 0.0)
        {
            return Err(bad("ratios (mid > shadow > deep inside (0, 1])"));
        }
        if !(0.0..=2.0).contains(&self.spec_threshold) {
            return Err(bad("spec_threshold (0..=2; above 1 disables the band)"));
        }
        if !(-30.0..=30.0).contains(&self.shadow_hue_shift_deg) {
            return Err(bad("shadow_hue_shift_deg (-30..=30)"));
        }
        if !(0.0..=0.05).contains(&self.outline_width_m) {
            return Err(bad("outline_width_m (0..=0.05, the ToonSettings bound)"));
        }
        if !(0.0..=1.0).contains(&self.outline_ink_factor) {
            return Err(bad("outline_ink_factor (0..=1)"));
        }
        if self.outline_color.iter().any(|v| !(0.0..=1.0).contains(v)) {
            return Err(bad("outline_color (channels in 0..=1)"));
        }
        if self.materials.is_empty() || self.materials.len() > 16 {
            return Err(bad("materials (1..=16, the material-ID bound)"));
        }
        let mut names = std::collections::BTreeSet::new();
        for m in &self.materials {
            if m.name.is_empty() || !names.insert(m.name.as_str()) {
                return Err(bad("materials (names non-empty and unique)"));
            }
            if m.base.iter().any(|v| !(0.0..=1.0).contains(v)) {
                return Err(bad("materials (base channels in 0..=1)"));
            }
        }
        Ok(())
    }
}

/// CPU mirror of `cel_quantise` (cel.glsl): the band
/// index of a normalised term. Step semantics: u
/// exactly at a threshold takes the upper band.
pub fn quantise(u: f32, steps: u32, thresholds: [f32; 3]) -> usize {
    let mut band = usize::from(u >= thresholds[0]);
    if steps >= 3 {
        band += usize::from(u >= thresholds[1]);
    }
    if steps >= 4 {
        band += usize::from(u >= thresholds[2]);
    }
    band
}

/// CPU mirror of `cel_band_ratio` (cel.glsl).
pub fn band_ratio(band: usize, steps: u32, ratios: [f32; 3]) -> f32 {
    let si = steps as usize;
    if band >= si - 1 {
        return 1.0;
    }
    let from_top = (si - 1) - band;
    if si == 2 {
        return ratios[1];
    }
    match from_top {
        1 => {
            if si == 4 {
                ratios[0]
            } else {
                ratios[1]
            }
        }
        2 => {
            if si == 4 {
                ratios[1]
            } else {
                ratios[2]
            }
        }
        _ => ratios[2],
    }
}

/// RGB -> HSV, mirroring cel.glsl's
/// `cel_hsv_from_rgb` (the toon_world_calibrate
/// pattern).
pub fn hsv_from_rgb(c: [f32; 3]) -> [f32; 3] {
    let mx = c[0].max(c[1]).max(c[2]);
    let mn = c[0].min(c[1]).min(c[2]);
    let d = mx - mn;
    let mut h = 0.0_f32;
    if d > 1e-6 && mx > 1e-6 {
        if mx == c[0] {
            h = ((c[1] - c[2]) / d).rem_euclid(6.0);
        } else if mx == c[1] {
            h = (c[2] - c[0]) / d + 2.0;
        } else {
            h = (c[0] - c[1]) / d + 4.0;
        }
        h /= 6.0;
    }
    let s = if mx > 1e-6 { d / mx } else { 0.0 };
    [h, s, mx]
}

/// HSV -> RGB, mirroring cel.glsl's
/// `cel_rgb_from_hsv`.
pub fn rgb_from_hsv(hsv: [f32; 3]) -> [f32; 3] {
    let h6 = hsv[0] * 6.0;
    let cc = hsv[2] * hsv[1];
    let x = cc * (1.0 - (h6.rem_euclid(2.0) - 1.0).abs());
    let base = if h6 < 1.0 {
        [cc, x, 0.0]
    } else if h6 < 2.0 {
        [x, cc, 0.0]
    } else if h6 < 3.0 {
        [0.0, cc, x]
    } else if h6 < 4.0 {
        [0.0, x, cc]
    } else if h6 < 5.0 {
        [x, 0.0, cc]
    } else {
        [cc, 0.0, x]
    };
    let m = hsv[2] - cc;
    [base[0] + m, base[1] + m, base[2] + m]
}

/// CPU mirror of `cel_band_colour` (cel.glsl): base x
/// ratio, hue held except the shadow bands' authored
/// rotation.
pub fn band_colour(base: [f32; 3], band: usize, spec: &CelSpec) -> [f32; 3] {
    let ratio = band_ratio(band, spec.steps, spec.ratios);
    let mut c = [base[0] * ratio, base[1] * ratio, base[2] * ratio];
    let lit = band >= (spec.steps as usize - 1);
    if !lit && spec.shadow_hue_shift_deg != 0.0 {
        let mut hsv = hsv_from_rgb(c);
        hsv[0] = (hsv[0] + spec.shadow_hue_shift_deg / 360.0).rem_euclid(1.0);
        c = rgb_from_hsv(hsv);
    }
    c
}

/// CPU mirror of `cel_rim_band` (cel.glsl).
pub fn rim_band(ndv: f32, size: f32) -> f32 {
    let fres = 1.0 - ndv.clamp(0.0, 1.0);
    if fres >= 1.0 - size { 1.0 } else { 0.0 }
}

/// CPU mirror of `cel_spec_band` (cel.glsl).
pub fn spec_band(lobe: f32, threshold: f32) -> f32 {
    if lobe >= threshold { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> CelSpec {
        CelSpec {
            materials: vec![
                CelMaterial {
                    name: "skin".to_string(),
                    base: [0.92, 0.72, 0.58],
                },
                CelMaterial {
                    name: "hair".to_string(),
                    base: [0.25, 0.16, 0.35],
                },
            ],
            ..CelSpec::default()
        }
    }

    // -- validation half --------------------------------

    #[test]
    fn law_tables_are_the_measured_ones() {
        assert_eq!(law_thresholds(2), Some([0.18, 0.0, 0.0]));
        assert_eq!(law_thresholds(3), Some([0.12, 0.30, 0.0]));
        assert_eq!(law_thresholds(4), Some([0.12, 0.22, 0.38]));
        assert_eq!(law_thresholds(1), None);
        assert_eq!(law_thresholds(5), None);
        assert_eq!(LAW_RATIOS, [0.78, 0.58, 0.36]);
    }

    #[test]
    fn default_spec_with_materials_validates() {
        assert!(spec().validate().is_ok());
        for steps in [2, 3, 4] {
            let s = CelSpec {
                steps,
                thresholds: law_thresholds(steps).unwrap(),
                ..spec()
            };
            assert!(s.validate().is_ok(), "steps {steps}");
        }
    }

    #[test]
    fn quantise_walks_the_law_tables() {
        // 3-step default: deep < 0.12 <= shadow < 0.30 <= lit.
        let t3 = law_thresholds(3).unwrap();
        assert_eq!(quantise(0.0, 3, t3), 0);
        assert_eq!(quantise(0.119, 3, t3), 0);
        assert_eq!(quantise(0.12, 3, t3), 1, "at threshold = upper band");
        assert_eq!(quantise(0.299, 3, t3), 1);
        assert_eq!(quantise(0.30, 3, t3), 2);
        assert_eq!(quantise(1.0, 3, t3), 2);
        // 2-step and 4-step tables.
        let t2 = law_thresholds(2).unwrap();
        assert_eq!(quantise(0.179, 2, t2), 0);
        assert_eq!(quantise(0.18, 2, t2), 1);
        let t4 = law_thresholds(4).unwrap();
        assert_eq!(quantise(0.21, 4, t4), 1);
        assert_eq!(quantise(0.22, 4, t4), 2);
        assert_eq!(quantise(0.38, 4, t4), 3);
    }

    #[test]
    fn band_ratios_match_the_law_per_step_count() {
        // (steps, band) -> ratio, read off the SK-0702 tables.
        assert_eq!(band_ratio(0, 2, LAW_RATIOS), 0.58);
        assert_eq!(band_ratio(1, 2, LAW_RATIOS), 1.0);
        assert_eq!(band_ratio(0, 3, LAW_RATIOS), 0.36);
        assert_eq!(band_ratio(1, 3, LAW_RATIOS), 0.58);
        assert_eq!(band_ratio(2, 3, LAW_RATIOS), 1.0);
        assert_eq!(band_ratio(0, 4, LAW_RATIOS), 0.36);
        assert_eq!(band_ratio(1, 4, LAW_RATIOS), 0.58);
        assert_eq!(band_ratio(2, 4, LAW_RATIOS), 0.78);
        assert_eq!(band_ratio(3, 4, LAW_RATIOS), 1.0);
    }

    #[test]
    fn band_colour_scales_value_and_holds_hue_at_zero_shift() {
        let s = spec();
        let base = [0.92, 0.72, 0.58];
        assert_eq!(band_colour(base, 2, &s), base, "lit band is the base");
        let deep = band_colour(base, 0, &s);
        for i in 0..3 {
            assert!((deep[i] - base[i] * 0.36).abs() < 1e-7);
        }
        // Hue held: HSV hue of every band equals the base's.
        let h0 = hsv_from_rgb(base)[0];
        for band in 0..3 {
            let hb = hsv_from_rgb(band_colour(base, band, &s))[0];
            assert!((hb - h0).abs() < 1e-5, "band {band} hue {hb} vs {h0}");
        }
    }

    #[test]
    fn shadow_hue_rotation_moves_shadow_bands_only_and_keeps_value() {
        let mut s = spec();
        s.shadow_hue_shift_deg = -8.0;
        let base = [0.92, 0.72, 0.58];
        assert_eq!(band_colour(base, 2, &s), base, "lit band never rotates");
        let shadow = band_colour(base, 1, &s);
        let h_base = hsv_from_rgb([base[0] * 0.58, base[1] * 0.58, base[2] * 0.58])[0];
        let h_shadow = hsv_from_rgb(shadow)[0];
        let turned = (h_shadow - h_base).rem_euclid(1.0);
        assert!(
            (turned - (1.0 - 8.0 / 360.0)).abs() < 1e-4,
            "shadow hue turned {turned}"
        );
        // Value (max channel) is the ratio's, rotation or not.
        assert!((shadow.iter().cloned().fold(0.0_f32, f32::max) - base[0] * 0.58).abs() < 1e-5);
    }

    #[test]
    fn rim_and_spec_bands_are_hard() {
        assert_eq!(rim_band(1.0, 0.3), 0.0, "facing the camera: no rim");
        // The band occupies ndv <= size (the Fresnel
        // range's outer `size` fraction).
        assert_eq!(rim_band(0.29, 0.3), 1.0);
        assert_eq!(rim_band(0.31, 0.3), 0.0);
        // Size 0: step(1, fres) fires only at the exact
        // silhouette point (fres == 1, a measure-zero
        // set), exactly the GLSL semantics.
        assert_eq!(rim_band(0.5, 0.0), 0.0);
        assert_eq!(rim_band(0.0, 0.0), 1.0);
        assert_eq!(spec_band(0.49, 0.5), 0.0);
        assert_eq!(spec_band(0.5, 0.5), 1.0, "at threshold = band on");
        assert_eq!(spec_band(1.0, 1.5), 0.0, "threshold > 1 disables");
    }

    #[test]
    fn disabled_spec_uploads_zero_rows() {
        let mut s = spec();
        assert_ne!(s.uniforms(), [[0.0; 4]; 4]);
        s.enabled = false;
        assert_eq!(s.uniforms(), [[0.0; 4]; 4], "disabled = pre-cel block tail");
        // The enabled rows carry the spec field-for-field.
        let rows = spec().uniforms();
        assert_eq!(rows[0], [1.0, GAIN_TARGET, 3.0, 0.5]);
        assert_eq!(rows[3][..3], [0.02, 0.02, 0.03]);
    }

    #[test]
    fn spec_round_trips_through_json() {
        let s = spec();
        let text = serde_json::to_string(&s).unwrap();
        let back: CelSpec = serde_json::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    // -- adversarial half -------------------------------

    #[test]
    fn out_of_law_steps_are_typed_errors() {
        for steps in [0, 1, 5, 17] {
            let s = CelSpec { steps, ..spec() };
            assert!(s.validate().is_err(), "steps {steps}");
        }
    }

    #[test]
    fn non_increasing_or_out_of_space_thresholds_are_typed_errors() {
        for thresholds in [
            [0.30, 0.12, 0.0], // decreasing
            [0.12, 0.12, 0.0], // equal is not increasing
            [0.0, 0.30, 0.0],  // 0 is outside (0, 1) for a used entry
            [0.12, 1.0, 0.0],  // 1 is outside (0, 1)
            [0.12, 0.30, 0.5], // unused tail must carry the sentinel
            [f32::NAN, 0.30, 0.0],
        ] {
            let s = CelSpec {
                thresholds,
                ..spec()
            };
            assert!(s.validate().is_err(), "thresholds {thresholds:?}");
        }
    }

    #[test]
    fn gain_off_the_law_is_a_typed_error() {
        // G x raw_max must equal 0.85: an unmeasured or
        // hand-tuned gain collapses the ramp, so it
        // refuses at authoring time.
        for (gain, raw_max) in [
            (3.7, 1.0),
            (0.85, 0.5),
            (0.0, 0.23),
            (-1.0, 0.23),
            (0.85, 0.0),
        ] {
            let s = CelSpec {
                gain,
                raw_max,
                ..spec()
            };
            assert!(s.validate().is_err(), "gain {gain} raw_max {raw_max}");
        }
        // The intake rig's own pair (G = 3.7 at raw max
        // 0.231) validates: 3.7 x 0.231 = 0.8547, within
        // the 0.01 tolerance of 0.85.
        let s = CelSpec {
            gain: 3.7,
            raw_max: 0.231,
            ..spec()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn unordered_ratios_and_bad_materials_are_typed_errors() {
        let s = CelSpec {
            ratios: [0.58, 0.78, 0.36],
            ..spec()
        };
        assert!(s.validate().is_err(), "mid must exceed shadow");
        let s = CelSpec {
            ratios: [0.78, 0.58, 0.0],
            ..spec()
        };
        assert!(s.validate().is_err(), "deep must be positive");
        let mut s = spec();
        s.materials.clear();
        assert!(s.validate().is_err(), "no materials");
        let mut s = spec();
        s.materials.push(CelMaterial {
            name: "skin".to_string(),
            base: [0.1, 0.1, 0.1],
        });
        assert!(s.validate().is_err(), "duplicate material name");
        let mut s = spec();
        s.materials[0].base = [1.2, 0.0, 0.0];
        assert!(s.validate().is_err(), "base channel above 1");
        let mut s = spec();
        s.materials[0].base = [f32::NAN, 0.0, 0.0];
        assert!(s.validate().is_err(), "NaN base");
    }
}
