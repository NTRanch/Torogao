//! The part catalogue — the "defaults for each part" layer
//! (DESIGN §1.1), as data.
//!
//! Every part a character is assembled from lives here with
//! its default, its variants, and its bounded parameters.
//! The ranges are of record, not invented: body cm ranges
//! from the canonical-base rung-6 parametric table
//! (`parametric_verify_rung6.py`, whose defaults come from
//! the rung-4b census), body defaults from
//! `base-template-v2/spec/spec-body-default.json`, face
//! ranges and defaults from the record crate's parameter
//! layer (`torogao_mobile_rig::params`), hair styles from
//! the fleet builder's style list. The catalogue is
//! versioned; its canonical SHA-256 is the pin a filled
//! record carries (`creator.catalogue_sha256`), so a
//! catalogue change is a new pin, never a silent change
//! under an existing character.

use serde_json::{Value, json};
use torogao_mobile_rig::schema::sha256_hex;

/// The catalogue version string records carry.
pub const CATALOGUE_VERSION: &str = "torogao-catalogue/1";

/// One body parameter's range of record. `Cm` fields are
/// 0..=1 normalised over a centimetre range; `Unit` fields
/// are unitless 0..=1 (the firmness key special case, the
/// D1 height scale, the softness layer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyParamKind {
    /// Normalised over `(min_cm, default_cm, max_cm)`.
    Cm {
        /// Range minimum, cm.
        min_cm: f64,
        /// The default's cm value (census/spec of record).
        default_cm: f64,
        /// Range maximum, cm.
        max_cm: f64,
    },
    /// Unitless 0..=1.
    Unit,
}

/// One field of the 20-field `pb_*` body block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyParam {
    /// Field name (the record's `CreatorBodyPb` field).
    pub name: &'static str,
    /// Range kind of record.
    pub kind: BodyParamKind,
    /// The default, as a normalised 0..=1 value
    /// (`spec-body-default.json`).
    pub default_pb: f64,
    /// Whether the v1 E1 bake consumes this field. Fields
    /// the bake does not consume are carried by the record
    /// and named in the bake sidecar as carried-only — the
    /// emitter never pretends a field moved geometry it did
    /// not touch.
    pub e1_consumed: bool,
}

/// Census-derived cm defaults (rung-4b census of record:
/// hips block-2 width, waist width, thigh ring-0 perimeter,
/// underbust width — metres × 100).
mod census {
    /// Hips default, cm.
    pub const HIPS_DEFAULT_CM: f64 = 35.676_111_280_918_12;
    /// Waist default, cm.
    pub const WAIST_DEFAULT_CM: f64 = 20.621_523_261_070_25;
    /// Thigh ring-0 perimeter default, cm.
    pub const THIGH_DEFAULT_CM: f64 = 53.401_912_354_512_85;
    /// Underbust default, cm.
    pub const UNDERBUST_DEFAULT_CM: f64 = 24.888_716_638_088_226;
}

/// The 20-field body block, in the spec's canonical order.
/// cm ranges are the rung-6 parametric table's; defaults
/// are `spec-body-default.json`'s.
pub const BODY_PARAMS: &[BodyParam] = &[
    BodyParam {
        name: "hips_width",
        kind: BodyParamKind::Cm {
            min_cm: 30.0,
            default_cm: census::HIPS_DEFAULT_CM,
            max_cm: 40.0,
        },
        default_pb: 0.567_611_128_091_812_2,
        e1_consumed: true,
    },
    BodyParam {
        name: "waist_width",
        kind: BodyParamKind::Cm {
            min_cm: 17.0,
            default_cm: census::WAIST_DEFAULT_CM,
            max_cm: 26.0,
        },
        default_pb: 0.402_391_473_452_25,
        e1_consumed: true,
    },
    BodyParam {
        name: "glutes_size",
        kind: BodyParamKind::Cm {
            min_cm: -1.5,
            default_cm: 0.0,
            max_cm: 3.0,
        },
        default_pb: 0.333_333_333_333_333_3,
        e1_consumed: true,
    },
    BodyParam {
        name: "glutes_projection",
        kind: BodyParamKind::Cm {
            min_cm: -1.0,
            default_cm: 0.0,
            max_cm: 3.5,
        },
        default_pb: 0.222_222_222_222_222_2,
        e1_consumed: true,
    },
    BodyParam {
        name: "thigh_girth",
        kind: BodyParamKind::Cm {
            min_cm: census::THIGH_DEFAULT_CM - 6.14,
            default_cm: census::THIGH_DEFAULT_CM,
            max_cm: census::THIGH_DEFAULT_CM + 10.86,
        },
        default_pb: 0.361_176_470_588_235_27,
        e1_consumed: true,
    },
    BodyParam {
        name: "bust_size",
        kind: BodyParamKind::Cm {
            min_cm: -3.0,
            default_cm: 0.0,
            max_cm: 4.5,
        },
        default_pb: 0.4,
        e1_consumed: true,
    },
    BodyParam {
        name: "bust_sag",
        kind: BodyParamKind::Cm {
            min_cm: -3.0,
            default_cm: 0.0,
            max_cm: 1.5,
        },
        default_pb: 0.666_666_666_666_666_6,
        e1_consumed: true,
    },
    BodyParam {
        name: "bust_spread",
        kind: BodyParamKind::Cm {
            min_cm: -2.0,
            default_cm: 0.0,
            max_cm: 2.5,
        },
        default_pb: 0.444_444_444_444_444_4,
        e1_consumed: true,
    },
    BodyParam {
        name: "bust_firmness",
        kind: BodyParamKind::Unit,
        default_pb: 0.5,
        e1_consumed: true,
    },
    BodyParam {
        name: "underbust",
        kind: BodyParamKind::Cm {
            min_cm: census::UNDERBUST_DEFAULT_CM - 2.0,
            default_cm: census::UNDERBUST_DEFAULT_CM,
            max_cm: census::UNDERBUST_DEFAULT_CM + 2.0,
        },
        default_pb: 0.5,
        e1_consumed: true,
    },
    BodyParam {
        name: "belly",
        kind: BodyParamKind::Cm {
            min_cm: -1.5,
            default_cm: 0.0,
            max_cm: 3.5,
        },
        default_pb: 0.3,
        e1_consumed: true,
    },
    BodyParam {
        name: "mons",
        kind: BodyParamKind::Cm {
            min_cm: -0.5,
            default_cm: 0.0,
            max_cm: 1.5,
        },
        default_pb: 0.25,
        e1_consumed: true,
    },
    BodyParam {
        name: "nipple_diameter",
        kind: BodyParamKind::Cm {
            min_cm: 0.6,
            default_cm: 1.0,
            max_cm: 1.6,
        },
        default_pb: 0.4,
        e1_consumed: true,
    },
    BodyParam {
        name: "nipple_projection",
        kind: BodyParamKind::Cm {
            min_cm: 0.2,
            default_cm: 0.5,
            max_cm: 1.2,
        },
        default_pb: 0.3,
        e1_consumed: true,
    },
    BodyParam {
        name: "areola_diameter",
        kind: BodyParamKind::Cm {
            min_cm: 2.0,
            default_cm: 3.2,
            max_cm: 5.0,
        },
        default_pb: 0.4,
        e1_consumed: true,
    },
    BodyParam {
        name: "height_scale",
        kind: BodyParamKind::Unit,
        default_pb: 0.44,
        e1_consumed: true,
    },
    BodyParam {
        name: "softness_bust",
        kind: BodyParamKind::Unit,
        default_pb: 0.5,
        e1_consumed: false,
    },
    BodyParam {
        name: "softness_glutes",
        kind: BodyParamKind::Unit,
        default_pb: 0.5,
        e1_consumed: false,
    },
    BodyParam {
        name: "softness_belly",
        kind: BodyParamKind::Unit,
        default_pb: 0.5,
        e1_consumed: false,
    },
    BodyParam {
        name: "softness_thighs",
        kind: BodyParamKind::Unit,
        default_pb: 0.5,
        e1_consumed: false,
    },
];

/// Look a body parameter up by field name.
pub fn body_param(name: &str) -> Option<&'static BodyParam> {
    BODY_PARAMS.iter().find(|p| p.name == name)
}

/// Resolve a body field's normalised value to centimetres.
/// `None` for unit fields (no cm meaning) and unknown names.
pub fn body_cm(name: &str, pb: f64) -> Option<f64> {
    match body_param(name)?.kind {
        BodyParamKind::Cm { min_cm, max_cm, .. } => Some(min_cm + pb * (max_cm - min_cm)),
        BodyParamKind::Unit => None,
    }
}

/// One face parameter's range of record (metres, raw
/// frame), mirroring the record crate's parameter layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceParam {
    /// Field name (the record's `FaceParams` field).
    pub name: &'static str,
    /// Range minimum, metres.
    pub min_m: f64,
    /// Range maximum, metres.
    pub max_m: f64,
    /// The default (the fleet party spec's face block).
    pub default_m: f64,
}

/// The face parameters, in the record's field order.
pub const FACE_PARAMS: &[FaceParam] = &[
    FaceParam {
        name: "eye_x",
        min_m: 0.026,
        max_m: 0.040,
        default_m: 0.0325,
    },
    FaceParam {
        name: "eye_z",
        min_m: 1.54,
        max_m: 1.62,
        default_m: 1.578,
    },
    FaceParam {
        name: "mouth_z",
        min_m: 1.47,
        max_m: 1.55,
        default_m: 1.514,
    },
    FaceParam {
        name: "brow_z",
        min_m: 1.57,
        max_m: 1.64,
        default_m: 1.604,
    },
    FaceParam {
        name: "iris_r",
        min_m: 0.004,
        max_m: 0.009,
        default_m: 0.0062,
    },
    FaceParam {
        name: "pupil_r",
        min_m: 0.0015,
        max_m: 0.005,
        default_m: 0.003,
    },
];

/// Hair defaults: style default is the builder's `waves`
/// (the record layer's default); length default 0.55.
pub const HAIR_LENGTH_DEFAULT: f64 = 0.55;
/// The hair accessory default: `none` is a real default.
pub const HAIR_ACCESSORY_DEFAULT: &str = "none";

/// Skin ramp rows of record. v1 carries the one row the
/// design names (`skin_3`, the material stack's default
/// row); new rows land by catalogue version, not by edit.
pub const SKIN_ROWS: &[&str] = &["skin_3"];
/// The default skin ramp row.
pub const SKIN_ROW_DEFAULT: &str = "skin_3";

/// The palette slots and their defaults of record
/// (slot, default `#rrggbb`). The hair default is the
/// canonical-base lock colour.
pub const PALETTE_SLOTS: &[(&str, &str)] = &[
    ("skin", "#f2c9a4"),
    ("hair", "#cfc4de"),
    ("iris", "#a8111e"),
    ("lip", "#c74343"),
    ("primary", "#7a76a8"),
    ("accent", "#14131c"),
];

/// One creator-level expression and the morphs that move
/// it. Rule 10: every morph named here exists in
/// `torogao_mobile_rig::morphs::MORPH_MECHANISMS` with its
/// mechanism stated — a test enforces it, so an expression
/// can never be settable on a name alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpressionDef {
    /// Creator-level expression name.
    pub name: &'static str,
    /// `(morph name, composition coefficient)` pairs. The
    /// filled record's morph weight is the expression
    /// weight × the coefficient, summed across expressions;
    /// coefficients are ≤ 1 so a single expression can
    /// never overdrive a morph past the record's 0..=2
    /// bound.
    pub morphs: &'static [(&'static str, f64)],
}

/// The canonical expression set (DESIGN §1.1).
pub const EXPRESSIONS: &[ExpressionDef] = &[
    ExpressionDef {
        name: "neutral",
        morphs: &[],
    },
    ExpressionDef {
        name: "happy",
        morphs: &[("Fac_Mth_Smile", 1.0), ("Fac_Eye_HalfClose", 0.6)],
    },
    ExpressionDef {
        name: "angry",
        morphs: &[("Fac_Ebr_Angry", 1.0), ("Fac_Eye_Angry", 0.8)],
    },
    ExpressionDef {
        name: "sad",
        morphs: &[("Fac_Ebr_Sad", 1.0), ("Fac_Eye_Sad", 0.8)],
    },
    ExpressionDef {
        name: "surprised",
        morphs: &[
            ("Fac_Ebr_Up", 1.0),
            ("Fac_Eye_L_Open", 0.7),
            ("Fac_Eye_R_Open", 0.7),
            ("Fac_Mth_Open", 0.8),
        ],
    },
    ExpressionDef {
        name: "fun",
        morphs: &[("Fac_Mth_Laugh", 1.0), ("Fac_Eye_HalfClose", 0.8)],
    },
    ExpressionDef {
        name: "annoyed",
        morphs: &[("Fac_Ebr_Down", 0.8), ("Fac_Mth_Triangle", 0.7)],
    },
    ExpressionDef {
        name: "worried",
        morphs: &[("Fac_Ebr_Sad", 0.7), ("Fac_Mth_Uu", 0.6)],
    },
    ExpressionDef {
        name: "embarrassed",
        morphs: &[("Fac_Eye_HalfClose", 0.5), ("Fac_Mth_Smile", 0.5)],
    },
    ExpressionDef {
        name: "determined",
        morphs: &[("Fac_Ebr_Down", 0.7), ("Fac_Mth_Ee", 0.8)],
    },
    ExpressionDef {
        name: "smug",
        morphs: &[("Fac_Mth_L_Up", 0.9), ("Fac_Eye_HalfClose", 0.4)],
    },
];

/// Look an expression definition up by name.
pub fn expression(name: &str) -> Option<&'static ExpressionDef> {
    EXPRESSIONS.iter().find(|e| e.name == name)
}

/// One emitter in the medium picker (DESIGN §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmitterDef {
    /// Emitter id (the record's medium selection names it).
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Cost class, in the design's words.
    pub cost_class: &'static str,
}

/// The medium picker. Every emitter here is deterministic
/// by the design's contract; a non-deterministic route
/// does not ship under the creator name.
pub const EMITTERS: &[EmitterDef] = &[
    EmitterDef {
        id: "vrm_glb",
        name: "3D rigged model (VRM-style)",
        cost_class: "desktop-local / primo-optional bake",
    },
    EmitterDef {
        id: "live2d",
        name: "Live2D-style 2D rig",
        cost_class: "phone-local (assembly)",
    },
    EmitterDef {
        id: "sprite",
        name: "Sprite / pixel-art sheet",
        cost_class: "phone-local",
    },
    EmitterDef {
        id: "cel",
        name: "Cel / held-cel composite",
        cost_class: "phone-local (compose)",
    },
    EmitterDef {
        id: "microloop",
        name: "GIF / micro-loop set",
        cost_class: "phone-local",
    },
];

/// Look an emitter up by id.
pub fn emitter(id: &str) -> Option<&'static EmitterDef> {
    EMITTERS.iter().find(|e| e.id == id)
}

/// One row of the per-part retopo route table (Tripo
/// adaptation ruling, Owner 2026-11-28 06:48 PT,
/// ADAPTATION A2): the route is chosen per part class and
/// recorded, never one global route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetopoRoute {
    /// Part class (`head`, `body`, `hair`, `hard_detail`,
    /// `small_detail`, `flat_garment`).
    pub part_class: &'static str,
    /// The route of record in v1.
    pub route_of_record: &'static str,
    /// That route's known defect, stated beside it.
    pub known_defect: &'static str,
    /// The route a generated part of this class takes when
    /// per-part regeneration lands through the intake gate
    /// (the A3 follow-on; reserved in v1, not built).
    pub intake_route: &'static str,
}

/// The retopo route table of record.
pub const RETOPO_ROUTES: &[RetopoRoute] = &[
    RetopoRoute {
        part_class: "head",
        route_of_record: "template chassis of record — no retopo (parametric bake)",
        known_defect: "face authoring is per-girl lane work (DESIGN G-8); \
                       the chassis face is the template's own",
        intake_route: "service-class retopo, chosen per part at generation time",
    },
    RetopoRoute {
        part_class: "body",
        route_of_record: "template chassis of record — no retopo (parametric bake)",
        known_defect: "the bake consumes the rung-6 parametric subset; \
                       softness fields are carried, not keyed, in v1",
        intake_route: "decimation with landmark preservation",
    },
    RetopoRoute {
        part_class: "hair",
        route_of_record: "template chassis of record — no retopo (parametric bake)",
        known_defect: "hair style geometry is the template's shell family; \
                       colour lands via the atlas channel only",
        intake_route: "per-part regeneration through the intake gate",
    },
    RetopoRoute {
        part_class: "hard_detail",
        route_of_record: "reserved — no generated parts enter in v1",
        known_defect: "service auto-baked normal maps graded 'not that good' \
                       in the source evaluation; re-bake in-house",
        intake_route: "full-poly generation + in-house normal bake (relief rule)",
    },
    RetopoRoute {
        part_class: "small_detail",
        route_of_record: "reserved — no generated parts enter in v1",
        known_defect: "decimation can collapse thin features; inspect at intake",
        intake_route: "decimation",
    },
    RetopoRoute {
        part_class: "flat_garment",
        route_of_record: "reserved — no generated parts enter in v1",
        known_defect: "none known for the route itself; surface detail must \
                       not be baked into geometry (relief-vs-surface rule)",
        intake_route: "direct low-poly generation; detail lives in texture",
    },
];

/// The catalogue as a JSON document — the artefact the
/// catalogue hash covers and a catalogue diff reviews.
pub fn catalogue_document() -> Value {
    let body: Vec<Value> = BODY_PARAMS
        .iter()
        .map(|p| {
            let kind = match p.kind {
                BodyParamKind::Cm {
                    min_cm,
                    default_cm,
                    max_cm,
                } => json!({"kind": "cm", "min_cm": min_cm,
                            "default_cm": default_cm, "max_cm": max_cm}),
                BodyParamKind::Unit => json!({"kind": "unit"}),
            };
            json!({"name": p.name, "range": kind,
                   "default_pb": p.default_pb, "e1_consumed": p.e1_consumed})
        })
        .collect();
    let face: Vec<Value> = FACE_PARAMS
        .iter()
        .map(|p| {
            json!({"name": p.name, "min_m": p.min_m,
                        "max_m": p.max_m, "default_m": p.default_m})
        })
        .collect();
    let expressions: Vec<Value> = EXPRESSIONS
        .iter()
        .map(|e| {
            let morphs: Vec<Value> = e
                .morphs
                .iter()
                .map(|(m, c)| json!({"morph": m, "coefficient": c}))
                .collect();
            json!({"name": e.name, "morphs": morphs})
        })
        .collect();
    let retopo: Vec<Value> = RETOPO_ROUTES
        .iter()
        .map(|r| {
            json!({"part_class": r.part_class,
                        "route_of_record": r.route_of_record,
                        "known_defect": r.known_defect,
                        "intake_route": r.intake_route})
        })
        .collect();
    json!({
        "catalogue": CATALOGUE_VERSION,
        "hair": {
            "styles": torogao_mobile_rig::params::HAIR_STYLES,
            "style_default": "waves",
            "length_default": HAIR_LENGTH_DEFAULT,
            "accessory_default": HAIR_ACCESSORY_DEFAULT,
        },
        "face": face,
        "skin_rows": SKIN_ROWS,
        "body": body,
        "palette": PALETTE_SLOTS.iter()
            .map(|(slot, hex)| json!({"slot": slot, "default": hex}))
            .collect::<Vec<_>>(),
        "expressions": expressions,
        "emitters": EMITTERS.iter()
            .map(|e| json!({"id": e.id, "name": e.name,
                            "cost_class": e.cost_class}))
            .collect::<Vec<_>>(),
        "garments": crate::garments::garments_document(),
        "retopo_routes": retopo,
    })
}

/// Canonical bytes of the catalogue document (sorted-key
/// compact JSON — the estate convention).
pub fn catalogue_bytes() -> Vec<u8> {
    serde_json::to_vec(&catalogue_document()).unwrap_or_default()
}

/// The catalogue pin: SHA-256 of the canonical bytes.
pub fn catalogue_sha256() -> String {
    sha256_hex(&catalogue_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use torogao_mobile_rig::morphs;
    use torogao_mobile_rig::params::{FaceParams, HAIR_STYLES};

    #[test]
    fn the_catalogue_hash_is_stable() {
        assert_eq!(catalogue_sha256(), catalogue_sha256());
        assert_eq!(catalogue_sha256().len(), 64);
    }

    #[test]
    fn body_defaults_match_the_spec_of_record() {
        // The two sources of record must agree: each cm
        // field's default_pb is its default_cm normalised
        // over its own range (spec-body-default.json vs the
        // rung-6 table + rung-4b census).
        for p in BODY_PARAMS {
            if let BodyParamKind::Cm {
                min_cm,
                default_cm,
                max_cm,
            } = p.kind
            {
                let normalised = (default_cm - min_cm) / (max_cm - min_cm);
                assert!(
                    (normalised - p.default_pb).abs() < 1e-9,
                    "{}: default_pb {} != normalised default_cm {}",
                    p.name,
                    p.default_pb,
                    normalised
                );
            }
            assert!((0.0..=1.0).contains(&p.default_pb), "{}", p.name);
        }
        assert_eq!(BODY_PARAMS.len(), 20);
    }

    #[test]
    fn face_defaults_match_the_record_layer() {
        let d = FaceParams::default();
        let by_name = |n: &str| FACE_PARAMS.iter().find(|p| p.name == n).unwrap();
        assert_eq!(by_name("eye_x").default_m, d.eye_x);
        assert_eq!(by_name("eye_z").default_m, d.eye_z);
        assert_eq!(by_name("mouth_z").default_m, d.mouth_z);
        assert_eq!(by_name("brow_z").default_m, d.brow_z);
        assert_eq!(by_name("iris_r").default_m, d.iris_r);
        assert_eq!(by_name("pupil_r").default_m, d.pupil_r);
        for p in FACE_PARAMS {
            assert!(p.min_m < p.default_m && p.default_m < p.max_m, "{}", p.name);
        }
    }

    #[test]
    fn every_expression_morph_has_a_named_mechanism() {
        // Rule 10, enforced: an expression whose morphs are
        // not all in the mechanism table does not ship.
        for e in EXPRESSIONS {
            for (morph, coefficient) in e.morphs {
                assert!(
                    morphs::mechanism(morph).is_some(),
                    "expression {} names morph {morph} with no mechanism",
                    e.name
                );
                assert!(*coefficient > 0.0 && *coefficient <= 1.0);
            }
        }
    }

    #[test]
    fn hair_styles_are_the_builders_list() {
        let doc = catalogue_document();
        let styles: Vec<&str> = doc["hair"]["styles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        assert_eq!(styles, HAIR_STYLES);
    }

    #[test]
    fn the_retopo_table_covers_the_adaptation_classes() {
        for class in [
            "head",
            "body",
            "hair",
            "hard_detail",
            "small_detail",
            "flat_garment",
        ] {
            let row = RETOPO_ROUTES.iter().find(|r| r.part_class == class);
            assert!(row.is_some(), "no retopo row for {class}");
            assert!(!row.unwrap().known_defect.is_empty());
        }
    }
}
