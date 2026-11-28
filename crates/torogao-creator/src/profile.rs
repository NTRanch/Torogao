//! The fill: a partial creator document in, a filled
//! `torogao-character/1` record out.
//!
//! Defaults are total (DESIGN §1.1): any part may be
//! omitted, the catalogue default fills it, and the
//! *filled* record is what gets hashed — two documents
//! that differ only by an omitted-vs-explicit default fill
//! to the same record and the same hash. Validation
//! refuses, never clamps: an out-of-enum style, an
//! out-of-range parameter, a malformed colour, or an
//! expression combination that overdrives a morph is a
//! named problem, and fill returns every problem it found.
//!
//! The input document is the creator-facing shape (the
//! prototype's, hardened): `hair`, `face`, `body`,
//! `outfit`, `palette`, `expressions`, `medium` sections
//! over the record's identity fields. Sections the creator
//! does not own (`identity_lock`, `prompt_identity`,
//! `rig`, `art`) pass through untouched — the creator
//! edits appearance; it does not mint identity (DESIGN §3).

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use torogao_mobile_rig::morphs::MORPH_MECHANISMS;
use torogao_mobile_rig::params::{BodyParams, FaceParams, HAIR_STYLES};
use torogao_mobile_rig::schema::{
    CharacterRecord, CreatorBodyPb, CreatorMediumSelection, CreatorOutfitSlots, CreatorPalette,
    CreatorParts, CreatorSection, ExpressionSetting, IdentityLock, LockStatus, OutfitRef,
    SCHEMA_ID,
};

use crate::catalogue::{
    BODY_PARAMS, CATALOGUE_VERSION, FACE_PARAMS, HAIR_ACCESSORY_DEFAULT, HAIR_LENGTH_DEFAULT,
    PALETTE_SLOTS, SKIN_ROW_DEFAULT, SKIN_ROWS, catalogue_sha256, emitter, expression,
};
use crate::garments::{
    OUTFIT_DEFAULT_BOTTOM, OUTFIT_DEFAULT_FOOTWEAR, OUTFIT_DEFAULT_TOP, garment,
};

/// The maximum morph weight a filled record may carry
/// (the record layer's expression bound).
const MORPH_WEIGHT_MAX: f64 = 2.0;
/// The maximum weight on one creator expression.
const EXPRESSION_WEIGHT_MAX: f64 = 2.0;

/// Fill a partial creator document into a complete,
/// validated character record.
///
/// # Errors
/// Returns every problem found (unknown parts, refused
/// values, malformed passthrough sections, and the record
/// layer's own validation problems) when the document
/// cannot be filled as stated. Nothing is clamped.
pub fn fill_profile(raw: &Value) -> Result<CharacterRecord, Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let Some(root) = raw.as_object() else {
        return Err(vec!["profile document is not a JSON object".to_string()]);
    };
    let id = string_field(root, "id", "", &mut problems).to_string();
    if id.is_empty() {
        problems.push("id: required non-empty string".to_string());
    }
    let name = match root.get("name").or_else(|| root.get("display_name")) {
        Some(v) => v.as_str().unwrap_or_default().to_string(),
        None => id.clone(),
    };

    let palette = fill_palette(root, &mut problems);
    let parts = fill_parts(root, &palette, &mut problems);
    let face_params = fill_face(root, &mut problems);
    let expressions = fill_expressions(root, &mut problems);
    let medium = fill_medium(root, &mut problems);

    let hair_style = root
        .get("hair")
        .and_then(Value::as_object)
        .and_then(|h| h.get("style"))
        .and_then(Value::as_str)
        .unwrap_or("waves")
        .to_string();

    let mut record = CharacterRecord {
        schema: SCHEMA_ID.to_string(),
        id,
        name,
        identity_lock: passthrough(root, "identity_lock", &mut problems).unwrap_or_else(|| {
            IdentityLock {
                status: LockStatus::Unlocked,
                refs: Vec::new(),
                proportions: None,
                locked_by: None,
                locked_at: None,
                source: String::new(),
            }
        }),
        prompt_identity: passthrough(root, "prompt_identity", &mut problems).unwrap_or_default(),
        body_params: BodyParams {
            hair_style,
            ..BodyParams::default()
        },
        face_params,
        expressions,
        outfit: OutfitRef {
            spec_ref: outfit_spec_ref(root, &parts.outfit),
        },
        rig: passthrough(root, "rig", &mut problems).unwrap_or_default(),
        art: passthrough(root, "art", &mut problems).unwrap_or_default(),
        creator: Some(CreatorSection {
            catalogue_sha256: catalogue_sha256(),
            catalogue_version: CATALOGUE_VERSION.to_string(),
            medium,
            parts,
        }),
        revision: root.get("revision").and_then(Value::as_u64).unwrap_or(1),
        updated_at: root
            .get("updated_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    };
    problems.extend(record.validate());
    dedupe(&mut problems);
    if problems.is_empty() {
        Ok(record)
    } else {
        // Keep the record out of callers' hands on refusal:
        // a refused fill publishes nothing.
        record.creator = None;
        Err(problems)
    }
}

/// Deserialise a passthrough section. Absent is fine
/// (`None`); present-but-malformed is a named problem.
fn passthrough<T: DeserializeOwned>(
    root: &Map<String, Value>,
    key: &str,
    problems: &mut Vec<String>,
) -> Option<T> {
    let value = root.get(key)?;
    match serde_json::from_value(value.clone()) {
        Ok(parsed) => Some(parsed),
        Err(e) => {
            problems.push(format!("{key}: malformed section ({e})"));
            None
        }
    }
}

fn dedupe(problems: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::new();
    problems.retain(|p| {
        if seen.contains(p) {
            false
        } else {
            seen.push(p.clone());
            true
        }
    });
}

fn string_field<'a>(
    obj: &'a Map<String, Value>,
    key: &str,
    default: &'a str,
    problems: &mut Vec<String>,
) -> &'a str {
    match obj.get(key) {
        None => default,
        Some(v) => match v.as_str() {
            Some(s) => s,
            None => {
                problems.push(format!("{key}: not a string: {v}"));
                default
            }
        },
    }
}

fn num_field(
    obj: &Map<String, Value>,
    key: &str,
    default: f64,
    lo: f64,
    hi: f64,
    where_: &str,
    problems: &mut Vec<String>,
) -> f64 {
    match obj.get(key) {
        None => default,
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() && (lo..=hi).contains(&n) => n,
            Some(n) => {
                problems.push(format!("{where_}: {n} outside range [{lo}, {hi}]"));
                default
            }
            None => {
                problems.push(format!("{where_}: not a number: {v}"));
                default
            }
        },
    }
}

fn hex_field(
    obj: &Map<String, Value>,
    key: &str,
    default: &str,
    where_: &str,
    problems: &mut Vec<String>,
) -> String {
    match obj.get(key) {
        None => default.to_string(),
        Some(v) => match v.as_str() {
            Some(s) if is_hex_colour(s) => s.to_lowercase(),
            _ => {
                problems.push(format!("{where_}: malformed colour {v} (want #rrggbb)"));
                default.to_string()
            }
        },
    }
}

fn is_hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn section(root: &Map<String, Value>, key: &str) -> Map<String, Value> {
    root.get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn fill_palette(root: &Map<String, Value>, problems: &mut Vec<String>) -> CreatorPalette {
    let src = section(root, "palette");
    let mut slot = |name: &str| {
        let default = PALETTE_SLOTS
            .iter()
            .find(|(s, _)| *s == name)
            .map(|(_, d)| *d)
            .unwrap_or("#000000");
        hex_field(&src, name, default, &format!("palette.{name}"), problems)
    };
    CreatorPalette {
        skin: slot("skin"),
        hair: slot("hair"),
        iris: slot("iris"),
        lip: slot("lip"),
        primary: slot("primary"),
        accent: slot("accent"),
    }
}

fn fill_parts(
    root: &Map<String, Value>,
    palette: &CreatorPalette,
    problems: &mut Vec<String>,
) -> CreatorParts {
    let hair = section(root, "hair");
    let style = string_field(&hair, "style", "waves", problems).to_string();
    if !HAIR_STYLES.contains(&style.as_str()) {
        problems.push(format!(
            "hair.style: {style:?} not in catalogue {HAIR_STYLES:?}"
        ));
    }
    let accessory = string_field(&hair, "accessory", HAIR_ACCESSORY_DEFAULT, problems).to_string();
    if accessory != HAIR_ACCESSORY_DEFAULT
        && garment(&accessory).map(|g| g.slot) != Some("accessory")
    {
        problems.push(format!(
            "hair.accessory: {accessory:?} is not a catalogue accessory id"
        ));
    }
    let face = section(root, "face");
    let skin_row = string_field(&face, "skin", SKIN_ROW_DEFAULT, problems).to_string();
    if !SKIN_ROWS.contains(&skin_row.as_str()) {
        problems.push(format!(
            "face.skin: {skin_row:?} is not a skin ramp row of record {SKIN_ROWS:?}"
        ));
    }
    CreatorParts {
        hair_length: num_field(
            &hair,
            "length",
            HAIR_LENGTH_DEFAULT,
            0.0,
            1.0,
            "hair.length",
            problems,
        ),
        hair_colour: hex_field(&hair, "colour", &palette.hair, "hair.colour", problems),
        hair_accessory: accessory,
        iris_colour: hex_field(
            &face,
            "iris_colour",
            &palette.iris,
            "face.iris_colour",
            problems,
        ),
        skin_row,
        palette: CreatorPalette {
            skin: palette.skin.clone(),
            hair: palette.hair.clone(),
            iris: palette.iris.clone(),
            lip: palette.lip.clone(),
            primary: palette.primary.clone(),
            accent: palette.accent.clone(),
        },
        body_pb: fill_body_pb(root, problems),
        outfit: fill_outfit(root, problems),
    }
}

fn fill_body_pb(root: &Map<String, Value>, problems: &mut Vec<String>) -> CreatorBodyPb {
    let src = section(root, "body");
    let mut get = |name: &str| {
        let default = BODY_PARAMS
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.default_pb)
            .unwrap_or(0.5);
        num_field(
            &src,
            name,
            default,
            0.0,
            1.0,
            &format!("body.{name}"),
            problems,
        )
    };
    CreatorBodyPb {
        hips_width: get("hips_width"),
        waist_width: get("waist_width"),
        glutes_size: get("glutes_size"),
        glutes_projection: get("glutes_projection"),
        thigh_girth: get("thigh_girth"),
        bust_size: get("bust_size"),
        bust_sag: get("bust_sag"),
        bust_spread: get("bust_spread"),
        bust_firmness: get("bust_firmness"),
        underbust: get("underbust"),
        belly: get("belly"),
        mons: get("mons"),
        nipple_diameter: get("nipple_diameter"),
        nipple_projection: get("nipple_projection"),
        areola_diameter: get("areola_diameter"),
        height_scale: get("height_scale"),
        softness_bust: get("softness_bust"),
        softness_glutes: get("softness_glutes"),
        softness_belly: get("softness_belly"),
        softness_thighs: get("softness_thighs"),
    }
}

fn outfit_slot(
    src: &Map<String, Value>,
    key: &str,
    default: &str,
    want_slot: &str,
    problems: &mut Vec<String>,
) -> String {
    let id = string_field(src, key, default, problems).to_string();
    match garment(&id) {
        Some(g) if g.slot == want_slot => id,
        Some(g) => {
            problems.push(format!(
                "outfit.{key}: {id:?} is a {:?} garment, not {want_slot:?}",
                g.slot
            ));
            default.to_string()
        }
        None => {
            problems.push(format!(
                "outfit.{key}: {id:?} is not in the garment catalogue"
            ));
            default.to_string()
        }
    }
}

fn fill_outfit(root: &Map<String, Value>, problems: &mut Vec<String>) -> CreatorOutfitSlots {
    let src = section(root, "outfit");
    let full = match src.get("full") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_str() {
            Some(id) => match garment(id) {
                Some(g) if g.slot == "full" => Some(id.to_string()),
                _ => {
                    problems.push(format!(
                        "outfit.full: {id:?} is not a full-set garment in the catalogue"
                    ));
                    None
                }
            },
            None => {
                problems.push(format!("outfit.full: not a string: {v}"));
                None
            }
        },
    };
    CreatorOutfitSlots {
        top: outfit_slot(&src, "top", OUTFIT_DEFAULT_TOP, "top", problems),
        bottom: outfit_slot(&src, "bottom", OUTFIT_DEFAULT_BOTTOM, "bottom", problems),
        footwear: outfit_slot(
            &src,
            "footwear",
            OUTFIT_DEFAULT_FOOTWEAR,
            "footwear",
            problems,
        ),
        full,
    }
}

fn outfit_spec_ref(root: &Map<String, Value>, slots: &CreatorOutfitSlots) -> String {
    if let Some(full) = &slots.full {
        if let Some(g) = garment(full) {
            if let Some(spec) = g.spec_ref {
                return spec.to_string();
            }
        }
    }
    root.get("outfit")
        .and_then(Value::as_object)
        .and_then(|o| o.get("spec_ref"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn fill_face(root: &Map<String, Value>, problems: &mut Vec<String>) -> FaceParams {
    let src = section(root, "face");
    let mut get = |name: &str| {
        let p = FACE_PARAMS.iter().find(|p| p.name == name);
        match p {
            Some(p) => num_field(
                &src,
                name,
                p.default_m,
                p.min_m,
                p.max_m,
                &format!("face.{name}"),
                problems,
            ),
            None => 0.0,
        }
    };
    FaceParams {
        eye_x: get("eye_x"),
        eye_z: get("eye_z"),
        mouth_z: get("mouth_z"),
        brow_z: get("brow_z"),
        iris_r: get("iris_r"),
        pupil_r: get("pupil_r"),
    }
}

fn fill_expressions(
    root: &Map<String, Value>,
    problems: &mut Vec<String>,
) -> Vec<ExpressionSetting> {
    let src = section(root, "expressions");
    let mut totals: Vec<(String, f64)> = Vec::new();
    for (name, value) in &src {
        let Some(def) = expression(name) else {
            problems.push(format!("expressions.{name}: not in the canonical set"));
            continue;
        };
        let weight = match value.as_f64() {
            Some(w) if w.is_finite() && (0.0..=EXPRESSION_WEIGHT_MAX).contains(&w) => w,
            _ => {
                problems.push(format!(
                    "expressions.{name}: weight {value} outside \
                     [0, {EXPRESSION_WEIGHT_MAX}]"
                ));
                continue;
            }
        };
        for (morph, coefficient) in def.morphs {
            let add = weight * coefficient;
            if let Some(slot) = totals.iter_mut().find(|(m, _)| m == morph) {
                slot.1 += add;
            } else {
                totals.push(((*morph).to_string(), add));
            }
        }
    }
    for (morph, total) in &totals {
        if *total > MORPH_WEIGHT_MAX {
            problems.push(format!(
                "expressions overdrive {morph}: composed weight {total} \
                 exceeds {MORPH_WEIGHT_MAX} (refused, not clamped)"
            ));
        }
    }
    // Emit in mechanism-table order so the filled record
    // is a pure function of the weights, not of input order.
    MORPH_MECHANISMS
        .iter()
        .filter_map(|m| {
            totals
                .iter()
                .find(|(name, total)| name == m.name && *total > 0.0)
                .map(|(_, total)| ExpressionSetting {
                    name: m.name.to_string(),
                    weight: *total,
                })
        })
        .collect()
}

fn fill_medium(root: &Map<String, Value>, problems: &mut Vec<String>) -> CreatorMediumSelection {
    let src = section(root, "medium");
    let default_emitter = string_field(&src, "default_emitter", "sprite", problems).to_string();
    if emitter(&default_emitter).is_none() {
        problems.push(format!(
            "medium.default_emitter: {default_emitter:?} is not an emitter"
        ));
    }
    let mut enabled: Vec<String> = Vec::new();
    match src.get("enabled") {
        None => {
            enabled = ["sprite", "vrm_glb", "microloop"]
                .iter()
                .map(|s| (*s).to_string())
                .collect();
        }
        Some(v) => match v.as_array() {
            Some(items) => {
                for item in items {
                    match item.as_str() {
                        Some(id) if emitter(id).is_some() => {
                            if !enabled.contains(&id.to_string()) {
                                enabled.push(id.to_string());
                            }
                        }
                        _ => problems.push(format!("medium.enabled: {item} is not an emitter id")),
                    }
                }
            }
            None => problems.push("medium.enabled: not an array".to_string()),
        },
    }
    if !enabled.contains(&default_emitter) {
        problems.push(format!(
            "medium.default_emitter: {default_emitter:?} is not in enabled {enabled:?}"
        ));
    }
    CreatorMediumSelection {
        default_emitter,
        enabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mira() -> Value {
        json!({
            "id": "mira-sample",
            "display_name": "Mira (sample — not a cast member)",
            "updated_at": "2026-11-28T00:00:00Z",
            "hair": {"style": "ponytail_high", "length": 0.7, "colour": "#3f6fb5"},
            "face": {"iris_colour": "#1f8a70"},
            "body": {"bust_size": 0.52, "height_scale": 0.62, "hips_width": 0.66},
            "palette": {"primary": "#7a4a56"},
        })
    }

    #[test]
    fn mira_fills_and_validates() {
        let rec = fill_profile(&mira()).expect("mira fills");
        assert_eq!(rec.id, "mira-sample");
        assert_eq!(rec.body_params.hair_style, "ponytail_high");
        let creator = rec.creator.as_ref().expect("creator section");
        assert_eq!(creator.parts.hair_colour, "#3f6fb5");
        assert_eq!(creator.parts.iris_colour, "#1f8a70");
        assert_eq!(creator.parts.body_pb.bust_size, 0.52);
        assert_eq!(creator.parts.palette.primary, "#7a4a56");
        assert_eq!(creator.catalogue_sha256, catalogue_sha256());
        assert!(rec.validate().is_empty());
    }

    #[test]
    fn omitted_and_explicit_defaults_hash_the_same() {
        // The design's totality gate: defaults are filled
        // before hashing, so spelling them out changes
        // nothing.
        let sparse = json!({"id": "same-girl", "updated_at": "t"});
        let explicit = json!({
            "id": "same-girl", "updated_at": "t",
            "hair": {"style": "waves", "length": 0.55,
                     "colour": "#cfc4de", "accessory": "none"},
            "face": {"eye_x": 0.0325, "eye_z": 1.578, "mouth_z": 1.514,
                     "brow_z": 1.604, "iris_r": 0.0062, "pupil_r": 0.003,
                     "iris_colour": "#a8111e", "skin": "skin_3"},
            "body": {"hips_width": 0.5676111280918122,
                     "waist_width": 0.40239147345225,
                     "bust_size": 0.4, "height_scale": 0.44},
            "outfit": {"top": "academy_blouse", "bottom": "academy_skirt",
                       "footwear": "loafers"},
            "medium": {"default_emitter": "sprite",
                       "enabled": ["sprite", "vrm_glb", "microloop"]},
        });
        let a = fill_profile(&sparse).expect("sparse fills");
        let b = fill_profile(&explicit).expect("explicit fills");
        assert_eq!(a.sha256(), b.sha256());
    }

    // ---- planted controls (verifier clause) ----

    #[test]
    fn an_unknown_hair_style_is_refused() {
        let bad = json!({"id": "x", "hair": {"style": "mohawk_x"}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("mohawk_x")),
            "{problems:?}"
        );
    }

    #[test]
    fn an_out_of_range_body_value_is_refused() {
        let bad = json!({"id": "x", "body": {"bust_size": 1.7}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("bust_size")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_malformed_colour_is_refused() {
        let bad = json!({"id": "x", "palette": {"hair": "blue-ish"}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("malformed")),
            "{problems:?}"
        );
    }

    #[test]
    fn an_unknown_expression_is_refused() {
        let bad = json!({"id": "x", "expressions": {"ecstatic": 1.0}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("ecstatic")),
            "{problems:?}"
        );
    }

    #[test]
    fn an_overdriving_combination_is_refused_not_clamped() {
        // happy at 2.0 drives Fac_Mth_Smile to 2.0;
        // embarrassed at 2.0 adds 1.0 more — the composed
        // 3.0 must refuse, not clamp to 2.0.
        let bad = json!({"id": "x",
                         "expressions": {"happy": 2.0, "embarrassed": 2.0}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("overdrive")),
            "{problems:?}"
        );
    }

    #[test]
    fn expressions_compose_onto_named_morphs() {
        let doc = json!({"id": "x", "expressions": {"happy": 1.0}});
        let rec = fill_profile(&doc).expect("fills");
        let smile = rec
            .expressions
            .iter()
            .find(|e| e.name == "Fac_Mth_Smile")
            .expect("smile morph set");
        assert_eq!(smile.weight, 1.0);
        let half = rec
            .expressions
            .iter()
            .find(|e| e.name == "Fac_Eye_HalfClose")
            .expect("half-close morph set");
        assert_eq!(half.weight, 0.6);
    }

    #[test]
    fn an_unknown_garment_is_refused() {
        let bad = json!({"id": "x", "outfit": {"top": "plaid_miniskirt"}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("plaid_miniskirt")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_wrong_slot_garment_is_refused() {
        let bad = json!({"id": "x", "outfit": {"top": "loafers"}});
        let problems = fill_profile(&bad).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("loafers")),
            "{problems:?}"
        );
    }
}
