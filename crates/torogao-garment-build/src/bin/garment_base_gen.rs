//! garment-base-gen — the F1 fixture generator.
//!
//! Builds the canonical-base fixture GLB for the generic
//! tranche fixture: an ellipse-loft body whose sections
//! realize `seed-body-generic`'s quantities (its station
//! circumferences are the loft's control values), skinned to
//! the canonical 65-joint skeleton (meshfit CANONICAL_JOINTS,
//! verbatim names, parents, and order). A constructed
//! fixture in the estate's synthetic-base tradition
//! (meshfit's `synthetic_base_glb` precedent): no real GLB
//! realizes the seed document's round-number quantities, so
//! F1's self-consistency requires a constructed body. Also
//! emits the resolved bikini-brief document (torogao-garment
//! resolve, defaults) the fixture build consumes.

use std::collections::HashMap;

use serde_json::{json, Map, Value};
use torogao_meshfit::glb_build::BinSink;
use torogao_meshfit::skeleton::CANONICAL_JOINTS;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts: HashMap<String, String> = HashMap::new();
    let mut i = 0;
    while i + 1 < args.len() {
        if let Some(k) = args[i].strip_prefix("--") {
            opts.insert(k.to_string(), args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    let body_path = opts.get("body").expect("--body");
    let template_path = opts.get("template").expect("--template");
    let out_dir = opts.get("out-dir").expect("--out-dir");
    std::fs::create_dir_all(out_dir).unwrap();

    // Resolved fixture document (dialect B, the garment
    // crates' writer — the builder verifies it via the B
    // read path, exactly like the cast fixture).
    let body_text = std::fs::read_to_string(body_path).unwrap();
    let template_text = std::fs::read_to_string(template_path).unwrap();
    let body = torogao_garment::template::Body::parse(&body_text).unwrap();
    let template = torogao_garment::template::Template::parse(&template_text).unwrap();
    let resolved = torogao_garment::template::resolve(&template, &body, &Map::new()).unwrap();
    let resolved_text = torogao_garment::to_canonical_json(&resolved);
    let resolved_freeze = torogao_garment::sha256_hex(resolved_text.as_bytes());
    std::fs::write(
        format!("{out_dir}/resolved-bikini-brief.json"),
        &resolved_text,
    )
    .unwrap();
    println!("resolved-bikini-brief freeze: {resolved_freeze}");

    let glb = build_base_glb();
    let path = format!("{out_dir}/seed-base.glb");
    std::fs::write(&path, &glb).unwrap();
    println!(
        "seed-base.glb sha256: {}",
        torogao_garment_build::canonical::sha256_hex(&glb)
    );
}

/// Joint world positions for the 1.68 m seed body, in
/// CANONICAL_JOINTS order.
fn joint_positions() -> Vec<[f64; 3]> {
    let mut p: Vec<[f64; 3]> = vec![
        [0.0, 0.92, 0.0],    // Hips
        [0.0, 1.04, 0.0],    // Spine
        [0.0, 1.16, 0.0],    // Spine1
        [0.0, 1.28, 0.0],    // Spine2
        [0.0, 1.40, 0.0],    // Neck
        [0.0, 1.50, 0.0],    // Head
        [0.0, 1.68, 0.0],    // HeadTop_End
        [0.09, 1.37, 0.0],   // LeftShoulder
        [0.24, 1.37, 0.0],   // LeftArm
        [0.49, 1.37, 0.0],   // LeftForeArm
        [0.66, 1.37, 0.0],   // LeftHand
        [0.70, 1.36, 0.03],  // LeftHandThumb1
        [0.73, 1.355, 0.045],
        [0.76, 1.35, 0.055],
        [0.79, 1.345, 0.06],
        [0.71, 1.37, 0.02], // LeftHandIndex1
        [0.75, 1.37, 0.02],
        [0.78, 1.37, 0.02],
        [0.81, 1.37, 0.02],
        [0.71, 1.37, 0.0], // LeftHandMiddle1
        [0.75, 1.37, 0.0],
        [0.79, 1.37, 0.0],
        [0.83, 1.37, 0.0],
        [0.71, 1.37, -0.02], // LeftHandRing1
        [0.75, 1.37, -0.02],
        [0.78, 1.37, -0.02],
        [0.81, 1.37, -0.02],
        [0.70, 1.37, -0.04], // LeftHandPinky1
        [0.73, 1.37, -0.04],
        [0.76, 1.37, -0.04],
        [0.79, 1.37, -0.04],
        [0.095, 0.90, 0.0], // LeftUpLeg
        [0.10, 0.48, 0.0],  // LeftLeg
        [0.10, 0.10, 0.01], // LeftFoot
        [0.10, 0.07, 0.09], // LeftToeBase
        [0.10, 0.07, 0.19], // LeftToe_End
        [-0.09, 1.37, 0.0], // RightShoulder
    ];
    // Right arm + fingers mirror the left.
    for i in 8..31 {
        let q = p[i];
        p.push([-q[0], q[1], q[2]]);
    }
    p.push([-0.095, 0.90, 0.0]); // RightUpLeg
    p.push([-0.10, 0.48, 0.0]);
    p.push([-0.10, 0.10, 0.01]);
    p.push([-0.10, 0.07, 0.09]);
    p.push([-0.10, 0.07, 0.19]);
    assert_eq!(p.len(), 65);
    p
}

fn joint_index(name: &str) -> usize {
    CANONICAL_JOINTS
        .iter()
        .position(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no joint {name}"))
}

/// Linear blend between the two bracketing stops of a joint
/// chain: returns (joint_a, w_a, joint_b, w_b).
fn blend(stops: &[(f64, usize)], x: f64) -> (usize, f32, usize, f32) {
    if x <= stops[0].0 {
        return (stops[0].1, 1.0, stops[0].1, 0.0);
    }
    for w in stops.windows(2) {
        let (x0, j0) = w[0];
        let (x1, j1) = w[1];
        if x <= x1 {
            let t = ((x - x0) / (x1 - x0)) as f32;
            return (j0, 1.0 - t, j1, t);
        }
    }
    let last = stops[stops.len() - 1];
    (last.1, 1.0, last.1, 0.0)
}

fn interp(control: &[(f64, f64)], x: f64) -> f64 {
    if x <= control[0].0 {
        return control[0].1;
    }
    for w in control.windows(2) {
        if x <= w[1].0 {
            let t = (x - w[0].0) / (w[1].0 - w[0].0);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    control[control.len() - 1].1
}

/// Ellipse semi-axis a for circumference C at axis ratio
/// k = b/a (Ramanujan: C = pi * a * g(k)).
fn ellipse_a(c: f64, k: f64) -> f64 {
    let g = 3.0 * (1.0 + k) - ((3.0 + k) * (1.0 + 3.0 * k)).sqrt();
    c / (std::f64::consts::PI * g)
}

struct PartBuilder {
    positions: Vec<[f32; 3]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl PartBuilder {
    fn new() -> Self {
        PartBuilder {
            positions: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            indices: Vec::new(),
        }
    }

    /// Append one ring of `seg` points; `point(t)` gives the
    /// position at parameter t in [0, 2pi), `skin` its joint
    /// blend. Consecutive rings are joined by quad strips.
    fn ring(&mut self, seg: usize, point: impl Fn(f64) -> [f64; 3], skin: (usize, f32, usize, f32)) {
        let base = self.positions.len() as u32;
        let prev_rings = if self.positions.is_empty() {
            None
        } else {
            Some(base - seg as u32)
        };
        for i in 0..seg {
            let t = std::f64::consts::TAU * i as f64 / seg as f64;
            let p = point(t);
            self.positions
                .push([p[0] as f32, p[1] as f32, p[2] as f32]);
            self.joints
                .push([skin.0 as u16, skin.2 as u16, 0, 0]);
            self.weights.push([skin.1, skin.3, 0.0, 0.0]);
        }
        if let Some(prev) = prev_rings {
            for i in 0..seg {
                let i2 = (i + 1) % seg;
                let a = prev + i as u32;
                let b = prev + i2 as u32;
                let c = base + i2 as u32;
                let d = base + i as u32;
                self.indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
    }
}

fn build_base_glb() -> Vec<u8> {
    let positions = joint_positions();
    let seg = 48usize;

    // Torso tube.
    let torso_c: &[(f64, f64)] = &[
        (0.80, 0.88),
        (0.84, 0.905),
        (0.92, 0.92),
        (1.00, 0.68),
        (1.08, 0.695),
        (1.16, 0.72),
        (1.24, 0.74),
        (1.32, 0.86),
        (1.40, 0.55),
        (1.46, 0.36),
        (1.50, 0.34),
    ];
    let torso_stops: Vec<(f64, usize)> = [
        (0.92, "Hips"),
        (1.04, "Spine"),
        (1.16, "Spine1"),
        (1.28, "Spine2"),
        (1.40, "Neck"),
        (1.50, "Head"),
    ]
    .iter()
    .map(|(z, n)| (*z, joint_index(n)))
    .collect();
    let mut torso = PartBuilder::new();
    let mut z = 0.80;
    while z <= 1.501 {
        let c = interp(torso_c, z);
        let a = ellipse_a(c, 0.7076);
        let b = 0.7076 * a;
        let skin = blend(&torso_stops, z);
        torso.ring(seg, |t| [a * t.sin(), z, b * t.cos()], skin);
        z += 0.04;
    }

    // Leg tubes.
    let leg_c: &[(f64, f64)] = &[
        (0.08, 0.215),
        (0.10, 0.22),
        (0.25, 0.28),
        (0.40, 0.36),
        (0.55, 0.44),
        (0.70, 0.54),
        (0.80, 0.50),
        (0.86, 0.40),
    ];
    let make_leg = |side: f64, up: &str, leg: &str, foot: &str| {
        let stops: Vec<(f64, usize)> = [
            (0.10, joint_index(foot)),
            (0.48, joint_index(leg)),
            (0.90, joint_index(up)),
        ]
        .to_vec();
        let mut part = PartBuilder::new();
        let mut zz = 0.08;
        while zz <= 0.864 {
            let c = interp(leg_c, zz);
            let a = ellipse_a(c, 0.85);
            let b = 0.85 * a;
            // Leg tops tuck inside the pelvis tube (centre
            // 0.08 at the top, 0.095 from z=0.80 down).
            let cx = side
                * if zz >= 0.80 {
                    0.095 + (0.08 - 0.095) * (zz - 0.80) / 0.06
                } else {
                    0.095
                };
            let skin = blend(&stops, zz);
            part.ring(seg, |t| [cx + a * t.sin(), zz, b * t.cos()], skin);
            zz += 0.0435;
        }
        part
    };
    let leg_l = make_leg(1.0, "LeftUpLeg", "LeftLeg", "LeftFoot");
    let leg_r = make_leg(-1.0, "RightUpLeg", "RightLeg", "RightFoot");

    // Arm tubes.
    let arm_c: &[(f64, f64)] = &[
        (0.13, 0.30),
        (0.24, 0.28),
        (0.38, 0.26),
        (0.49, 0.24),
        (0.60, 0.20),
        (0.70, 0.15),
    ];
    let make_arm = |side: f64, shoulder: &str, arm: &str, fore: &str, hand: &str| {
        let stops: Vec<(f64, usize)> = [
            (0.09, joint_index(shoulder)),
            (0.24, joint_index(arm)),
            (0.49, joint_index(fore)),
            (0.66, joint_index(hand)),
        ]
        .to_vec();
        let mut part = PartBuilder::new();
        let mut xx = 0.13;
        while xx <= 0.701 {
            let c = interp(arm_c, xx);
            let a = ellipse_a(c, 0.9);
            let b = 0.9 * a;
            let skin = blend(&stops, xx);
            let x = side * xx;
            part.ring(seg, |t| [x, 1.37 + b * t.cos(), a * t.sin()], skin);
            xx += 0.0407;
        }
        part
    };
    let arm_l = make_arm(1.0, "LeftShoulder", "LeftArm", "LeftForeArm", "LeftHand");
    let arm_r = make_arm(-1.0, "RightShoulder", "RightArm", "RightForeArm", "RightHand");

    let parts: Vec<(&str, PartBuilder)> = vec![
        ("Body_Torso", torso),
        ("Body_Leg_L", leg_l),
        ("Body_Leg_R", leg_r),
        ("Body_Arm_L", arm_l),
        ("Body_Arm_R", arm_r),
    ];

    // Buffers.
    let mut sink = BinSink::new();
    let mut meshes_json: Vec<Value> = Vec::new();
    for (name, part) in &parts {
        let acc_pos = sink.accessor_vec3(&part.positions);
        let acc_j = sink.accessor_vec4_u16(&part.joints);
        let acc_w = sink.accessor_vec4_f32(&part.weights);
        let acc_i = sink.accessor_indices(&part.indices);
        meshes_json.push(json!({
            "name": name,
            "primitives": [{
                "attributes": {"POSITION": acc_pos, "JOINTS_0": acc_j, "WEIGHTS_0": acc_w},
                "indices": acc_i,
            }],
            "extras": {"targetNames": []},
        }));
    }
    let ibms: Vec<[f32; 16]> = positions
        .iter()
        .map(|p| {
            let mut m = [0.0f32; 16];
            m[0] = 1.0;
            m[5] = 1.0;
            m[10] = 1.0;
            m[15] = 1.0;
            m[12] = -p[0] as f32;
            m[13] = -p[1] as f32;
            m[14] = -p[2] as f32;
            m
        })
        .collect();
    let acc_ibm = sink.accessor_mat4(&ibms);
    let buffer_views = sink.buffer_views().to_vec();
    let accessors = sink.accessors().to_vec();
    let bin = sink.bin().to_vec();

    // Nodes: 65 joint nodes, then one mesh node per part.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); 65];
    for (i, (_, parent)) in CANONICAL_JOINTS.iter().enumerate() {
        if let Some(p) = parent {
            children[*p].push(i);
        }
    }
    let mut nodes: Vec<Value> = Vec::new();
    for (i, (name, parent)) in CANONICAL_JOINTS.iter().enumerate() {
        let world = positions[i];
        let local = match parent {
            Some(p) => {
                let pw = positions[*p];
                [world[0] - pw[0], world[1] - pw[1], world[2] - pw[2]]
            }
            None => world,
        };
        let mut node = Map::new();
        node.insert("name".into(), json!(name));
        node.insert("translation".into(), json!([local[0], local[1], local[2]]));
        if !children[i].is_empty() {
            node.insert("children".into(), json!(children[i]));
        }
        nodes.push(Value::Object(node));
    }
    let mut scene_nodes: Vec<Value> = vec![json!(0)];
    for (mi, (name, _)) in parts.iter().enumerate() {
        nodes.push(json!({"name": name, "mesh": mi, "skin": 0}));
        scene_nodes.push(json!(65 + mi));
    }
    let doc = json!({
        "asset": {"version": "2.0", "generator": "garment-base-gen/0.1.0"},
        "scene": 0,
        "scenes": [{"nodes": scene_nodes}],
        "nodes": nodes,
        "meshes": meshes_json,
        "skins": [{
            "joints": (0..65).collect::<Vec<usize>>(),
            "inverseBindMatrices": acc_ibm,
            "skeleton": 0,
        }],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let json_bytes = serde_json::to_vec(&doc).unwrap();
    let json_pad = (4 - json_bytes.len() % 4) % 4;
    let bin_pad = (4 - bin.len() % 4) % 4;
    let total = 12 + 8 + json_bytes.len() + json_pad + 8 + bin.len() + bin_pad;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&((json_bytes.len() + json_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend(std::iter::repeat(b' ').take(json_pad));
    out.extend_from_slice(&((bin.len() + bin_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out.extend(std::iter::repeat(0u8).take(bin_pad));
    out
}
