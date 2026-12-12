//! Verdict-artefact generator for the G-4 deterministic IK
//! module: poses the named probe rig `ik-probe/1` through
//! the IK stage and writes two GLBs — the FK pose and the
//! IK-solved pose — for the verdict pack's before/after
//! stills.
//!
//! Usage: `ik_verdict <out-dir>` — writes
//! `ik-probe-fk.glb` and `ik-probe-ik.glb` into the
//! directory and prints the stage report (per-chain named
//! statuses) as JSON on stdout.
//!
//! The probe rig is a construction-class test figure: a
//! standing body with one two-bone arm chain (shoulder /
//! elbow / wrist, pole placed behind the arm — elbows
//! back, per pole discipline) and one look-at chain on the
//! head. Segments render as boxes between joint positions;
//! the gaze renders as a thin ray box along the forward.
//! The pole point is a target, not a body joint, and is
//! not drawn.

use std::collections::BTreeMap;
use std::path::PathBuf;

use torogao_format::ik::{IkPoint, IkStage, LookAtChain, TwoBoneChain};

/// The probe rig's FK joint positions.
fn probe_pose() -> BTreeMap<String, IkPoint> {
    BTreeMap::from([
        ("hips".to_string(), [0.0, 1.00, 0.0]),
        ("spine".to_string(), [0.0, 1.24, 0.0]),
        ("neck".to_string(), [0.0, 1.47, 0.0]),
        ("head".to_string(), [0.0, 1.60, 0.0]),
        ("shoulder.R".to_string(), [-0.21, 1.42, 0.0]),
        ("elbow.R".to_string(), [-0.30, 1.16, 0.04]),
        ("wrist.R".to_string(), [-0.34, 0.90, 0.07]),
        ("elbow_pole.R".to_string(), [-0.52, 1.16, -0.30]),
        ("hip.L".to_string(), [0.10, 0.97, 0.0]),
        ("knee.L".to_string(), [0.11, 0.52, 0.03]),
        ("ankle.L".to_string(), [0.11, 0.05, 0.0]),
        ("hip.R".to_string(), [-0.10, 0.97, 0.0]),
        ("knee.R".to_string(), [-0.11, 0.52, 0.03]),
        ("ankle.R".to_string(), [-0.11, 0.05, 0.0]),
    ])
}

/// Bone segments to draw, as joint-name pairs.
const BONES: [(&str, &str); 12] = [
    ("hips", "spine"),
    ("spine", "neck"),
    ("neck", "head"),
    ("spine", "shoulder.R"),
    ("shoulder.R", "elbow.R"),
    ("elbow.R", "wrist.R"),
    ("hips", "hip.L"),
    ("hip.L", "knee.L"),
    ("knee.L", "ankle.L"),
    ("hips", "hip.R"),
    ("hip.R", "knee.R"),
    ("knee.R", "ankle.R"),
];

/// Joints drawn as marker cubes (the pole is not a joint).
const DRAWN_JOINTS: [&str; 13] = [
    "hips",
    "spine",
    "neck",
    "head",
    "shoulder.R",
    "elbow.R",
    "wrist.R",
    "hip.L",
    "knee.L",
    "ankle.L",
    "hip.R",
    "knee.R",
    "ankle.R",
];

fn sub(a: IkPoint, b: IkPoint) -> IkPoint {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: IkPoint, b: IkPoint) -> IkPoint {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: IkPoint, s: f64) -> IkPoint {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: IkPoint, b: IkPoint) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: IkPoint, b: IkPoint) -> IkPoint {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: IkPoint) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: IkPoint) -> IkPoint {
    scale(a, 1.0 / length(a))
}

/// One mesh under construction.
#[derive(Default)]
struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    color: [f64; 4],
}

/// Appends one box (24 verts, flat normals, 36 indices)
/// centred at `centre`, with local axes `u`, `v`, `w` and
/// half-extents `hu`, `hv`, `hw`.
#[allow(clippy::too_many_arguments)]
fn push_box(
    mesh: &mut MeshData,
    centre: IkPoint,
    u: IkPoint,
    v: IkPoint,
    w: IkPoint,
    hu: f64,
    hv: f64,
    hw: f64,
) {
    let axes = [u, v, w];
    let halves = [hu, hv, hw];
    for face in 0..6 {
        let axis = face / 2;
        let sign = if face % 2 == 0 { 1.0 } else { -1.0 };
        let n = scale(axes[axis], sign);
        let others = [(axis + 1) % 3, (axis + 2) % 3];
        let base = mesh.positions.len() as u32;
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let mut p = add(centre, scale(axes[axis], sign * halves[axis]));
            p = add(p, scale(axes[others[0]], su * halves[others[0]]));
            p = add(p, scale(axes[others[1]], sv * halves[others[1]]));
            mesh.positions.push([p[0] as f32, p[1] as f32, p[2] as f32]);
            mesh.normals.push([n[0] as f32, n[1] as f32, n[2] as f32]);
        }
        // Winding flips with the face sign so every face
        // points outward.
        if sign > 0.0 {
            mesh.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            mesh.indices
                .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
}

/// Appends a segment box between two joint positions.
fn push_segment(mesh: &mut MeshData, p0: IkPoint, p1: IkPoint, half_thickness: f64) {
    let axis = sub(p1, p0);
    let len = length(axis);
    let w = unit(axis);
    // Any stable perpendicular pair around the axis.
    let seed = if dot(w, [0.0, 1.0, 0.0]).abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = unit(cross(seed, w));
    let v = cross(w, u);
    let centre = scale(add(p0, p1), 0.5);
    push_box(
        mesh,
        centre,
        u,
        v,
        w,
        half_thickness,
        half_thickness,
        len / 2.0,
    );
}

/// Builds one GLB: the rig posed by `pose`, with the gaze
/// ray drawn from the head along `gaze_forward`.
fn build_glb(pose: &BTreeMap<String, IkPoint>, gaze_forward: IkPoint) -> Vec<u8> {
    let mut rig = MeshData {
        color: [0.62, 0.66, 0.72, 1.0],
        ..Default::default()
    };
    for (a, b) in BONES {
        push_segment(&mut rig, pose[a], pose[b], 0.030);
    }
    for name in DRAWN_JOINTS {
        push_box(
            &mut rig,
            pose[name],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            0.036,
            0.036,
            0.036,
        );
    }
    let mut gaze = MeshData {
        color: [1.0, 0.45, 0.10, 1.0],
        ..Default::default()
    };
    let head = pose["head"];
    push_segment(&mut gaze, head, add(head, scale(gaze_forward, 0.38)), 0.008);
    assemble_glb(&[rig, gaze])
}

/// Serializes meshes into a minimal binary glTF.
fn assemble_glb(meshes: &[MeshData]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut gltf_meshes: Vec<serde_json::Value> = Vec::new();
    let mut materials: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();

    for (i, mesh) in meshes.iter().enumerate() {
        // Positions (with the required min/max).
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let pos_offset = bin.len();
        for p in &mesh.positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        buffer_views.push(serde_json::json!({
            "buffer": 0, "byteOffset": pos_offset,
            "byteLength": mesh.positions.len() * 12, "target": 34962,
        }));
        let pos_accessor = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": buffer_views.len() - 1, "componentType": 5126,
            "count": mesh.positions.len(), "type": "VEC3",
            "min": min, "max": max,
        }));
        // Normals.
        let nor_offset = bin.len();
        for n in &mesh.normals {
            for c in n {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        buffer_views.push(serde_json::json!({
            "buffer": 0, "byteOffset": nor_offset,
            "byteLength": mesh.normals.len() * 12, "target": 34962,
        }));
        let nor_accessor = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": buffer_views.len() - 1, "componentType": 5126,
            "count": mesh.normals.len(), "type": "VEC3",
        }));
        // Indices.
        let idx_offset = bin.len();
        for ix in &mesh.indices {
            bin.extend_from_slice(&ix.to_le_bytes());
        }
        buffer_views.push(serde_json::json!({
            "buffer": 0, "byteOffset": idx_offset,
            "byteLength": mesh.indices.len() * 4, "target": 34963,
        }));
        let idx_accessor = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": buffer_views.len() - 1, "componentType": 5125,
            "count": mesh.indices.len(), "type": "SCALAR",
        }));

        materials.push(serde_json::json!({
            "name": format!("mesh-{i}"),
            "pbrMetallicRoughness": {
                "baseColorFactor": mesh.color,
                "metallicFactor": 0.0,
                "roughnessFactor": 0.85,
            },
        }));
        gltf_meshes.push(serde_json::json!({
            "name": format!("mesh-{i}"),
            "primitives": [{
                "attributes": {"POSITION": pos_accessor, "NORMAL": nor_accessor},
                "indices": idx_accessor,
                "material": i,
            }],
        }));
        nodes.push(serde_json::json!({"mesh": i, "name": format!("mesh-{i}")}));
    }

    let json = serde_json::json!({
        "asset": {"version": "2.0", "generator": "torogao-format ik_verdict example"},
        "scene": 0,
        "scenes": [{"nodes": (0..meshes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": gltf_meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let mut json_bytes = serde_json::to_vec(&json).expect("gltf json serializes");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out: Vec<u8> = Vec::with_capacity(total);
    out.extend_from_slice(&0x4654_6C67_u32.to_le_bytes()); // 'glTF'
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534A_u32.to_le_bytes()); // 'JSON'
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942_u32.to_le_bytes()); // 'BIN\0'
    out.extend_from_slice(&bin);
    out
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: ik_verdict <out-dir>");
    std::fs::create_dir_all(&out_dir).expect("create out dir");

    let pose = probe_pose();
    let stage = IkStage::new(
        vec![TwoBoneChain {
            name: "arm.R".to_string(),
            root: "shoulder.R".to_string(),
            mid: "elbow.R".to_string(),
            end: "wrist.R".to_string(),
            pole: Some("elbow_pole.R".to_string()),
            bend_hint: [0.0, 0.0, -1.0],
        }],
        vec![LookAtChain {
            name: "gaze".to_string(),
            eye: "head".to_string(),
            forward: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
            max_angle_rad: None,
        }],
    )
    .expect("probe stage declares cleanly");

    let arm_target = [-0.48, 1.32, 0.38];
    let gaze_target = [0.9, 1.75, 1.4];
    let targets = BTreeMap::from([
        ("arm.R".to_string(), arm_target),
        ("gaze".to_string(), gaze_target),
    ]);
    let solved = stage
        .apply(0, &pose, &targets)
        .expect("probe stage applies");

    // FK still: declared forward. IK still: solved basis.
    let fk_glb = build_glb(&pose, [0.0, 0.0, 1.0]);
    let ik_glb = build_glb(&solved.joints, solved.look_bases["gaze"].forward);
    std::fs::write(out_dir.join("ik-probe-fk.glb"), &fk_glb).expect("write fk glb");
    std::fs::write(out_dir.join("ik-probe-ik.glb"), &ik_glb).expect("write ik glb");

    let report = serde_json::json!({
        "rig": "ik-probe/1",
        "frame": solved.frame,
        "arm_target": arm_target,
        "gaze_target": gaze_target,
        "wrist_fk": pose["wrist.R"],
        "wrist_ik": solved.joints["wrist.R"],
        "reports": solved
            .reports
            .iter()
            .map(|(name, statuses)| {
                (
                    name.clone(),
                    statuses.iter().map(|s| s.name()).collect::<Vec<_>>(),
                )
            })
            .collect::<BTreeMap<_, _>>(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("report serializes")
    );
}
