//! Bench-puppet proof for the strand-physics compiler:
//! a schema describing the c1-bench puppet's Strand is
//! compiled, the node is spliced into a bench-shaped INP
//! payload, the payload is packed into the INX container,
//! and the estate's own loader (`torogao_rig::load_inp`)
//! must hand back every compiled field exactly — the
//! schema → INP → parsed-back field-equality gate.

use serde_json::{Value, json};
use torogao_creator::strand_physics::{
    CompileGlobals, FeatureTimers, PeriodSource, StrandSchema, compile_schema,
};
use torogao_rig::model::NodeKind;

/// The bench strand, as in the module's unit tests.
const BENCH_SCHEMA: &str = r#"{
    "format": "torogao-strand-physics/1",
    "physics_weight": 75,
    "strands": [{
        "name": "strand",
        "layer": "Strand",
        "role": "side",
        "centreline": [[82, -96], [82, -43], [82, 10]],
        "radius_px": 30,
        "range_px": 16,
        "period_s": 1.15,
        "period_source": "authored",
        "phase_rad": 0.6,
        "gain": 1.0,
        "damping": 1.0,
        "head_weight": 55,
        "output_param_uuid": 2003,
        "output_param_name": "HairSway",
        "pins": [{"center": [82, -43], "fixed_radius_px": 8,
                  "release_radius_px": 26}]
    }]
}"#;

/// The canonical 1x1 transparent PNG: the container's one
/// texture slot. Dimensions do not matter to the loader;
/// the part references the slot, not the pixels.
const PNG_1X1: [u8; 67] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn node_base(uuid: u32, name: &str, type_: &str) -> Value {
    json!({
        "type": type_, "uuid": uuid, "name": name, "enabled": true,
        "zsort": 0.0,
        "transform": {"trans": [0, 0, 0], "rot": [0, 0, 0], "scale": [1, 1]},
        "lockToRoot": false,
    })
}

/// The bench Strand part: grid xs [70,82,94], ys
/// [-96,-43,10], origin (82,-96), texture slot 0.
fn strand_part() -> Value {
    let mut part = node_base(1014, "Strand", "Part");
    part["zsort"] = json!(21.0);
    part["mesh"] = json!({
        "verts": [70, -96, 82, -96, 94, -96,
                  70, -43, 82, -43, 94, -43,
                  70, 10, 82, 10, 94, 10],
        "uvs": [0, 0, 0.5, 0, 1, 0,
                0, 0.5, 0.5, 0.5, 1, 0.5,
                0, 1, 0.5, 1, 1, 1],
        "indices": [0, 1, 3, 3, 1, 4, 1, 2, 4, 4, 2, 5,
                    3, 4, 6, 6, 4, 7, 4, 5, 7, 7, 5, 8],
        "origin": [82, -96],
    });
    part["textures"] = json!([0, -1, -1]);
    part["blend_mode"] = json!("Normal");
    part["opacity"] = json!(1.0);
    part["mask_threshold"] = json!(0.5);
    part["tint"] = json!([1, 1, 1]);
    part["screenTint"] = json!([0, 0, 0]);
    part["emissionStrength"] = json!(1.0);
    part
}

/// Deform keyforms over the sway axis [-1, 0, 1]: row
/// weights (0, 0.5, 1) x tip travel, as the bench authors.
/// The value shape is [axis x][axis y][vertex][xy] — the
/// scalar param's y axis has the single point 0.
fn sway_values(tip_travel: f64) -> Value {
    let keyform = |s: f64| {
        let mut verts: Vec<Value> = Vec::new();
        for row_weight in [0.0, 0.5, 1.0] {
            for _ in 0..3 {
                verts.push(json!([tip_travel * row_weight * s, 0.0]));
            }
        }
        json!([Value::Array(verts)])
    };
    json!([keyform(-1.0), keyform(0.0), keyform(1.0)])
}

fn sway_param(uuid: u32, name: &str, tip_travel: f64) -> Value {
    json!({
        "uuid": uuid, "name": name, "is_vec2": false,
        "min": [-1, 0], "max": [1, 0], "defaults": [0, 0],
        "axis_points": [[-1, 0, 1], [0]],
        "bindings": [{
            "node": 1014, "param_name": "deform",
            "interpolate_mode": "Linear",
            "values": sway_values(tip_travel),
            "isSet": [[true], [true], [true]],
        }],
    })
}

/// Pack a payload + one texture into the INX container,
/// byte-shaped like the bench's `pack_inp`.
fn pack_inp(payload: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(payload).expect("payload serializes");
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(&(PNG_1X1.len() as u32).to_be_bytes());
    out.push(0);
    out.extend_from_slice(&PNG_1X1);
    out
}

fn bench_payload(physics_nodes: Vec<Value>, params: Vec<Value>) -> Value {
    let mut children = vec![strand_part()];
    children.extend(physics_nodes);
    let mut root = node_base(1001, "Root", "Node");
    root["children"] = Value::Array(children);
    json!({
        "meta": {"name": "C1 Bench Puppet (strand-physics slice)",
                 "version": "INP 0.8", "rigger": "lane-d", "artist": "lane-d"},
        "physics": {"pixelsPerMeter": 1000.0, "gravity": 9.8},
        "nodes": root,
        "param": params,
        "automation": null,
        "animations": {},
        "groups": [],
    })
}

#[test]
fn bench_puppet_round_trip_is_field_exact() {
    let schema = StrandSchema::from_json(BENCH_SCHEMA).expect("schema parses");
    let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
    let strand = &compiled.strands[0];
    let payload = bench_payload(
        vec![strand.node_json(1015)],
        vec![sway_param(2003, "HairSway", 16.0)],
    );
    let inx = pack_inp(&payload);
    let puppet = torogao_rig::load_inp(&inx).expect("the loader accepts the puppet");

    // The globals the period was inverted against landed.
    assert_eq!(puppet.pixels_per_meter, 1000.0);
    assert_eq!(puppet.gravity, 9.8);

    let node = puppet
        .nodes
        .iter()
        .find(|n| n.name == "strandPhys")
        .expect("the physics node survives the load");
    let NodeKind::Physics(phys) = node.kind else {
        panic!("strandPhys is not a physics node: {:?}", node.kind);
    };
    // The output parameter resolves, and its binding
    // survived: the output is consumed (the section 9
    // wiring half of the physics gate).
    let param = &puppet.params[phys.param];
    assert_eq!(param.uuid, 2003);
    assert_eq!(param.name, "HairSway");
    assert_eq!(param.bindings.len(), 1, "the deform binding was dropped");

    // Field equality against the compiled constants.
    assert!(!phys.spring, "Pendulum compiles to the rigid model");
    assert_eq!(
        phys.map_mode,
        torogao_rig::model::PhysicsMapMode::AngleLength
    );
    assert_eq!(phys.gravity, 1.0);
    assert!(
        (phys.length - strand.length_units as f32).abs() < 0.05,
        "length {} vs compiled {}",
        phys.length,
        strand.length_units
    );
    assert_eq!(phys.frequency, 1.0);
    assert_eq!(phys.angle_damping, 0.5);
    assert_eq!(phys.length_damping, 0.5);
    assert!(
        (phys.output_scale.x - strand.output_scale[0] as f32).abs() < 0.01,
        "output_scale.x {} vs compiled {}",
        phys.output_scale.x,
        strand.output_scale[0]
    );
    assert_eq!(phys.output_scale.x, phys.output_scale.y);
    assert!(!phys.local_only);
}

#[test]
fn seeded_spring_strand_round_trips_beside_the_bench_strand() {
    // A second strand: the back hair, a spring pendulum
    // whose period is seeded from the Phase 12 hair timer.
    let timers = FeatureTimers::from_json(
        r#"{"hair": {"period_ms": 5007.8, "delta_energy": 0.44, "method": "fft"}}"#,
    )
    .expect("timers parse");
    let mut schema = StrandSchema::from_json(BENCH_SCHEMA).expect("schema parses");
    let mut back = schema.strands[0].clone();
    back.name = "hair_back".to_string();
    back.layer = "HairBack".to_string();
    back.model = torogao_creator::strand_physics::StrandModel::SpringPendulum;
    back.period_source = PeriodSource::MeasuredTimer;
    back.period_feature = Some("hair".to_string());
    back.period_s = None;
    back.output_param_uuid = 2004;
    back.output_param_name = "HairSwingBack".to_string();
    back.pins.clear();
    schema.strands.push(back);
    assert_eq!(schema.seed_periods(&timers).expect("seeding works"), 1);

    let compiled = compile_schema(&schema, CompileGlobals::default()).expect("compiles");
    let payload = bench_payload(
        vec![
            compiled.strands[0].node_json(1015),
            compiled.strands[1].node_json(1016),
        ],
        vec![
            sway_param(2003, "HairSway", 16.0),
            sway_param(2004, "HairSwingBack", 6.0),
        ],
    );
    let inx = pack_inp(&payload);
    let puppet = torogao_rig::load_inp(&inx).expect("the loader accepts the puppet");

    let node = puppet
        .nodes
        .iter()
        .find(|n| n.name == "hair_backPhys")
        .expect("the spring node survives the load");
    let NodeKind::Physics(phys) = node.kind else {
        panic!("hair_backPhys is not a physics node");
    };
    assert!(phys.spring, "SpringPendulum compiles to the spring model");
    assert_eq!(puppet.params[phys.param].uuid, 2004);
    // frequency carries the measured period: 1 / 5.0078 Hz.
    assert!(
        (phys.frequency - (1.0 / 5.0078) as f32).abs() < 0.001,
        "frequency {} vs {}",
        phys.frequency,
        1.0 / 5.0078
    );
    assert!(
        (phys.length - compiled.strands[1].length_units as f32).abs() < 0.5,
        "length {} vs compiled {}",
        phys.length,
        compiled.strands[1].length_units
    );
}
