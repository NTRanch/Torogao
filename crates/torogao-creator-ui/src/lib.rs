//! The creator screen's state: a profile document being
//! edited, its filled record, and everything the Slint
//! surface binds to (DESIGN §4). Every edit re-fills the
//! record through `torogao_creator::fill_profile` — the
//! schema is the law, the controls are views; a refused
//! edit leaves the state untouched and surfaces the
//! refusal as the status line.
//!
//! Previews are real emissions: the sprite preview is the
//! E3 still, the Live2D preview is the emitted puppet
//! rendered by the estate evaluator, and the 3D medium
//! has no on-device preview (its row queues a bake intent
//! and says so). Cel and micro-loop are v1.1 gaps, named
//! in their rows — never silently absent.

use serde_json::{Value, json};
use torogao_creator::catalogue::{
    BODY_PARAMS, BodyParamKind, EMITTERS, FACE_PARAMS, HAIR_LENGTH_DEFAULT,
};
use torogao_creator::{fill_profile, live2d::emit_live2d, sprite::emit_sprite};
use torogao_mobile_rig::schema::CharacterRecord;

slint::include_modules!();

/// The screen state over one profile under edit.
pub struct CreatorUiState {
    profile: Value,
    record: CharacterRecord,
    defaults: CharacterRecord,
}

impl CreatorUiState {
    /// Open a profile document as the editing state.
    ///
    /// # Errors
    /// The fill's refusals, verbatim.
    pub fn new(profile: &Value) -> Result<Self, Vec<String>> {
        let record = fill_profile(profile)?;
        let defaults = fill_profile(&json!({
            "id": "defaults",
            "display_name": "defaults",
            "updated_at": "2026-01-01T00:00:00Z",
        }))
        .expect("the all-default profile always fills");
        Ok(Self {
            profile: profile.clone(),
            record,
            defaults,
        })
    }

    /// The filled record the screen is bound to.
    pub fn record(&self) -> &CharacterRecord {
        &self.record
    }

    /// Short record hash for the header line.
    pub fn record_hash_short(&self) -> String {
        self.record.sha256()[..12].to_string()
    }

    /// The window title line: the character's name + id.
    pub fn title(&self) -> String {
        format!("{} — Creator", self.record.name)
    }

    fn section_json<T: serde::Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap_or(Value::Null)
    }

    /// Part rows for the part list (DESIGN §4: variant name
    /// + a default badge when the part is untouched).
    pub fn part_rows(&self) -> Vec<PartRow> {
        let rec = &self.record;
        let def = &self.defaults;
        let creator = rec.creator.as_ref().expect("creator record");
        let dcreator = def.creator.as_ref().expect("creator record");
        let parts = &creator.parts;
        let dparts = &dcreator.parts;
        let row = |name: &str, variant: String, is_default: bool| PartRow {
            name: name.into(),
            variant: variant.into(),
            is_default,
        };
        vec![
            row(
                "Hair",
                format!(
                    "{} · len {:.2}",
                    rec.body_params.hair_style, parts.hair_length
                ),
                rec.body_params.hair_style == def.body_params.hair_style
                    && parts.hair_length == dparts.hair_length
                    && parts.hair_colour == dparts.hair_colour,
            ),
            row(
                "Face",
                if Self::section_json(&rec.face_params) == Self::section_json(&def.face_params) {
                    "default geometry".to_string()
                } else {
                    "edited geometry".to_string()
                },
                Self::section_json(&rec.face_params) == Self::section_json(&def.face_params),
            ),
            row(
                "Eyes",
                format!("iris {}", parts.iris_colour),
                parts.iris_colour == dparts.iris_colour,
            ),
            row(
                "Body",
                format!("height {:.2}", parts.body_pb.height_scale),
                Self::section_json(&parts.body_pb) == Self::section_json(&dparts.body_pb),
            ),
            row(
                "Outfit",
                match &parts.outfit.full {
                    Some(full) => full.clone(),
                    None => format!(
                        "{} / {} / {}",
                        parts.outfit.top, parts.outfit.bottom, parts.outfit.footwear
                    ),
                },
                Self::section_json(&parts.outfit) == Self::section_json(&dparts.outfit),
            ),
            row(
                "Palette",
                parts.palette.primary.clone(),
                Self::section_json(&parts.palette) == Self::section_json(&dparts.palette),
            ),
            row(
                "Expressions",
                {
                    let names: Vec<&str> = rec
                        .expressions
                        .iter()
                        .filter(|e| e.weight > 0.0)
                        .map(|e| e.name.as_str())
                        .collect();
                    if names.is_empty() {
                        "neutral".to_string()
                    } else {
                        names.join(", ")
                    }
                },
                Self::section_json(&rec.expressions) == Self::section_json(&def.expressions),
            ),
        ]
    }

    /// Parameter rows for the sheet: the 20-field body
    /// block, hair length, and the face geometry block.
    /// Slider values are normalised 0..=1 over each
    /// field's catalogue range; the range itself is
    /// printed beside the slider (DESIGN §4).
    pub fn param_rows(&self) -> Vec<ParamRow> {
        let creator = self.record.creator.as_ref().expect("creator record");
        let body = Self::section_json(&creator.parts.body_pb);
        let mut rows = Vec::new();
        for param in BODY_PARAMS {
            let value = body
                .get(param.name)
                .and_then(Value::as_f64)
                .unwrap_or(param.default_pb);
            let range_label = match param.kind {
                BodyParamKind::Cm { min_cm, max_cm, .. } => format!("{min_cm:.1}–{max_cm:.1} cm"),
                BodyParamKind::Unit => "0–1".to_string(),
            };
            rows.push(ParamRow {
                id: format!("body.{}", param.name).into(),
                label: param.name.replace('_', " ").into(),
                value: value as f32,
                range_label: range_label.into(),
                is_default: (value - param.default_pb).abs() < 1e-9,
            });
        }
        rows.push(ParamRow {
            id: "hair.length".into(),
            label: "hair length".into(),
            value: creator.parts.hair_length as f32,
            range_label: "0–1".into(),
            is_default: (creator.parts.hair_length - HAIR_LENGTH_DEFAULT).abs() < 1e-9,
        });
        let face = Self::section_json(&self.record.face_params);
        for param in FACE_PARAMS {
            let metres = face
                .get(param.name)
                .and_then(Value::as_f64)
                .unwrap_or(param.default_m);
            let normalised = (metres - param.min_m) / (param.max_m - param.min_m);
            rows.push(ParamRow {
                id: format!("face.{}", param.name).into(),
                label: param.name.replace('_', " ").into(),
                value: normalised as f32,
                range_label: format!("{:.3}–{:.3} m", param.min_m, param.max_m).into(),
                is_default: (metres - param.default_m).abs() < 1e-9,
            });
        }
        rows
    }

    /// Medium rows for the switcher/export sheet, from
    /// the catalogue's emitter table plus each medium's
    /// v1 status on this record.
    pub fn medium_rows(&self) -> Vec<MediumRow> {
        EMITTERS
            .iter()
            .map(|def| {
                let (status, detail) = match def.id {
                    "vrm_glb" => (
                        "bake intent",
                        "GLB bake (desktop/primo, CPU Blender); no on-device 3D viewport",
                    ),
                    "live2d" => (
                        "ready · deterministic",
                        "INP1 puppet; loader-validated at emission",
                    ),
                    "sprite" => (
                        "ready · deterministic",
                        "still + idle sheet + expression sheet (PNG)",
                    ),
                    "cel" => ("v1.1 gap", "held-cel composite is v1.1 (DESIGN §2)"),
                    _ => (
                        "v1.1 gap",
                        "micro-loop set is v1.1; the sprite idle sheet is its v1 source",
                    ),
                };
                MediumRow {
                    id: def.id.into(),
                    label: def.name.into(),
                    cost_class: def.cost_class.into(),
                    status: status.into(),
                    detail: detail.into(),
                }
            })
            .collect()
    }

    /// The Rule 9 class caption under the viewport for a
    /// medium.
    pub fn class_caption(&self, medium: &str) -> String {
        match medium {
            "sprite" => "construction-class preview — the E3 sprite still, \
                         emitted from the record on this device"
                .to_string(),
            "live2d" => "construction-class preview — the E2 puppet, rendered \
                         by the estate evaluator from the emitted .inx"
                .to_string(),
            "vrm_glb" => "no on-device preview — the 3D bake is a queued intent \
                          (desktop/primo); the record is ready to bake"
                .to_string(),
            "cel" | "microloop" => "not in v1 (v1.1) — no preview, no emission".to_string(),
            _ => String::new(),
        }
    }

    /// Apply one parameter edit (normalised slider value)
    /// and re-fill. A validation refusal leaves the state
    /// untouched and returns the refusal.
    ///
    /// # Errors
    /// The fill's refusals, or a named unknown-param error.
    pub fn set_param(&mut self, id: &str, value01: f64) -> Result<(), Vec<String>> {
        let mut profile = self.profile.clone();
        let root = profile
            .as_object_mut()
            .ok_or_else(|| vec!["profile is not an object".to_string()])?;
        if let Some(name) = id.strip_prefix("body.") {
            let body = root
                .entry("body")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| vec!["profile body is not an object".to_string()])?;
            body.insert(name.to_string(), json!(value01));
        } else if id == "hair.length" {
            let hair = root
                .entry("hair")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| vec!["profile hair is not an object".to_string()])?;
            hair.insert("length".to_string(), json!(value01));
        } else if let Some(name) = id.strip_prefix("face.") {
            let param = FACE_PARAMS
                .iter()
                .find(|p| p.name == name)
                .ok_or_else(|| vec![format!("unknown face parameter {name:?}")])?;
            let metres = param.min_m + value01 * (param.max_m - param.min_m);
            let face = root
                .entry("face")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .ok_or_else(|| vec!["profile face is not an object".to_string()])?;
            face.insert(name.to_string(), json!(metres));
        } else {
            return Err(vec![format!("unknown parameter id {id:?}")]);
        }
        let record = fill_profile(&profile)?;
        self.profile = profile;
        self.record = record;
        Ok(())
    }

    /// The preview pixels for a medium (RGBA, row-major),
    /// when the medium previews on-device.
    pub fn preview_rgba(&self, medium: &str) -> Option<(Vec<u8>, u32, u32)> {
        match medium {
            "sprite" => {
                let emission = emit_sprite(&self.record).ok()?;
                let img = image::load_from_memory(&emission.still_png).ok()?;
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                Some((rgba.into_raw(), w, h))
            }
            "live2d" => {
                let emission = emit_live2d(&self.record).ok()?;
                let puppet = torogao_rig::load_inp(&emission.inx).ok()?;
                let evaluator = torogao_rig::Evaluator::new(puppet);
                let canvas = torogao_rig::render_frame(&evaluator, 480, 640, 0.92);
                Some((canvas.pixels, canvas.width as u32, canvas.height as u32))
            }
            _ => None,
        }
    }

    /// Emit a medium from the screen: returns the status
    /// line to show (an output hash for on-device media, a
    /// queued-intent line for the bake, a refusal for the
    /// v1.1 gaps).
    ///
    /// # Errors
    /// Named refusals (v1.1 gaps, emitter refusals).
    pub fn emit(&self, medium: &str) -> Result<String, Vec<String>> {
        match medium {
            "sprite" => {
                let emission = emit_sprite(&self.record)?;
                Ok(format!(
                    "sprite emitted · still {}",
                    &torogao_mobile_rig::schema::sha256_hex(&emission.still_png)[..12]
                ))
            }
            "live2d" => {
                let emission = emit_live2d(&self.record)?;
                Ok(format!(
                    "live2d emitted · puppet {}",
                    &torogao_mobile_rig::schema::sha256_hex(&emission.inx)[..12]
                ))
            }
            "vrm_glb" => Ok(
                "3D bake intent queued · the bake runs on desktop/primo from this record"
                    .to_string(),
            ),
            "cel" | "microloop" => Err(vec![format!(
                "{medium} is v1.1 — not emitted by this build (DESIGN §2)"
            )]),
            other => Err(vec![format!("unknown medium {other:?}")]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mira() -> CreatorUiState {
        CreatorUiState::new(&json!({
            "id": "mira-sample",
            "display_name": "Mira (sample — not a cast member)",
            "updated_at": "2026-11-28T00:00:00Z",
            "hair": {"style": "ponytail_high", "length": 0.7,
                     "colour": "#3f6fb5"},
            "face": {"iris_colour": "#1f8a70"},
            "body": {"bust_size": 0.52, "height_scale": 0.62,
                     "hips_width": 0.66},
            "palette": {"primary": "#7a4a56"},
        }))
        .expect("mira opens")
    }

    #[test]
    fn rows_cover_the_designs_lists() {
        let state = mira();
        assert_eq!(state.part_rows().len(), 7);
        // 20 body + hair length + the face block.
        assert_eq!(
            state.param_rows().len(),
            20 + 1 + torogao_creator::catalogue::FACE_PARAMS.len()
        );
        assert_eq!(state.medium_rows().len(), 5);
    }

    #[test]
    fn defaults_are_visible_state() {
        // Mira edited hair/body/palette: those rows must
        // NOT carry the badge; untouched rows must.
        let state = mira();
        let parts = state.part_rows();
        let badge = |name: &str| {
            parts
                .iter()
                .find(|p| p.name.as_str() == name)
                .unwrap()
                .is_default
        };
        assert!(!badge("Hair"));
        assert!(!badge("Body"));
        assert!(!badge("Palette"));
        assert!(badge("Outfit"));
        assert!(badge("Expressions"));
        // Per-parameter badges: bust_size edited, waist not.
        let params = state.param_rows();
        let pbadge = |id: &str| {
            params
                .iter()
                .find(|p| p.id.as_str() == id)
                .unwrap()
                .is_default
        };
        assert!(!pbadge("body.bust_size"));
        assert!(pbadge("body.waist_width"));
    }

    #[test]
    fn an_edit_moves_the_record_and_a_refusal_does_not() {
        let mut state = mira();
        let before = state.record().sha256();
        state
            .set_param("body.waist_width", 0.9)
            .expect("edit applies");
        assert_ne!(state.record().sha256(), before);
        // The schema is the law: an out-of-range slider
        // value (unrepresentable in the real control) is
        // refused by validation and changes nothing.
        let mid = state.record().sha256();
        assert!(state.set_param("body.waist_width", 1.5).is_err());
        assert_eq!(state.record().sha256(), mid);
    }

    #[test]
    fn previews_exist_exactly_where_the_design_allows() {
        let state = mira();
        assert!(state.preview_rgba("sprite").is_some());
        assert!(state.preview_rgba("live2d").is_some());
        // No on-device 3D viewport claim; v1.1 media none.
        assert!(state.preview_rgba("vrm_glb").is_none());
        assert!(state.preview_rgba("cel").is_none());
        assert!(state.preview_rgba("microloop").is_none());
    }

    #[test]
    fn emit_statuses_are_honest_per_medium() {
        let state = mira();
        assert!(state.emit("sprite").unwrap().contains("sprite emitted"));
        assert!(state.emit("live2d").unwrap().contains("live2d emitted"));
        assert!(state.emit("vrm_glb").unwrap().contains("intent queued"));
        assert!(state.emit("cel").is_err());
        assert!(state.emit("microloop").is_err());
    }
}
