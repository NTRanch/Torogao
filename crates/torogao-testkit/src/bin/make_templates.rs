//! Generate the Torogao P2 template data files.
//! Rust port of `tests/fixtures/p2/fixtures/make_templates.py`.
//!
//! Usage: make-templates <templates-dir>
//! Emits base-humanoid.json plus the six physics-chain presets
//! (hair-sway-2step, hair-sway-3step, hair-bounce, breast-x,
//! breast-y, skirt-sway), byte-identical to the Python
//! generator's output (`json.dump(..., indent=1)` + newline).

use serde_json::{Map, Value, json};
use torogao_testkit::pyjson;

const NO_TEXTURE: u64 = 4294967295;

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn node(uuid: i64, name: &str, type_: &str, extra: Vec<(&str, Value)>) -> Value {
    let mut pairs = vec![
        ("type", json!(type_)),
        ("uuid", json!(uuid)),
        ("name", json!(name)),
        ("enabled", json!(true)),
        ("zsort", json!(0)),
        (
            "transform",
            obj(vec![
                ("trans", json!([0, 0, 0])),
                ("rot", json!([0, 0, 0])),
                ("scale", json!([1, 1])),
            ]),
        ),
        ("lockToRoot", json!(false)),
    ];
    pairs.extend(extra);
    obj(pairs)
}

fn moved(uuid: i64, name: &str, type_: &str, x: i64, y: i64, extra: Vec<(&str, Value)>) -> Value {
    let mut n = node(uuid, name, type_, extra);
    n.as_object_mut().unwrap().insert(
        "transform".into(),
        obj(vec![
            ("trans", json!([x, y, 0])),
            ("rot", json!([0, 0, 0])),
            ("scale", json!([1, 1])),
        ]),
    );
    n
}

fn quad_mesh(w: i64, h: i64) -> Value {
    obj(vec![
        ("verts", json!([-w, -h, w, -h, -w, h, w, h])),
        ("uvs", json!([0, 0, 1, 0, 0, 1, 1, 1])),
        ("indices", json!([0, 1, 2, 2, 1, 3])),
        ("origin", json!([0, 0])),
    ])
}

fn part(uuid: i64, name: &str, mesh: Value, x: i64, y: i64) -> Value {
    moved(
        uuid,
        name,
        "Part",
        x,
        y,
        vec![
            ("mesh", mesh),
            ("textures", json!([0, NO_TEXTURE, NO_TEXTURE])),
            ("blend_mode", json!("Normal")),
            ("opacity", json!(1.0)),
            ("mask_threshold", json!(0.5)),
            ("tint", json!([1, 1, 1])),
            ("screenTint", json!([0, 0, 0])),
            ("emissionStrength", json!(1.0)),
        ],
    )
}

/// Value binding from (axis0_value, bound_value) pairs.
fn vb(node_uuid: i64, param: &str, pairs: &[(i64, f64)]) -> Value {
    obj(vec![
        ("node", json!(node_uuid)),
        ("param_name", json!(param)),
        (
            "values",
            Value::Array(pairs.iter().map(|(_, v)| json!([v])).collect()),
        ),
        (
            "isSet",
            Value::Array(pairs.iter().map(|_| json!([true])).collect()),
        ),
    ])
}

/// Deformation binding; keyforms = per-axis0-point vertex offsets.
fn db(node_uuid: i64, keyforms: &[Value]) -> Value {
    obj(vec![
        ("node", json!(node_uuid)),
        ("param_name", json!("deform")),
        (
            "values",
            Value::Array(keyforms.iter().map(|kf| json!([kf])).collect()),
        ),
        (
            "isSet",
            Value::Array(keyforms.iter().map(|_| json!([true])).collect()),
        ),
    ])
}

fn param(
    uuid: i64,
    name: &str,
    lo: i64,
    hi: i64,
    default: i64,
    axis: &[i64],
    bindings: Vec<Value>,
) -> Value {
    obj(vec![
        ("uuid", json!(uuid)),
        ("name", json!(name)),
        ("is_vec2", json!(false)),
        ("min", json!([lo, 0])),
        ("max", json!([hi, 0])),
        ("defaults", json!([default, 0])),
        ("axis_points", json!([axis, [0]])),
        ("bindings", Value::Array(bindings)),
    ])
}

fn setting(chosen: f64, range: Option<(f64, f64)>, provenance: &str, note: Option<&str>) -> Value {
    let mut pairs = vec![
        ("chosen", json!(chosen)),
        (
            "range",
            match range {
                Some((lo, hi)) => json!([lo, hi]),
                None => Value::Null,
            },
        ),
        ("provenance", json!(provenance)),
    ];
    if let Some(n) = note {
        pairs.push(("note", json!(n)));
    }
    obj(pairs)
}

fn zeros4() -> Value {
    json!([[0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [0.0, 0.0]])
}

fn chain_stage(mob: Value, delay: Value, accel: Value, ease: Value, seg_len: f64) -> Value {
    obj(vec![
        ("segmentLength", json!(seg_len)),
        ("mobility", mob),
        ("delay", delay),
        ("acceleration", accel),
        ("easeOfSwinging", ease),
    ])
}

fn mob_root() -> Value {
    setting(
        1.0,
        Some((0.9, 1.0)),
        "EXPORT",
        Some("root mobility 1.0 is attested in shipped sample rigs"),
    )
}
fn mob_mid(v: f64) -> Value {
    setting(
        v,
        Some((0.9, 1.0)),
        "chosen",
        Some("interpolated between the attested root (1.0) and tip (0.98) values"),
    )
}
fn mob_tip() -> Value {
    setting(
        0.98,
        Some((0.9, 1.0)),
        "EXPORT",
        Some("tip mobility 0.98 is attested in shipped sample rigs"),
    )
}
fn delay_v(v: f64, note: Option<&str>) -> Value {
    setting(v, Some((0.6, 1.0)), "EXPORT", note)
}
fn accel_v() -> Value {
    setting(
        1.0,
        Some((0.6, 1.4)),
        "EXPORT",
        Some("mid-band choice inside the exported range"),
    )
}
fn ease_v() -> Value {
    setting(
        0.85,
        Some((0.7, 0.99)),
        "DOC",
        Some("inside the documented 0.7-0.99 rule-of-thumb band"),
    )
}
fn scale_v(v: i64, provenance: &str, note: Option<&str>) -> Value {
    let mut pairs = vec![("value", json!(v)), ("provenance", json!(provenance))];
    if let Some(n) = note {
        pairs.push(("note", json!(n)));
    }
    obj(pairs)
}

const UNRECOVERED: &str = "The reference tutorial's concrete numeric settings are shown on screen (07:02-07:15) and were not recovered from its caption track; no number in this preset is attributed to the tutorial.";

#[allow(clippy::too_many_arguments)]
fn preset(
    name: &str,
    title: &str,
    desc: &str,
    prov: Value,
    attach: &str,
    inputs: Vec<Value>,
    stages: Vec<Value>,
    outputs: Vec<Value>,
) -> Value {
    obj(vec![
        ("format", json!("torogao-template/1")),
        ("kind", json!("physics-chain")),
        ("name", json!(name)),
        ("title", json!(title)),
        ("description", json!(desc)),
        ("provenance", prov),
        ("attachTo", json!(attach)),
        ("inputs", Value::Array(inputs)),
        ("stages", Value::Array(stages)),
        ("outputs", Value::Array(outputs)),
        ("unrecovered", json!(UNRECOVERED)),
    ])
}

fn inp(parameter: &str, influence: i64, prov: &str, note: Option<&str>) -> Value {
    let mut pairs = vec![
        ("parameter", json!(parameter)),
        ("type", json!("Angle")),
        ("influencePercent", json!(influence)),
        ("flip", json!(false)),
        (
            "normalization",
            obj(vec![
                ("minimum", json!(-10.0)),
                ("center", json!(0.0)),
                ("maximum", json!(10.0)),
            ]),
        ),
        ("provenance", json!(prov)),
    ];
    if let Some(n) = note {
        pairs.push(("note", json!(n)));
    }
    obj(pairs)
}

fn out(parameter: &str, stage: i64, scale: Value) -> Value {
    obj(vec![
        ("parameter", json!(parameter)),
        ("stage", json!(stage)),
        ("scale", scale),
        ("influencePercent", json!(100)),
        ("flip", json!(false)),
    ])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_dir = &args[1];

    // ------------------------------------------------------------ base puppet
    // uuids: root 1001 body_root 1010 body 1011 breast_anchor 1012
    // skirt_anchor 1013 head_anchor 1020 head 1021 eye_l 1022
    // eye_r 1023 brow_l 1024 brow_r 1025 mouth 1026 hair_anchor 1030
    let head_anchor = moved(
        1020,
        "HeadAnchor",
        "Node",
        0,
        -135,
        vec![(
            "children",
            json!([
                part(1021, "Head", quad_mesh(50, 42), 0, 0),
                part(1022, "EyeL", quad_mesh(8, 5), -20, -8),
                part(1023, "EyeR", quad_mesh(8, 5), 20, -8),
                part(1024, "BrowL", quad_mesh(9, 2), -20, -20),
                part(1025, "BrowR", quad_mesh(9, 2), 20, -20),
                part(1026, "Mouth", quad_mesh(12, 5), 0, 18),
                moved(1030, "HairAnchor", "Node", 0, -34, vec![]),
            ]),
        )],
    );
    let nodes = node(
        1001,
        "Root",
        "Node",
        vec![(
            "children",
            json!([moved(
                1010,
                "BodyRoot",
                "Node",
                0,
                0,
                vec![(
                    "children",
                    json!([
                        part(1011, "Body", quad_mesh(60, 80), 0, 0),
                        moved(1012, "BreastAnchor", "Node", 0, -55, vec![]),
                        moved(1013, "SkirtAnchor", "Node", 0, 55, vec![]),
                        head_anchor,
                    ]),
                )],
            )]),
        )],
    );

    let eye_closed = json!([[0.0, 4.5], [0.0, 4.5], [0.0, -4.5], [0.0, -4.5]]);
    let eye_smile = json!([[0.0, -1.0], [0.0, -1.0], [0.0, -3.5], [0.0, -3.5]]);
    let mouth_open = json!([[0.0, 0.0], [0.0, 0.0], [0.0, 7.0], [0.0, 7.0]]);
    let mouth_round = json!([[7.0, 0.0], [-7.0, 0.0], [7.0, -1.0], [-7.0, -1.0]]);
    let mouth_wide = json!([[-4.0, 0.0], [4.0, 0.0], [-4.0, 1.0], [4.0, 1.0]]);
    let neg_x4 = json!([[-3.0, 0.0], [-3.0, 0.0], [-3.0, 0.0], [-3.0, 0.0]]);
    let pos_x4 = json!([[3.0, 0.0], [3.0, 0.0], [3.0, 0.0], [3.0, 0.0]]);

    let params = json!([
        param(
            2001,
            "ParamAngleX",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![
                vb(1020, "transform.t.x", &[(-30, -10.0), (0, 0.0), (30, 10.0)]),
                db(1021, &[neg_x4, zeros4(), pos_x4]),
            ]
        ),
        param(
            2002,
            "ParamAngleY",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![vb(
                1020,
                "transform.t.y",
                &[(-30, 8.0), (0, 0.0), (30, -8.0)]
            ),]
        ),
        param(
            2003,
            "ParamAngleZ",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![vb(
                1020,
                "transform.r.z",
                &[(-30, -0.30), (0, 0.0), (30, 0.30)]
            ),]
        ),
        param(
            2004,
            "ParamBodyAngleX",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![vb(
                1010,
                "transform.t.x",
                &[(-30, -6.0), (0, 0.0), (30, 6.0)]
            ),]
        ),
        param(
            2005,
            "ParamBodyAngleY",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![vb(
                1010,
                "transform.t.y",
                &[(-30, 5.0), (0, 0.0), (30, -5.0)]
            ),]
        ),
        param(
            2006,
            "ParamBodyAngleZ",
            -30,
            30,
            0,
            &[-30, 0, 30],
            vec![vb(
                1010,
                "transform.r.z",
                &[(-30, -0.17), (0, 0.0), (30, 0.17)]
            ),]
        ),
        param(
            2007,
            "ParamBreath",
            0,
            1,
            0,
            &[0, 1],
            vec![vb(1010, "transform.s.y", &[(0, 1.0), (1, 1.03)]),]
        ),
        param(
            2008,
            "ParamEyeLOpen",
            0,
            1,
            1,
            &[0, 1],
            vec![db(1022, &[eye_closed.clone(), zeros4()]),]
        ),
        param(
            2009,
            "ParamEyeROpen",
            0,
            1,
            1,
            &[0, 1],
            vec![db(1023, &[eye_closed, zeros4()]),]
        ),
        param(
            2010,
            "ParamEyeLSmile",
            0,
            1,
            0,
            &[0, 1],
            vec![db(1022, &[zeros4(), eye_smile.clone()]),]
        ),
        param(
            2011,
            "ParamEyeRSmile",
            0,
            1,
            0,
            &[0, 1],
            vec![db(1023, &[zeros4(), eye_smile]),]
        ),
        param(
            2012,
            "ParamBrowLY",
            -1,
            1,
            0,
            &[-1, 0, 1],
            vec![vb(1024, "transform.t.y", &[(-1, 4.0), (0, 0.0), (1, -4.0)]),]
        ),
        param(
            2013,
            "ParamBrowRY",
            -1,
            1,
            0,
            &[-1, 0, 1],
            vec![vb(1025, "transform.t.y", &[(-1, 4.0), (0, 0.0), (1, -4.0)]),]
        ),
        param(
            2014,
            "ParamMouthOpenY",
            0,
            1,
            0,
            &[0, 1],
            vec![db(1026, &[zeros4(), mouth_open]),]
        ),
        param(
            2015,
            "ParamMouthForm",
            -1,
            1,
            0,
            &[-1, 0, 1],
            vec![db(1026, &[mouth_round, zeros4(), mouth_wide]),]
        ),
        param(2016, "ParamMouthX", 0, 1, 0, &[0, 0, 1], vec![]),
    ]);
    // ParamMouthX has default 0.5 and axis [0, 0.5, 1]: built by hand
    // because `param` above takes integer default/axis (all others).
    let params = {
        let mut arr = params.as_array().unwrap().clone();
        arr[15] = obj(vec![
            ("uuid", json!(2016)),
            ("name", json!("ParamMouthX")),
            ("is_vec2", json!(false)),
            ("min", json!([0, 0])),
            ("max", json!([1, 0])),
            ("defaults", json!([0.5, 0])),
            ("axis_points", json!([[0, 0.5, 1], [0]])),
            (
                "bindings",
                json!([vb(1026, "transform.s.x", &[(0, 0.75), (0, 1.0), (0, 1.3)])]),
            ),
        ]);
        // The vb pairs for ParamMouthX carry axis values 0 / 0.5 / 1
        // in the Python source; the binding values are what matters
        // (axis values are not serialized by vb).
        Value::Array(arr)
    };

    let base = obj(vec![
        ("format", json!("torogao-template/1")),
        ("kind", json!("puppet")),
        ("name", json!("base-humanoid")),
        ("title", json!("Base Humanoid")),
        (
            "description",
            json!(
                "Minimal humanoid puppet skeleton: body and head angle parameters, breath, eye/brow parameters, and the mouth parameter set the viseme contract maps onto. Carries the named anchors the physics-chain presets attach to (HairAnchor, BreastAnchor, SkirtAnchor). Geometry is nominal placeholder quads; rig real artwork over the same node names."
            ),
        ),
        (
            "meta",
            obj(vec![
                ("name", json!("Base Humanoid")),
                ("version", json!("INP 0.8")),
                ("rigger", json!("Torogao templates")),
            ]),
        ),
        (
            "physics",
            obj(vec![
                ("pixelsPerMeter", json!(100)),
                ("gravity", json!(9.8)),
            ]),
        ),
        (
            "anchors",
            obj(vec![
                ("hair", json!("HairAnchor")),
                ("breast", json!("BreastAnchor")),
                ("skirt", json!("SkirtAnchor")),
            ]),
        ),
        ("parameters", params),
        ("nodes", nodes),
    ]);

    // ------------------------------------------------------------ presets
    let hair_inputs = vec![
        inp(
            "ParamAngleX",
            60,
            "DOC",
            Some("head-input preset shape; the 60/40 split is chosen"),
        ),
        inp("ParamAngleZ", 40, "DOC", None),
    ];
    let hair_sway_2 = preset(
        "hair-sway-2step",
        "Hair sway — 2-step pendulum",
        "Two-stage sway chain for short hair, after the editor's shipped 'Hair 2-step pendulum' physical-model preset.",
        obj(vec![
            ("class", json!("SETUP")),
            (
                "sources",
                json!([
                    "Official 'How to Set Up Physics' (shipped preset names + multi-stage procedure)",
                    "Physics annex sections 1 and 3 (exported ranges)"
                ]),
            ),
        ]),
        "HairAnchor",
        hair_inputs.clone(),
        vec![
            chain_stage(mob_root(), delay_v(0.6, None), accel_v(), ease_v(), 35.0),
            chain_stage(
                mob_tip(),
                delay_v(0.8, Some("rising toward the tip")),
                accel_v(),
                ease_v(),
                35.0,
            ),
        ],
        vec![
            out(
                "ParamHairSway1",
                1,
                scale_v(5, "EXPORT", Some("graduated scale start, attested")),
            ),
            out(
                "ParamHairSway2",
                2,
                scale_v(90, "EXPORT", Some("graduated scale end, attested")),
            ),
        ],
    );
    let hair_sway_3 = preset(
        "hair-sway-3step",
        "Hair sway — 3-step pendulum",
        "Three-stage sway chain for longer hair, after the editor's shipped 'Hair 3-step pendulum' physical-model preset; bend points get denser toward the tip.",
        obj(vec![
            ("class", json!("SETUP")),
            (
                "sources",
                json!([
                    "Official 'How to Set Up Physics' (shipped preset names + multi-stage procedure)",
                    "Physics annex sections 1 and 3 (exported ranges)"
                ]),
            ),
        ]),
        "HairAnchor",
        hair_inputs,
        vec![
            chain_stage(mob_root(), delay_v(0.6, None), accel_v(), ease_v(), 35.0),
            chain_stage(
                mob_mid(0.99),
                delay_v(0.8, Some("rising toward the tip")),
                accel_v(),
                ease_v(),
                35.0,
            ),
            chain_stage(
                mob_tip(),
                delay_v(1.0, Some("tip of the attested band")),
                accel_v(),
                ease_v(),
                35.0,
            ),
        ],
        vec![
            out(
                "ParamHairSway1",
                1,
                scale_v(5, "EXPORT", Some("graduated scale start, attested")),
            ),
            out(
                "ParamHairSway2",
                2,
                scale_v(
                    42,
                    "chosen",
                    Some("graduated midpoint between the attested 5 and 90"),
                ),
            ),
            out(
                "ParamHairSway3",
                3,
                scale_v(90, "EXPORT", Some("graduated scale end, attested")),
            ),
        ],
    );
    const BOUNCE_NOTE: &str = "no bounce-specific exported range was captured; value chosen inside the exported sway-class band";
    let hair_bounce = preset(
        "hair-bounce",
        "Hair bounce — up/down + fan",
        "Bounce component of the hair rig: two stages (the long-hair form), one output for up/down and one for fan-out/squeeze-in, driven by Body Y.",
        obj(vec![
            ("class", json!("TUTORIAL")),
            (
                "sources",
                json!([
                    "Physics annex section 2 (hair = sway + bounce, rigged separately; two parameters per deformer)",
                    "Physics annex sections 1 and 3 (bands)"
                ]),
            ),
        ]),
        "HairAnchor",
        vec![inp(
            "ParamBodyAngleY",
            100,
            "TUTORIAL",
            Some("Body Y drives the bounce component"),
        )],
        vec![
            chain_stage(
                setting(1.0, None, "chosen", Some(BOUNCE_NOTE)),
                setting(0.6, None, "chosen", Some(BOUNCE_NOTE)),
                setting(1.0, None, "chosen", Some(BOUNCE_NOTE)),
                ease_v(),
                30.0,
            ),
            chain_stage(
                setting(0.98, None, "chosen", Some(BOUNCE_NOTE)),
                setting(0.8, None, "chosen", Some(BOUNCE_NOTE)),
                setting(1.0, None, "chosen", Some(BOUNCE_NOTE)),
                ease_v(),
                30.0,
            ),
        ],
        vec![
            out(
                "ParamHairBounceY",
                1,
                scale_v(
                    45,
                    "chosen",
                    Some("no bounce output scale is attested in the annex"),
                ),
            ),
            out(
                "ParamHairFan",
                2,
                scale_v(
                    45,
                    "chosen",
                    Some("no bounce output scale is attested in the annex"),
                ),
            ),
        ],
    );
    const BREAST_NOTE: &str = "shipped-rig breast chains sit in the ~0.9 mobility class";
    let breast_x = preset(
        "breast-x",
        "Breast — X component",
        "Lateral breast component: one chain, outputs staggered across stages for the left and right parameters, driven by Body X + Body Z.",
        obj(vec![
            ("class", json!("TUTORIAL")),
            (
                "sources",
                json!([
                    "Physics annex section 2 (Breast X group inputs Body X + Body Z; distinct pendulum stage per output)",
                    "Physics annex section 3 (exported bands)"
                ]),
            ),
        ]),
        "BreastAnchor",
        vec![
            inp(
                "ParamBodyAngleX",
                60,
                "TUTORIAL",
                Some("the 60/40 split between the two attested inputs is chosen"),
            ),
            inp("ParamBodyAngleZ", 40, "TUTORIAL", None),
        ],
        vec![
            chain_stage(
                setting(0.9, Some((0.9, 1.0)), "EXPORT", Some(BREAST_NOTE)),
                delay_v(0.6, None),
                accel_v(),
                ease_v(),
                25.0,
            ),
            chain_stage(
                setting(0.9, Some((0.9, 1.0)), "EXPORT", Some(BREAST_NOTE)),
                delay_v(0.8, None),
                accel_v(),
                ease_v(),
                25.0,
            ),
        ],
        vec![
            out(
                "ParamBreastL",
                1,
                scale_v(
                    45,
                    "chosen",
                    Some("no breast output scale is attested in the annex"),
                ),
            ),
            out(
                "ParamBreastR",
                2,
                scale_v(
                    45,
                    "chosen",
                    Some("no breast output scale is attested in the annex"),
                ),
            ),
        ],
    );
    let breast_y = preset(
        "breast-y",
        "Breast — Y component",
        "Vertical breast component: up/down and together/apart outputs on staggered stages, driven by Body Y alone.",
        obj(vec![
            ("class", json!("TUTORIAL")),
            (
                "sources",
                json!([
                    "Physics annex section 2 (Breast Y group input Body Y alone; two parameters per deformer)",
                    "Physics annex section 3 (exported bands)"
                ]),
            ),
        ]),
        "BreastAnchor",
        vec![inp("ParamBodyAngleY", 100, "TUTORIAL", None)],
        vec![
            chain_stage(
                setting(0.9, Some((0.9, 1.0)), "EXPORT", Some(BREAST_NOTE)),
                delay_v(0.6, None),
                accel_v(),
                ease_v(),
                25.0,
            ),
            chain_stage(
                setting(0.9, Some((0.9, 1.0)), "EXPORT", Some(BREAST_NOTE)),
                delay_v(0.8, None),
                accel_v(),
                ease_v(),
                25.0,
            ),
        ],
        vec![
            out(
                "ParamBreastY",
                1,
                scale_v(
                    45,
                    "chosen",
                    Some("no breast output scale is attested in the annex"),
                ),
            ),
            out(
                "ParamBreastApart",
                2,
                scale_v(
                    45,
                    "chosen",
                    Some("no breast output scale is attested in the annex"),
                ),
            ),
        ],
    );
    let skirt_sway = preset(
        "skirt-sway",
        "Skirt sway — 3-stage chain",
        "Sway chain for a skirt or hem, hung from the hips anchor. The physics group itself is the documented canonical example; the chain values follow the exported sway class.",
        obj(vec![
            ("class", json!("DOC")),
            (
                "sources",
                json!([
                    "Official physics documentation ('swinging skirt' is the canonical physics-group example)",
                    "Physics annex section 3 (sway-class exported ranges)"
                ]),
            ),
            (
                "notes",
                json!(
                    "No skirt-specific exported ranges were captured; mobility/delay/acceleration follow the sway class and are marked chosen where interpolated."
                ),
            ),
        ]),
        "SkirtAnchor",
        vec![
            inp(
                "ParamBodyAngleX",
                60,
                "DOC",
                Some("torso-input preset shape; the 60/40 split is chosen"),
            ),
            inp("ParamBodyAngleZ", 40, "DOC", None),
        ],
        vec![
            chain_stage(mob_root(), delay_v(0.6, None), accel_v(), ease_v(), 30.0),
            chain_stage(mob_mid(0.99), delay_v(0.8, None), accel_v(), ease_v(), 30.0),
            chain_stage(mob_tip(), delay_v(1.0, None), accel_v(), ease_v(), 30.0),
        ],
        vec![
            out(
                "ParamSkirtSway1",
                1,
                scale_v(5, "EXPORT", Some("sway-class graduated start")),
            ),
            out(
                "ParamSkirtSway2",
                2,
                scale_v(42, "chosen", Some("graduated midpoint")),
            ),
            out(
                "ParamSkirtSway3",
                3,
                scale_v(90, "EXPORT", Some("sway-class graduated end")),
            ),
        ],
    );

    let files: Vec<(&str, Value)> = vec![
        ("base-humanoid.json", base),
        ("hair-sway-2step.json", hair_sway_2),
        ("hair-sway-3step.json", hair_sway_3),
        ("hair-bounce.json", hair_bounce),
        ("breast-x.json", breast_x),
        ("breast-y.json", breast_y),
        ("skirt-sway.json", skirt_sway),
    ];
    std::fs::create_dir_all(out_dir).expect("create templates dir");
    for (fname, doc) in &files {
        std::fs::write(
            format!("{out_dir}/{fname}"),
            format!("{}\n", pyjson::dumps_indent1(doc)),
        )
        .expect("write template");
        println!("wrote {fname}");
    }
}
