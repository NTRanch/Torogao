//! Generate the Torogao P2 physics-preview fixture.
//! Rust port of `tests/fixtures/p2/fixtures/make_physics_fixture.py`.
//!
//! Writes, into the current directory: physics-chain.inx (a
//! three-stage SimplePhysics chain puppet), physics-track.json
//! (240 steps at 60 fps, HeadSway 0.75 Hz sine at 0.85) and
//! rich-track.json (120 steps, HeadTurn 0.5 Hz sine at 0.9).
//! Outputs are byte-identical to the Python generator's.

use serde_json::{Map, Value, json};
use torogao_testkit::{pack_inp, pyjson};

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

fn quad_mesh(w: i64, h: i64) -> Value {
    obj(vec![
        ("verts", json!([-w, -h, w, -h, -w, h, w, h])),
        ("uvs", json!([0, 0, 1, 0, 0, 1, 1, 1])),
        ("indices", json!([0, 1, 2, 2, 1, 3])),
        ("origin", json!([0, 0])),
    ])
}

fn part(uuid: i64, name: &str, mesh: Value) -> Value {
    node(
        uuid,
        name,
        "Part",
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

fn moved(mut n: Value, x: i64, y: i64) -> Value {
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

/// The segment anchors are moved by `-SEG` where SEG = 35.0 is a
/// Python float, so their trans y serializes as -35.0, not -35.
fn moved_seg(mut n: Value) -> Value {
    n.as_object_mut().unwrap().insert(
        "transform".into(),
        obj(vec![
            ("trans", json!([0, -35.0, 0])),
            ("rot", json!([0, 0, 0])),
            ("scale", json!([1, 1])),
        ]),
    );
    n
}

/// Value binding from "[x, y]" keys, as in the Python `vb`.
fn vb(node_uuid: i64, param: &str, values: &[((i64, i64), f64)]) -> Value {
    let max_x = values.iter().map(|((x, _), _)| *x).max().unwrap();
    let max_y = values.iter().map(|((_, y), _)| *y).max().unwrap();
    let mut grid: Vec<Value> = (0..=max_x)
        .map(|_| Value::Array(vec![Value::Null; (max_y + 1) as usize]))
        .collect();
    for ((x, y), v) in values {
        grid[*x as usize][*y as usize] = json!(v);
    }
    let is_set: Vec<Value> = grid
        .iter()
        .map(|row| {
            Value::Array(
                row.as_array()
                    .unwrap()
                    .iter()
                    .map(|_| json!(true))
                    .collect(),
            )
        })
        .collect();
    obj(vec![
        ("node", json!(node_uuid)),
        ("param_name", json!(param)),
        ("values", Value::Array(grid)),
        ("isSet", Value::Array(is_set)),
    ])
}

fn phys(uuid: i64, name: &str, param_uuid: i64, length: f64, angle_damping: f64) -> Value {
    node(
        uuid,
        name,
        "SimplePhysics",
        vec![
            ("param", json!(param_uuid)),
            ("model_type", json!("Pendulum")),
            ("map_mode", json!("AngleLength")),
            ("gravity", json!(1.0)),
            ("length", json!(length)),
            ("frequency", json!(1.0)),
            ("angle_damping", json!(angle_damping)),
            ("length_damping", json!(0.5)),
            ("output_scale", json!([1.0, 1.0])),
            ("local_only", json!(false)),
        ],
    )
}

fn sway_param(uuid: i64, name: &str, rot_uuid: i64) -> Value {
    obj(vec![
        ("uuid", json!(uuid)),
        ("name", json!(name)),
        ("is_vec2", json!(false)),
        ("min", json!([-1, 0])),
        ("max", json!([1, 0])),
        ("defaults", json!([0, 0])),
        ("axis_points", json!([[-1, 0, 1], [0]])),
        (
            "bindings",
            json!([vb(
                rot_uuid,
                "transform.r.z",
                &[((0, 0), -0.6), ((1, 0), 0.0), ((2, 0), 0.6)]
            )]),
        ),
    ])
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round_ties_even() / 1e6
}

fn main() {
    const SEG: f64 = 35.0;
    // uuids: root 1001 body 1010 head_anchor 1020 head 1021 rot1 1022
    // seg2 1023 part2 1024 rot2 1025 seg3 1026 part3 1027 part1 1028
    // phys1..3 1030..1032; params HeadSway 2001, sway 2011..2013.
    let seg3 = moved_seg(node(
        1026,
        "HairSeg3Anchor",
        "Node",
        vec![(
            "children",
            json!([
                phys(1032, "HairPhys3", 2013, SEG, 0.15),
                moved(part(1027, "HairSeg3", quad_mesh(28, 17)), 0, -17),
            ]),
        )],
    ));
    let rot2 = node(1025, "HairRot2", "Node", vec![("children", json!([seg3]))]);
    let seg2 = moved_seg(node(
        1023,
        "HairSeg2Anchor",
        "Node",
        vec![(
            "children",
            json!([
                phys(1031, "HairPhys2", 2012, SEG, 0.15),
                moved(part(1024, "HairSeg2", quad_mesh(32, 17)), 0, -17),
                rot2,
            ]),
        )],
    ));
    let rot1 = node(1022, "HairRot1", "Node", vec![("children", json!([seg2]))]);
    let head_anchor = moved(
        node(
            1020,
            "HeadAnchor",
            "Node",
            vec![(
                "children",
                json!([
                    part(1021, "Head", quad_mesh(50, 40)),
                    moved(part(1028, "HairSeg1", quad_mesh(35, 17)), 0, -17),
                    phys(1030, "HairPhys1", 2011, SEG, 0.15),
                    rot1,
                ]),
            )],
        ),
        0,
        120,
    );
    let nodes = node(
        1001,
        "Root",
        "Node",
        vec![(
            "children",
            json!([part(1010, "Body", quad_mesh(60, 80)), head_anchor]),
        )],
    );
    let params = json!([
        obj(vec![
            ("uuid", json!(2001)),
            ("name", json!("HeadSway")),
            ("is_vec2", json!(false)),
            ("min", json!([-1, 0])),
            ("max", json!([1, 0])),
            ("defaults", json!([0, 0])),
            ("axis_points", json!([[-1, 0, 1], [0]])),
            (
                "bindings",
                json!([
                    vb(
                        1020,
                        "transform.t.x",
                        &[((0, 0), -25.0), ((1, 0), 0.0), ((2, 0), 25.0)]
                    ),
                    vb(
                        1020,
                        "transform.r.z",
                        &[((0, 0), -0.35), ((1, 0), 0.0), ((2, 0), 0.35)]
                    ),
                ]),
            ),
        ]),
        sway_param(2011, "HairSway1", 1022),
        sway_param(2012, "HairSway2", 1025),
        sway_param(2013, "HairSway3", 1027),
    ]);
    let payload = obj(vec![
        (
            "meta",
            obj(vec![
                ("name", json!("Physics Chain Fixture")),
                ("version", json!("INP 0.8")),
                ("rigger", json!("torogao-p2")),
            ]),
        ),
        (
            "physics",
            obj(vec![
                ("pixelsPerMeter", json!(100)),
                ("gravity", json!(9.8)),
            ]),
        ),
        ("nodes", nodes),
        ("param", params),
    ]);
    let mut fake_tex: Vec<u8> = b"\x89PNG\r\n\x1a\n".to_vec();
    fake_tex.extend(std::iter::repeat_n(0u8, 64));
    std::fs::write(
        "physics-chain.inx",
        pack_inp(&payload, &vec![(0, fake_tex)], &[]),
    )
    .expect("write physics-chain.inx");

    let steps = 240;
    let track = obj(vec![
        ("format", json!("torogao-input-track/1")),
        ("fps", json!(60)),
        ("steps", json!(steps)),
        (
            "inputs",
            obj(vec![(
                "HeadSway",
                Value::Array(
                    (0..steps)
                        .map(|i| {
                            json!(round6(
                                0.85 * (2.0 * std::f64::consts::PI * 0.75 * (i as f64 / 60.0))
                                    .sin()
                            ))
                        })
                        .collect(),
                ),
            )]),
        ),
    ]);
    std::fs::write(
        "physics-track.json",
        format!("{}\n", pyjson::dumps_indent1(&track)),
    )
    .expect("write physics-track.json");

    let rich_track = obj(vec![
        ("format", json!("torogao-input-track/1")),
        ("fps", json!(60)),
        ("steps", json!(120)),
        (
            "inputs",
            obj(vec![(
                "HeadTurn",
                Value::Array(
                    (0..120)
                        .map(|i| {
                            json!(round6(
                                0.9 * (2.0 * std::f64::consts::PI * 0.5 * (i as f64 / 60.0)).sin()
                            ))
                        })
                        .collect(),
                ),
            )]),
        ),
    ]);
    std::fs::write(
        "rich-track.json",
        format!("{}\n", pyjson::dumps_indent1(&rich_track)),
    )
    .expect("write rich-track.json");
    println!("physics fixtures written");
}
