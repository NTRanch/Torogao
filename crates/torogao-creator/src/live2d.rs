//! E2 — the Live2D-style 2D-rig emitter (DESIGN §2).
//!
//! Emits an INP1 puppet (the estate 2D-puppet evaluator's
//! container, `torogao-rig` lineage) whose part stack,
//! deformation parameters, physics wiring and expression
//! presets are all derived from the filled record. The
//! grammar follows the Live2D lesson corpus of record
//! (`live2d-playlist-extraction-20261128/LESSONS.md`):
//!
//! * separation is by motion, not anatomy (L-A01): the
//!   eye is decomposed into white / iris / eyelid, the
//!   face carries detachable shadow and blush overlays on
//!   a flat base (L-A02);
//! * overlays are clipped to their substrate (L-A05):
//!   shadow and blush mask to the face base, the iris
//!   masks to the eye white;
//! * one parameter drives a compound feature's sub-parts
//!   differently (L-A03): `eye_open` deforms the eyelid,
//!   translates the iris, and is nobody else's key;
//! * parameter economy (L-E19): no part is keyed by more
//!   than two parameters;
//! * physics is staged, never direct (L-A30/L-A32,
//!   L-E20): head angles move the head; a SpringPendulum
//!   physics node drives the staged `hair_swing` output
//!   parameter (range −5..15, output scale = max, per the
//!   corpus's on-screen values), and only `hair_swing`
//!   keys the hair parts — one motion source per part.
//!
//! The artwork fence (DESIGN §5 G-3) is honoured: part
//! textures are solid channel-colour assembly
//! placeholders, and every part's catalogue art id is
//! named in the container's extension section and the
//! sidecar, so admitted artwork swaps in without
//! re-rigging. Cubism export is not claimed (DESIGN G-6).
//!
//! The emission validates itself: the bytes are loaded
//! back through `torogao_rig::load_inp` (the evaluator's
//! own importer) and any dropped or skipped binding
//! refuses the emission — the emitter never ships a
//! puppet its evaluator would silently mangle.

use serde_json::{Value, json};
use torogao_mobile_rig::schema::{CharacterRecord, sha256_hex};

use crate::catalogue::EXPRESSIONS;
use crate::garments::{Coverage, garment};

/// Emitter id in sidecars and medium selections.
pub const EMITTER_ID: &str = "live2d";
/// Emitter version in sidecars.
pub const EMITTER_VERSION: &str = "torogao-creator-e2/1";

/// Puppet canvas size (the sprite's frame, for coherence
/// across the creator's 2D media).
const CANVAS_W: f64 = 480.0;
const CANVAS_H: f64 = 640.0;

/// One emitted part: stack role, rectangle on the canvas,
/// channel colour source, optional mask substrate.
struct PartSpec {
    name: &'static str,
    /// (x0, y0, x1, y1) as fractions of the canvas.
    rect: (f64, f64, f64, f64),
    colour: Colour,
    mask_to: Option<&'static str>,
    group: Group,
}

#[derive(Clone, Copy, PartialEq)]
enum Colour {
    Hair,
    Skin,
    SkinShadow,
    Primary,
    Accent,
    Iris,
    Lip,
    Blush,
    White,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Body,
    Head,
}

/// The part stack, back to front. (Draw order is the
/// evaluator's: descending zsort paints first — see the
/// zsort assignment in the emitter.)
/// Separation follows the motion graph (L-A01/A03).
const PARTS: &[PartSpec] = &[
    PartSpec {
        name: "hair_back",
        rect: (0.30, 0.03, 0.70, 0.42),
        colour: Colour::Hair,
        mask_to: None,
        group: Group::Body,
    },
    PartSpec {
        name: "outfit_bottom",
        rect: (0.33, 0.52, 0.67, 0.78),
        colour: Colour::Accent,
        mask_to: None,
        group: Group::Body,
    },
    PartSpec {
        name: "body_base",
        rect: (0.35, 0.18, 0.65, 0.80),
        colour: Colour::Skin,
        mask_to: None,
        group: Group::Body,
    },
    PartSpec {
        name: "outfit_top",
        rect: (0.34, 0.24, 0.66, 0.56),
        colour: Colour::Primary,
        mask_to: None,
        group: Group::Body,
    },
    PartSpec {
        name: "neck",
        rect: (0.45, 0.16, 0.55, 0.26),
        colour: Colour::Skin,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "face_base",
        rect: (0.36, 0.04, 0.64, 0.24),
        colour: Colour::Skin,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "face_shadow",
        rect: (0.36, 0.04, 0.64, 0.095),
        colour: Colour::SkinShadow,
        mask_to: Some("face_base"),
        group: Group::Head,
    },
    PartSpec {
        name: "blush",
        rect: (0.37, 0.15, 0.63, 0.20),
        colour: Colour::Blush,
        mask_to: Some("face_base"),
        group: Group::Head,
    },
    PartSpec {
        name: "eye_white",
        rect: (0.39, 0.11, 0.61, 0.16),
        colour: Colour::White,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "iris",
        rect: (0.41, 0.105, 0.59, 0.165),
        colour: Colour::Iris,
        mask_to: Some("eye_white"),
        group: Group::Head,
    },
    PartSpec {
        name: "eyelid",
        rect: (0.39, 0.095, 0.61, 0.118),
        colour: Colour::Skin,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "mouth",
        rect: (0.46, 0.185, 0.54, 0.215),
        colour: Colour::Lip,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "brow",
        rect: (0.39, 0.085, 0.61, 0.11),
        colour: Colour::Hair,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "hair_side_l",
        rect: (0.285, 0.03, 0.375, 0.36),
        colour: Colour::Hair,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "hair_side_r",
        rect: (0.625, 0.03, 0.715, 0.36),
        colour: Colour::Hair,
        mask_to: None,
        group: Group::Head,
    },
    PartSpec {
        name: "hair_front",
        rect: (0.34, 0.02, 0.66, 0.10),
        colour: Colour::Hair,
        mask_to: None,
        group: Group::Head,
    },
];

/// One emission: the INP1 container bytes + provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct Live2dEmission {
    /// The `.inx` container bytes.
    pub inx: Vec<u8>,
    /// The sidecar document.
    pub sidecar: Value,
    /// The evaluator's census of the emitted puppet.
    pub parts: usize,
    /// Parameters emitted.
    pub params: usize,
    /// Bindings emitted (all landed: zero dropped/skipped,
    /// enforced before return).
    pub bindings: usize,
}

/// Emit the Live2D-style puppet for a filled record.
///
/// # Errors
/// Named refusals: no creator section; a full-set outfit
/// (the stack is layered parts — a full-set has no E2
/// representation in v1); or the evaluator's loader
/// rejecting the emission / dropping a binding.
pub fn emit_live2d(record: &CharacterRecord) -> Result<Live2dEmission, Vec<String>> {
    let Some(creator) = &record.creator else {
        return Err(vec![
            "E2 live2d: record carries no creator section (not a creator record)".to_string(),
        ]);
    };
    let outfit = &creator.parts.outfit;
    if outfit.full.is_some() {
        return Err(vec![
            "E2 live2d: full-set outfits have no layered part-stack \
             representation in v1 (typed gap)"
                .to_string(),
        ]);
    }
    for id in [&outfit.top, &outfit.bottom, &outfit.footwear] {
        match garment(id) {
            Some(g) => {
                if let Coverage::Gap(reason) = g.coverage_e2 {
                    return Err(vec![format!(
                        "E2 live2d: garment {id:?} has no part-stack coverage ({reason})"
                    )]);
                }
            }
            None => {
                return Err(vec![format!(
                    "E2 live2d: garment {id:?} is not in the catalogue"
                )]);
            }
        }
    }

    let style = record.body_params.hair_style.as_str();
    let height = 0.94 + creator.parts.body_pb.height_scale * (1.075 - 0.94);
    let uuid_of = |name: &str| -> u32 {
        match name {
            "root" => 100,
            "body" => 101,
            "head" => 102,
            "hair_physics" => 200,
            _ => 1 + PARTS.iter().position(|p| p.name == name).unwrap() as u32,
        }
    };

    // ---- nodes ------------------------------------------------------
    let part_node = |spec: &PartSpec| -> Value {
        let (fx0, fy0, fx1, fy1) = spec.rect;
        // The evaluator's model space is origin-centred
        // (its renderer projects world * scale + canvas
        // centre, y down): author the rects centred, not
        // top-left. (The first stills proved the point —
        // top-left authoring shifted the whole stack off
        // the canvas's lower-right quadrant.)
        let (x0, y0, x1, y1) = (
            fx0 * CANVAS_W - CANVAS_W / 2.0,
            fy0 * CANVAS_H * height - CANVAS_H * height / 2.0,
            fx1 * CANVAS_W - CANVAS_W / 2.0,
            fy1 * CANVAS_H * height - CANVAS_H * height / 2.0,
        );
        let tex_index = PARTS.iter().position(|p| p.name == spec.name).unwrap();
        // zsort convention, read from the evaluator
        // (torogao-rig eval.rs): draw_root is sorted by
        // DESCENDING absolute zsort and the rasterizer
        // paints in list order — so the BACK of the stack
        // carries the HIGHEST zsort. PARTS is ordered
        // back-to-front, hence the reversed assignment.
        // (The first phone still proved the point: with
        // ascending zsort, hair_back painted last, on top
        // of the face.)
        let zsort = (PARTS.len() - tex_index) as f64;
        let mut node = json!({
            "uuid": uuid_of(spec.name),
            "name": spec.name,
            "type": "Part",
            "zsort": zsort,
            "textures": [tex_index, u32::MAX, u32::MAX],
            "mesh": {
                "verts": [x0, y0, x1, y0, x1, y1, x0, y1],
                "uvs": [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
                "indices": [0, 1, 2, 0, 2, 3],
            },
            // Identity tint: the part's texture already
            // carries the channel colour, and the
            // evaluator's fragment stage multiplies
            // texture x tint — carrying the colour in
            // both squared it (the first phone still:
            // hair rendered navy, skin orange).
            "tint": [1.0, 1.0, 1.0],
        });
        if let Some(substrate) = spec.mask_to {
            node["masks"] = json!([{"source": uuid_of(substrate), "mode": "Mask"}]);
        }
        node
    };
    let group_node = |name: &str, children: Vec<Value>| -> Value {
        json!({
            "uuid": uuid_of(name),
            "name": name,
            "type": "Group",
            "children": children,
        })
    };
    let body_children: Vec<Value> = PARTS
        .iter()
        .filter(|p| p.group == Group::Body)
        .map(part_node)
        .collect();
    let mut head_children: Vec<Value> = PARTS
        .iter()
        .filter(|p| p.group == Group::Head)
        .map(part_node)
        .collect();
    head_children.push(json!({
        "uuid": uuid_of("hair_physics"),
        "name": "hair_physics",
        "type": "SimplePhysics",
        "param": 1010,
        "model_type": "SpringPendulum",
        "map_mode": "AngleLength",
        "gravity": 1.0,
        "length": 0.35,
        "frequency": 1.6,
        "angle_damping": 0.4,
        "length_damping": 0.2,
        "output_scale": [15.0, 15.0],
    }));
    let root = group_node(
        "root",
        vec![
            group_node("body", body_children),
            group_node("head", head_children),
        ],
    );

    // ---- parameters ---------------------------------------------------
    let params = params_json(uuid_of("head"), uuid_of("body"), &uuid_of);
    let payload = json!({
        "meta": {"name": record.id, "version": EMITTER_VERSION},
        "physics": {"pixelsPerMeter": 100.0, "gravity": 1.0},
        "nodes": root,
        "param": params,
    });
    let payload_bytes = serde_json::to_vec(&payload).expect("payload serialises");

    // ---- textures: solid channel-colour placeholders ------------------
    let textures: Vec<Vec<u8>> = PARTS
        .iter()
        .map(|spec| solid_png(channel_rgb(record, spec.colour)))
        .collect();

    // ---- extension: expression presets + part-art ids -----------------
    let ext_payload = serde_json::to_vec(&json!({
        "record_sha256": record.sha256(),
        "emitter_version": EMITTER_VERSION,
        "hair_style": style,
        "expression_presets": expression_presets(),
        "part_art": PARTS.iter().map(|spec| {
            (spec.name.to_string(), Value::String(part_art_id(spec.name, style)))
        }).collect::<serde_json::Map<String, Value>>(),
        "artwork": "assembly placeholders (solid channel colours); \
                    catalogue artwork is admitted per part under \
                    DESIGN section 5 G-3 and swaps in by art id",
    }))
    .expect("ext serialises");

    // ---- container ------------------------------------------------------
    let mut inx = Vec::new();
    inx.extend_from_slice(b"TRNSRTS\0");
    inx.extend_from_slice(&(payload_bytes.len() as u32).to_be_bytes());
    inx.extend_from_slice(&payload_bytes);
    inx.extend_from_slice(b"TEX_SECT");
    inx.extend_from_slice(&(textures.len() as u32).to_be_bytes());
    for tex in &textures {
        inx.extend_from_slice(&(tex.len() as u32).to_be_bytes());
        inx.push(0); // encoding 0 = PNG
        inx.extend_from_slice(tex);
    }
    inx.extend_from_slice(b"EXT_SECT");
    inx.extend_from_slice(&1u32.to_be_bytes());
    let ext_name = b"torogao-creator/1";
    inx.extend_from_slice(&(ext_name.len() as u32).to_be_bytes());
    inx.extend_from_slice(ext_name);
    inx.extend_from_slice(&(ext_payload.len() as u32).to_be_bytes());
    inx.extend_from_slice(&ext_payload);

    // ---- self-validation through the evaluator's loader -----------------
    let puppet = torogao_rig::load_inp(&inx).map_err(|e| {
        vec![format!(
            "E2 live2d: the evaluator's loader refused the emission: {e}"
        )]
    })?;
    // The refusal signals are the binding drops: an
    // unsupported interpolation mode or an unknown
    // param/target would silently change the rig's
    // behaviour. `dropped_texture_slots` is NOT one: the
    // loader counts null markers in non-albedo slots
    // there, which is the normal single-texture part
    // (2 per part here) — it is reported in the sidecar
    // as the counted drop it is, not treated as damage.
    if puppet.dropped_unsupported_bindings > 0 || puppet.skipped_bindings > 0 {
        return Err(vec![format!(
            "E2 live2d: loader dropped bindings (unsupported {}, \
             skipped {}) — the emission is refused rather than \
             silently mangled",
            puppet.dropped_unsupported_bindings, puppet.skipped_bindings,
        )]);
    }
    let census = puppet.census();
    let sidecar = json!({
        "record_sha256": record.sha256(),
        "catalogue_sha256": creator.catalogue_sha256,
        "emitter_id": EMITTER_ID,
        "emitter_version": EMITTER_VERSION,
        "format": "INP1 (.inx container, torogao-rig evaluator)",
        "cubism_export": "not claimed (proprietary SDK boundary, DESIGN G-6)",
        "hair_style": style,
        "stack": PARTS.iter().map(|p| p.name).collect::<Vec<_>>(),
        "params": census.params,
        "bindings": census.bindings,
        "physics_nodes": census.physics,
        "masks": census.masks,
        "loader_counted_drops": {
            "texture_slots": puppet.dropped_texture_slots,
            "note": "null markers in non-albedo slots (the loader's \
                     counted-drop convention); bindings dropped: 0, \
                     skipped: 0 — enforced at emission",
        },
        "outputs": {"inx": {"sha256": sha256_hex(&inx), "bytes": inx.len()}},
        "lessons_applied": [
            "L-A01 separation by motion", "L-A02 flat face base",
            "L-A03 one param, sub-part transforms", "L-A05 clipping graph",
            "L-E19 parameter economy (<=2 params per part)",
            "L-A30/L-E20 staged physics (hair_swing -5..15, scale=max)",
        ],
    });
    Ok(Live2dEmission {
        inx,
        sidecar,
        parts: census.parts,
        params: census.params,
        bindings: census.bindings,
    })
}

/// The parameter set with its bindings. Grid shapes obey
/// the loader's contract: rows = axis-0 points, cells =
/// axis-1 points (scalar params carry a single 0 point).
fn params_json(head: u32, body: u32, uuid_of: &dyn Fn(&str) -> u32) -> Value {
    let binding = |node: u32, kind: &str, values: Value| -> Value {
        json!({
            "node": node,
            "param_name": kind,
            "interpolate_mode": "Linear",
            "values": values,
        })
    };
    let param = |uuid: u32,
                 name: &str,
                 min: f64,
                 max: f64,
                 default: f64,
                 axis: Vec<f64>,
                 bindings: Vec<Value>|
     -> Value {
        json!({
            "uuid": uuid,
            "name": name,
            "is_vec2": false,
            "min": [min, 0.0],
            "max": [max, 0.0],
            "defaults": [default, 0.0],
            "axis_points": [axis, [0.0]],
            "bindings": bindings,
        })
    };
    let zeros4 = || json!([[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
    json!([
        param(
            1001,
            "angle_x",
            -30.0,
            30.0,
            0.0,
            vec![-30.0, 0.0, 30.0],
            vec![
                binding(head, "transform.t.x", json!([[-6.0], [0.0], [6.0]])),
                binding(
                    uuid_of("face_base"),
                    "deform",
                    json!([
                        [[[6.0, 0.0], [6.0, 0.0], [-6.0, 0.0], [-6.0, 0.0]]],
                        [zeros4()],
                        [[[-6.0, 0.0], [-6.0, 0.0], [6.0, 0.0], [6.0, 0.0]]],
                    ])
                ),
            ]
        ),
        param(
            1002,
            "angle_y",
            -20.0,
            20.0,
            0.0,
            vec![-20.0, 0.0, 20.0],
            vec![binding(
                head,
                "transform.t.y",
                json!([[-4.0], [0.0], [4.0]])
            ),]
        ),
        param(
            1003,
            "angle_z",
            -30.0,
            30.0,
            0.0,
            vec![-30.0, 0.0, 30.0],
            vec![binding(
                head,
                "transform.r.z",
                json!([[-0.18], [0.0], [0.18]])
            ),]
        ),
        param(
            1004,
            "eye_open",
            0.0,
            1.0,
            1.0,
            vec![0.0, 1.0],
            vec![
                binding(
                    uuid_of("eyelid"),
                    "deform",
                    json!([
                        [[[0.0, 0.0], [0.0, 0.0], [0.0, 30.0], [0.0, 30.0]]],
                        [zeros4()],
                    ])
                ),
                binding(uuid_of("iris"), "transform.t.y", json!([[4.0], [0.0]])),
            ]
        ),
        param(
            1005,
            "mouth_open",
            0.0,
            1.0,
            0.0,
            vec![0.0, 1.0],
            vec![binding(
                uuid_of("mouth"),
                "deform",
                json!([
                    [zeros4()],
                    [[[0.0, 0.0], [0.0, 0.0], [0.0, 9.0], [0.0, 9.0]]],
                ])
            ),]
        ),
        param(
            1006,
            "mouth_form",
            -1.0,
            1.0,
            0.0,
            vec![-1.0, 0.0, 1.0],
            vec![binding(
                uuid_of("mouth"),
                "transform.t.y",
                json!([[2.0], [0.0], [-2.0]])
            ),]
        ),
        param(
            1007,
            "brow_y",
            -1.0,
            1.0,
            0.0,
            vec![-1.0, 0.0, 1.0],
            vec![binding(
                uuid_of("brow"),
                "transform.t.y",
                json!([[3.0], [0.0], [-3.0]])
            ),]
        ),
        param(
            1008,
            "breath",
            0.0,
            1.0,
            0.0,
            vec![0.0, 1.0],
            vec![binding(
                uuid_of("body_base"),
                "transform.s",
                json!([[[1.0, 1.0]], [[1.0, 1.02]],])
            ),]
        ),
        param(
            1009,
            "body_x",
            -10.0,
            10.0,
            0.0,
            vec![-10.0, 0.0, 10.0],
            vec![binding(
                body,
                "transform.t.x",
                json!([[-10.0], [0.0], [10.0]])
            ),]
        ),
        param(
            1010,
            "hair_swing",
            -5.0,
            15.0,
            0.0,
            vec![-5.0, 0.0, 15.0],
            vec![
                binding(
                    uuid_of("hair_back"),
                    "transform.r.z",
                    json!([[0.05], [0.0], [-0.08]])
                ),
                binding(
                    uuid_of("hair_side_l"),
                    "transform.r.z",
                    json!([[0.04], [0.0], [-0.06]])
                ),
                binding(
                    uuid_of("hair_side_r"),
                    "transform.r.z",
                    json!([[0.04], [0.0], [-0.06]])
                ),
                binding(
                    uuid_of("hair_front"),
                    "transform.t.x",
                    json!([[2.0], [0.0], [-3.0]])
                ),
            ]
        ),
        param(
            1011,
            "blush",
            0.0,
            1.0,
            0.0,
            vec![0.0, 1.0],
            vec![binding(uuid_of("blush"), "opacity", json!([[0.0], [1.0]])),]
        ),
    ])
}

/// Expression presets over the parameter space (the
/// catalogue expressions' character, mapped to params;
/// INP1 has no expression object, so presets ride the
/// extension section).
fn expression_presets() -> Value {
    let mut map = serde_json::Map::new();
    for def in EXPRESSIONS {
        let preset = match def.name {
            "happy" => json!({"eye_open": 0.1, "mouth_form": 0.8, "brow_y": 0.2}),
            "angry" => json!({"brow_y": -0.9, "eye_open": 0.75, "mouth_form": -0.6}),
            "sad" => json!({"brow_y": 0.7, "mouth_form": -0.7, "eye_open": 0.8}),
            "surprised" => json!({"brow_y": 1.0, "mouth_open": 0.7}),
            "fun" => json!({"eye_open": 0.1, "mouth_open": 0.9, "mouth_form": 0.6}),
            "annoyed" => json!({"eye_open": 0.5, "brow_y": -0.4, "mouth_form": -0.2}),
            "worried" => json!({"brow_y": 0.8, "mouth_open": 0.3, "mouth_form": -0.4}),
            "embarrassed" => {
                json!({"eye_open": 0.6, "brow_y": 0.4, "mouth_form": 0.3, "blush": 1.0})
            }
            "determined" => json!({"brow_y": -0.6, "eye_open": 0.9}),
            "smug" => json!({"eye_open": 0.55, "mouth_form": 0.5, "brow_y": -0.2}),
            _ => json!({}),
        };
        map.insert(def.name.to_string(), preset);
    }
    Value::Object(map)
}

fn part_art_id(part: &str, style: &str) -> String {
    if part.starts_with("hair") {
        format!("creator-art/{part}.{style}@1")
    } else {
        format!("creator-art/{part}@1")
    }
}

fn hex_rgb(hex: &str) -> (u8, u8, u8) {
    let parse = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0);
    if hex.len() == 7 && hex.starts_with('#') {
        (parse(1), parse(3), parse(5))
    } else {
        (0, 0, 0)
    }
}

fn channel_rgb(record: &CharacterRecord, colour: Colour) -> (u8, u8, u8) {
    let creator = record.creator.as_ref().expect("checked by emit_live2d");
    let parts = &creator.parts;
    match colour {
        Colour::Hair => hex_rgb(&parts.hair_colour),
        Colour::Skin => hex_rgb(&parts.palette.skin),
        Colour::SkinShadow => {
            let (r, g, b) = hex_rgb(&parts.palette.skin);
            (
                (r as f64 * 0.82) as u8,
                (g as f64 * 0.80) as u8,
                (b as f64 * 0.85) as u8,
            )
        }
        Colour::Primary => hex_rgb(&parts.palette.primary),
        Colour::Accent => hex_rgb(&parts.palette.accent),
        Colour::Iris => hex_rgb(&parts.iris_colour),
        Colour::Lip => hex_rgb(&parts.palette.lip),
        Colour::Blush => (232, 120, 130),
        Colour::White => (245, 245, 250),
    }
}

/// A 32×32 solid-colour PNG (stored-block zlib, the same
/// minimal codec family as the sprite emitter's).
fn solid_png(rgb: (u8, u8, u8)) -> Vec<u8> {
    let (w, h) = (32usize, 32usize);
    let mut row = Vec::with_capacity(w * 4 + 1);
    row.push(0);
    for _ in 0..w {
        row.extend_from_slice(&[rgb.0, rgb.1, rgb.2, 255]);
    }
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65_535).peekable();
    while let Some(block) = chunks.next() {
        let last = chunks.peek().is_none();
        zlib.push(if last { 0x01 } else { 0x00 });
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    let chunk = |png: &mut Vec<u8>, name: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut crc_data = Vec::with_capacity(4 + data.len());
        crc_data.extend_from_slice(name);
        crc_data.extend_from_slice(data);
        png.extend_from_slice(name);
        png.extend_from_slice(data);
        let mut crc: u32 = 0xffff_ffff;
        for &byte in &crc_data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        png.extend_from_slice(&(!crc).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::fill_profile;
    use serde_json::json;

    fn mira() -> CharacterRecord {
        fill_profile(&json!({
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
        .expect("mira fills")
    }

    #[test]
    fn the_rendered_puppet_reads_as_a_figure() {
        // The visual gate the first phone still failed
        // three ways (draw order, origin, tint): render
        // the emission through the estate evaluator and
        // sample the pixels a viewer would judge.
        let emission = emit_live2d(&mira()).expect("emit");
        let puppet = torogao_rig::load_inp(&emission.inx).expect("loads");
        let evaluator = torogao_rig::Evaluator::new(puppet);
        let canvas = torogao_rig::render_frame(&evaluator, 480, 640, 0.92);
        let px = |model_x: f32, model_y: f32| -> (u8, u8, u8) {
            let sx = (model_x * 0.92 + 240.0) as usize;
            let sy = (model_y * 0.92 + 320.0) as usize;
            let base = (sy * 480 + sx) * 4;
            (
                canvas.pixels[base],
                canvas.pixels[base + 1],
                canvas.pixels[base + 2],
            )
        };
        // Tolerance 12, not exact: the evaluator's
        // fragment stage round-trips through linear
        // space (skin 242,199,155 renders 242,201,164).
        // The defects this gate exists to catch are far
        // outside it: tint-squaring moved skin's green
        // by 43 and blue by 61; a wrong part on top
        // moves a sample by 100+.
        let near = |got: (u8, u8, u8), want: (u8, u8, u8)| {
            (0..3).all(|i| {
                let (g, w) = match i {
                    0 => (got.0, want.0),
                    1 => (got.1, want.1),
                    _ => (got.2, want.2),
                };
                g.abs_diff(w) <= 12
            })
        };
        // The cheek is skin (not hair, not shadow, not
        // the iris quad, which spans the eye band).
        assert!(
            near(px(0.0, -180.0), (0xf2, 0xc7, 0x9b)),
            "face {:?}",
            px(0.0, -180.0)
        );
        // The iris reads at the eye.
        assert!(
            near(px(0.0, -245.0), (0x1f, 0x8a, 0x70)),
            "iris {:?}",
            px(0.0, -245.0)
        );
        // A side lock is hair, beside the face.
        assert!(
            near(px(-80.0, -100.0), (0x3f, 0x6f, 0xb5)),
            "lock {:?}",
            px(-80.0, -100.0)
        );
        // The blouse is the palette primary, unsquared.
        assert!(
            near(px(0.0, -60.0), (0x7a, 0x4a, 0x56)),
            "top {:?}",
            px(0.0, -60.0)
        );
    }

    #[test]
    fn twin_emissions_are_byte_identical() {
        let rec = mira();
        let a = emit_live2d(&rec).expect("emit a");
        let b = emit_live2d(&rec).expect("emit b");
        assert_eq!(a.inx, b.inx);
        assert_eq!(a.sidecar, b.sidecar);
    }

    #[test]
    fn the_puppet_loads_with_the_full_stack() {
        let emission = emit_live2d(&mira()).expect("emit");
        assert_eq!(emission.parts, PARTS.len());
        assert_eq!(emission.params, 11);
        assert!(emission.bindings >= 15, "bindings {}", emission.bindings);
        // The container magic is the evaluator's.
        assert_eq!(&emission.inx[0..8], b"TRNSRTS\0");
    }

    #[test]
    fn the_record_drives_the_puppet() {
        // Sensitivity control: hair colour changes the
        // placeholder textures, so the bytes must change.
        let base = emit_live2d(&mira()).expect("base");
        let mut other = mira();
        other.creator.as_mut().unwrap().parts.hair_colour = "#b53f3f".to_string();
        let recoloured = emit_live2d(&other).expect("recoloured");
        assert_ne!(base.inx, recoloured.inx);
    }

    #[test]
    fn a_full_set_outfit_is_a_typed_gap() {
        let mut rec = mira();
        rec.creator.as_mut().unwrap().parts.outfit.full = Some("academy_blouse".to_string());
        let problems = emit_live2d(&rec).expect_err("must refuse");
        assert!(
            problems.iter().any(|p| p.contains("full-set")),
            "{problems:?}"
        );
    }

    #[test]
    fn a_record_without_a_creator_section_is_refused() {
        let mut rec = mira();
        rec.creator = None;
        let problems = emit_live2d(&rec).expect_err("must refuse");
        assert!(problems.iter().any(|p| p.contains("creator section")));
    }
}
