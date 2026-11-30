//! Synthetic GLB fixtures, built through the crate's own GLB
//! builder so fixtures and exports share one code path.
//!
//! These builders exist for the gate positive controls and the
//! pipeline dry run: a synthetic canonical base (full 65-joint
//! skeleton, skinned body, face primitive carrying the 28
//! canonical expressions) and a synthetic donor (unskinned
//! generator-style output). They are test support, not shipping
//! geometry — no fixture mesh is a character.

use serde_json::{Value, json};

use crate::glb::GlbDocument;
use crate::glb_build::BinSink;
use crate::morphs::CANONICAL_EXPRESSIONS;
use crate::skeleton::{BONE_RATIOS, CANONICAL_JOINTS, HIPS_HEIGHT_RATIO, NOMINAL_END_BONE_RATIO};

/// A single-triangle GLB (3 VEC3 positions, 3 u16 indices).
pub fn triangle_glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for component in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&component.to_le_bytes());
    }
    for index in [0u16, 1, 2] {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    GlbDocument {
        json: json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 6}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
            ],
            "meshes": [{"name": "tri", "primitives": [{
                "attributes": {"POSITION": 0}, "indices": 1
            }]}],
            "nodes": [{"mesh": 0}],
            "scenes": [{"nodes": [0]}],
            "scene": 0
        }),
        bin,
    }
    .to_bytes()
}

/// An axis-aligned box mesh: positions (8 corners, spanning
/// (0,0,0)..size) and triangle indices. Shared by the measure
/// controls and the fixture GLBs.
pub fn box_mesh(size: [f32; 3]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let [w, h, d] = size;
    let positions = vec![
        [0.0, 0.0, 0.0],
        [w, 0.0, 0.0],
        [w, h, 0.0],
        [0.0, h, 0.0],
        [0.0, 0.0, d],
        [w, 0.0, d],
        [w, h, d],
        [0.0, h, d],
    ];
    let indices = vec![
        0, 1, 2, 0, 2, 3, // back
        5, 4, 7, 5, 7, 6, // front
        4, 0, 3, 4, 3, 7, // left
        1, 5, 6, 1, 6, 2, // right
        3, 2, 6, 3, 6, 7, // top
        4, 5, 1, 4, 1, 0, // bottom
    ];
    (positions, indices)
}

/// Translate a position set by a constant delta.
pub fn translate(positions: &[[f32; 3]], delta: [f32; 3]) -> Vec<[f32; 3]> {
    positions
        .iter()
        .map(|point| {
            [
                point[0] + delta[0],
                point[1] + delta[1],
                point[2] + delta[2],
            ]
        })
        .collect()
}

/// A ring-segmented box: `rings` rectangular rings from y=0 to
/// y=height, plus cap centres. Stands in for a body mesh in the
/// fixture base and donor (enough vertices for correspondence
/// and weight work, box silhouette for M1).
pub fn ring_box(width: f32, height: f32, depth: f32, rings: usize) -> (Vec<[f32; 3]>, Vec<u32>) {
    assert!(rings >= 2, "a ring box needs at least two rings");
    let mut positions = Vec::new();
    for ring in 0..rings {
        let y = height * ring as f32 / (rings - 1) as f32;
        positions.push([-width / 2.0, y, -depth / 2.0]);
        positions.push([width / 2.0, y, -depth / 2.0]);
        positions.push([width / 2.0, y, depth / 2.0]);
        positions.push([-width / 2.0, y, depth / 2.0]);
    }
    let bottom_centre = positions.len() as u32;
    positions.push([0.0, 0.0, 0.0]);
    let top_centre = positions.len() as u32;
    positions.push([0.0, height, 0.0]);
    let mut indices = Vec::new();
    for ring in 0..rings - 1 {
        let a = (ring * 4) as u32;
        let b = ((ring + 1) * 4) as u32;
        for side in 0..4u32 {
            let next = (side + 1) % 4;
            indices.extend_from_slice(&[a + side, b + side, b + next]);
            indices.extend_from_slice(&[a + side, b + next, a + next]);
        }
    }
    for side in 0..4u32 {
        let next = (side + 1) % 4;
        indices.extend_from_slice(&[bottom_centre, next, side]);
        let top_a = (rings - 1) as u32 * 4 + side;
        let top_b = (rings - 1) as u32 * 4 + next;
        indices.extend_from_slice(&[top_centre, top_a, top_b]);
    }
    (positions, indices)
}

/// A pair of vertical open tubes — two legs — with authored
/// radial normals. Stands in for thin limbs in transfer
/// controls: a stance offset between base and donor larger
/// than the tube diameter is the case that collapses
/// nearest-vertex transfer. Vertex layout is tube-major,
/// then ring, then segment: vertex (tube, ring, segment) is
/// at index `((tube * rings) + ring) * segments + segment`.
/// Tube 0 is centred at x = -centre_x, tube 1 at +centre_x.
pub fn tube_pair(
    centre_x: f32,
    radius: f32,
    height: f32,
    rings: usize,
    segments: usize,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
    assert!(
        rings >= 2 && segments >= 3,
        "a tube pair needs rings >= 2 and segments >= 3"
    );
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for tube in 0..2 {
        let cx = if tube == 0 { -centre_x } else { centre_x };
        let base = positions.len() as u32;
        for ring in 0..rings {
            let y = height * ring as f32 / (rings - 1) as f32;
            for segment in 0..segments {
                let angle = std::f32::consts::TAU * segment as f32 / segments as f32;
                let (sin, cos) = angle.sin_cos();
                positions.push([cx + radius * cos, y, radius * sin]);
                normals.push([cos, 0.0, sin]);
            }
        }
        for ring in 0..rings - 1 {
            for segment in 0..segments {
                let next = (segment + 1) % segments;
                let a = base + (ring * segments + segment) as u32;
                let b = base + (ring * segments + next) as u32;
                let c = base + ((ring + 1) * segments + segment) as u32;
                let d = base + ((ring + 1) * segments + next) as u32;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
    }
    (positions, normals, indices)
}

/// Cross-section of one tube ring in the x–z plane: shoelace
/// area (absolute) and the x/z extents, over the ring's
/// vertices in segment order starting at `ring_start`.
pub fn ring_cross_section(
    positions: &[[f32; 3]],
    ring_start: usize,
    segments: usize,
) -> (f32, f32, f32) {
    let ring = &positions[ring_start..ring_start + segments];
    let mut twice_area = 0.0f32;
    let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
    for i in 0..segments {
        let p = ring[i];
        let q = ring[(i + 1) % segments];
        twice_area += p[0] * q[2] - q[0] * p[2];
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_z = min_z.min(p[2]);
        max_z = max_z.max(p[2]);
    }
    (0.5 * twice_area.abs(), max_x - min_x, max_z - min_z)
}

/// Perimeter points of an axis-aligned rectangle (half
/// extents `half_w` × `half_d`), counterclockwise from
/// (-half_w, -half_d), spaced about `step` apart. Corners
/// appear once; the loop closes implicitly.
fn rect_outline(half_w: f32, half_d: f32, step: f32) -> Vec<[f32; 2]> {
    let mut points = Vec::new();
    let sides = [
        ([-half_w, -half_d], [half_w, -half_d]),
        ([half_w, -half_d], [half_w, half_d]),
        ([half_w, half_d], [-half_w, half_d]),
        ([-half_w, half_d], [-half_w, -half_d]),
    ];
    for (from, to) in sides {
        let length = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let count = ((length / step).round() as usize).max(1);
        for i in 0..count {
            let t = i as f32 / count as f32;
            points.push([
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ]);
        }
    }
    points
}

/// A closed box shell: `rect_outline` rings from `y0` to
/// `y1` (inclusive), centred at (`centre_x`, `centre_z`),
/// with triangle-fan caps. Surface-only vertices at fixture
/// density (~`step` spacing) — the density the band and
/// field instruments need to see a genuine 2-D patch.
#[allow(clippy::too_many_arguments)]
pub fn box_shell(
    half_w: f32,
    half_d: f32,
    centre_x: f32,
    centre_z: f32,
    y0: f32,
    y1: f32,
    rings: usize,
    step: f32,
) -> (Vec<[f32; 3]>, Vec<u32>) {
    let outline = rect_outline(half_w, half_d, step);
    let per_ring = outline.len();
    let mut positions = Vec::new();
    for ring in 0..rings {
        let y = y0 + (y1 - y0) * ring as f32 / (rings - 1) as f32;
        for point in &outline {
            positions.push([centre_x + point[0], y, centre_z + point[1]]);
        }
    }
    let mut indices = Vec::new();
    for ring in 0..rings - 1 {
        for i in 0..per_ring {
            let next = (i + 1) % per_ring;
            let a = (ring * per_ring + i) as u32;
            let b = (ring * per_ring + next) as u32;
            let c = ((ring + 1) * per_ring + i) as u32;
            let d = ((ring + 1) * per_ring + next) as u32;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    // Caps: fans around the outline centroid at each end.
    let bottom_centre = positions.len() as u32;
    positions.push([centre_x, y0, centre_z]);
    let top_centre = positions.len() as u32;
    positions.push([centre_x, y1, centre_z]);
    let top_ring = (rings - 1) * per_ring;
    for i in 0..per_ring {
        let next = (i + 1) % per_ring;
        indices.extend_from_slice(&[bottom_centre, next as u32, i as u32]);
        indices.extend_from_slice(&[top_centre, (top_ring + i) as u32, (top_ring + next) as u32]);
    }
    (positions, indices)
}

/// The Phase 4 positive-control fixture: a TRELLIS-style
/// merged donor — a body shell fused with a hair mass behind
/// it in ONE position/index set, no part metadata. The hair
/// sets the merged bounds' back plane (z = −0.32 against the
/// body's −0.12), so bounds-min (W-2) alignment seats the
/// body +0.20 forward in z — the planted mis-seat the Phase 3
/// record measured on the real donor class. The body's own
/// placement is the identity: the true registration is
/// scale 1, translation 0, so both registration methods'
/// errors are read against a known answer.
pub struct MergedFigure {
    /// The merged donor (body faces first, then hair faces).
    pub donor_positions: Vec<[f32; 3]>,
    /// Donor triangle indices.
    pub donor_indices: Vec<u32>,
    /// Faces [0, body_faces) are the planted body.
    pub body_faces: usize,
    /// Faces [body_faces, total) are the planted hair.
    pub hair_faces: usize,
    /// The body shell alone (the rig body part stand-in).
    pub body_positions: Vec<[f32; 3]>,
    /// Body shell indices.
    pub body_indices: Vec<u32>,
    /// The hair shell alone (the rig hair part stand-in).
    pub hair_positions: Vec<[f32; 3]>,
    /// Hair shell indices.
    pub hair_indices: Vec<u32>,
}

/// Build the merged-figure fixture (see [`MergedFigure`]).
pub fn merged_figure() -> MergedFigure {
    // Body: 0.40 wide, 0.24 deep, full height, centred at the
    // origin in x/z — the rig's own placement.
    let (body_positions, body_indices) = box_shell(0.20, 0.12, 0.0, 0.0, 0.0, 1.75, 36, 0.03);
    // Hair: 0.30 wide, 0.185 deep, hanging behind the body
    // from y 0.45 to 1.70, its front wall 15 mm behind the
    // body's back plane, its back plane at z = −0.32.
    let (hair_positions, hair_indices) =
        box_shell(0.15, 0.0925, 0.0, -0.2275, 0.45, 1.70, 26, 0.03);
    let body_faces = body_indices.len() / 3;
    let hair_faces = hair_indices.len() / 3;
    let offset = body_positions.len() as u32;
    let mut donor_positions = body_positions.clone();
    donor_positions.extend_from_slice(&hair_positions);
    let mut donor_indices = body_indices.clone();
    donor_indices.extend(hair_indices.iter().map(|index| index + offset));
    MergedFigure {
        donor_positions,
        donor_indices,
        body_faces,
        hair_faces,
        body_positions,
        body_indices,
        hair_positions,
        hair_indices,
    }
}

fn joint_direction(name: &str) -> [f32; 3] {
    let left = name.starts_with("Left");
    let sign: f32 = if left { 1.0 } else { -1.0 };
    let raw: [f32; 3] = if name.contains("ToeBase") {
        [0.0, -0.25, 1.0]
    } else if name.contains("Toe_End") {
        [0.0, 0.0, 1.0]
    } else if name.contains("UpLeg") || name.contains("Leg") || name.contains("Foot") {
        [0.0, -1.0, 0.0]
    } else if name.contains("Thumb") {
        [sign * 0.7, -0.3, 0.65]
    } else if name.contains("Shoulder")
        || name.contains("Arm")
        || name.contains("Hand")
        || name.contains("Index")
        || name.contains("Middle")
        || name.contains("Ring")
        || name.contains("Pinky")
    {
        [sign, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let length = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    [raw[0] / length, raw[1] / length, raw[2] / length]
}

/// Canonical joint positions for a character of `height`,
/// laid out in a T-pose from the measured bone ratios. Fixture
/// and test use only — the estate's real base carries its own
/// authored positions.
pub fn canonical_joint_positions(height: f32) -> Vec<[f32; 3]> {
    let mut positions = vec![[0.0; 3]; CANONICAL_JOINTS.len()];
    positions[0] = [0.0, HIPS_HEIGHT_RATIO * height, 0.0];
    for (index, (name, parent)) in CANONICAL_JOINTS.iter().enumerate().skip(1) {
        let parent_index = parent.as_ref().copied().expect("non-root joint");
        let parent_name = CANONICAL_JOINTS[parent_index].0;
        let ratio = BONE_RATIOS
            .iter()
            .find(|(p, j, _)| *p == parent_name && *j == *name)
            .map(|(_, _, ratio)| *ratio)
            .unwrap_or(NOMINAL_END_BONE_RATIO);
        let direction = joint_direction(name);
        let length = ratio * height;
        positions[index] = [
            positions[parent_index][0] + direction[0] * length,
            positions[parent_index][1] + direction[1] * length,
            positions[parent_index][2] + direction[2] * length,
        ];
    }
    positions
}

fn joint_nodes(positions: &[[f32; 3]]) -> Vec<Value> {
    let mut nodes = Vec::with_capacity(positions.len());
    for (index, (name, parent)) in CANONICAL_JOINTS.iter().enumerate() {
        let local = match parent {
            Some(parent_index) => {
                let p = positions[*parent_index];
                [
                    positions[index][0] - p[0],
                    positions[index][1] - p[1],
                    positions[index][2] - p[2],
                ]
            }
            None => positions[index],
        };
        let children: Vec<usize> = CANONICAL_JOINTS
            .iter()
            .enumerate()
            .filter(|(_, (_, candidate_parent))| *candidate_parent == Some(index))
            .map(|(child, _)| child)
            .collect();
        let mut node = json!({ "name": name, "translation": local });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    nodes
}

fn inverse_bind(positions: &[[f32; 3]]) -> Vec<[f32; 16]> {
    positions
        .iter()
        .map(|p| {
            [
                1.0, 0.0, 0.0, 0.0, //
                0.0, 1.0, 0.0, 0.0, //
                0.0, 0.0, 1.0, 0.0, //
                -p[0], -p[1], -p[2], 1.0,
            ]
        })
        .collect()
}

fn weight_row(y: f32, x: f32) -> ([u16; 4], [f32; 4]) {
    // Canonical indices: Hips 0, Spine 1, Spine1 2, Spine2 3,
    // Neck 4, Head 5, LeftUpLeg 31, LeftLeg 32, RightUpLeg 60,
    // RightLeg 61.
    let (a, b, wa, wb) = if y < 0.56 {
        if x < 0.0 {
            (31u16, 32u16, 0.6f32, 0.4f32)
        } else {
            (60, 61, 0.6, 0.4)
        }
    } else if y < 1.02 {
        if x < 0.0 {
            (31, 0, 0.5, 0.5)
        } else {
            (60, 0, 0.5, 0.5)
        }
    } else if y < 1.26 {
        (1, 0, 0.6, 0.4)
    } else if y < 1.50 {
        (3, 2, 0.6, 0.4)
    } else {
        (4, 5, 0.5, 0.5)
    };
    ([a, b, 0, 0], [wa, wb, 0.0, 0.0])
}

/// A miniature of the estate's admitted-rig encoding (Lana's
/// rig, Phase 2): a 5-vertex mesh whose single morph target is
/// a SPARSE-ONLY accessor — no bufferView, the dense base is
/// all zeros, and the nonzero deltas ride in the sparse
/// indices/values views. `sparse_indices` / `sparse_values` are
/// parameters so controls can plant malformed sparse data
/// (out-of-range or non-increasing indices) through the same
/// builder the valid case uses.
pub fn sparse_morph_glb(sparse_indices: &[u32], sparse_values: &[[f32; 3]]) -> Vec<u8> {
    assert_eq!(sparse_indices.len(), sparse_values.len());
    let positions: [[f32; 3]; 5] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.5, 1.5, 0.0],
    ];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let mut bin = Vec::new();
    for vertex in &positions {
        for component in vertex {
            bin.extend_from_slice(&component.to_le_bytes());
        }
    }
    let indices_offset = bin.len();
    for index in &indices {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let sparse_indices_offset = bin.len();
    for index in sparse_indices {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let sparse_values_offset = bin.len();
    for delta in sparse_values {
        for component in delta {
            bin.extend_from_slice(&component.to_le_bytes());
        }
    }
    let sparse_count = sparse_indices.len();
    GlbDocument {
        json: json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 60},
                {"buffer": 0, "byteOffset": indices_offset, "byteLength": 12},
                {"buffer": 0, "byteOffset": sparse_indices_offset,
                 "byteLength": sparse_count * 4},
                {"buffer": 0, "byteOffset": sparse_values_offset,
                 "byteLength": sparse_count * 12}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 5, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
                {"componentType": 5126, "count": 5, "type": "VEC3",
                 "sparse": {
                     "count": sparse_count,
                     "indices": {"bufferView": 2, "componentType": 5125},
                     "values": {"bufferView": 3}
                 }}
            ],
            "meshes": [{"name": "sparseface", "primitives": [{
                "attributes": {"POSITION": 0}, "indices": 1,
                "targets": [{"POSITION": 2}]
            }], "extras": {"targetNames": ["Fac_Test"]}}],
            "nodes": [{"mesh": 0}],
            "scenes": [{"nodes": [0]}],
            "scene": 0
        }),
        bin,
    }
    .to_bytes()
}

/// The synthetic canonical base GLB: 65-joint skeleton, a
/// skinned ring-box body, and a face box carrying all 28
/// canonical expression morphs. Height 1.75.
pub fn synthetic_base_glb() -> Vec<u8> {
    let height = 1.75f32;
    let joint_positions = canonical_joint_positions(height);
    let (body_positions, body_indices) = ring_box(0.40, height, 0.25, 9);
    let body_joints: Vec<[u16; 4]> = body_positions
        .iter()
        .map(|p| weight_row(p[1], p[0]).0)
        .collect();
    let body_weights: Vec<[f32; 4]> = body_positions
        .iter()
        .map(|p| weight_row(p[1], p[0]).1)
        .collect();
    let (face_positions, face_indices) = box_mesh([0.16, 0.22, 0.18]);
    let face_positions = translate(&face_positions, [-0.08, 1.48, -0.09]);
    let face_joints: Vec<[u16; 4]> = vec![[5, 0, 0, 0]; face_positions.len()];
    let face_weights: Vec<[f32; 4]> = vec![[1.0, 0.0, 0.0, 0.0]; face_positions.len()];
    let face_morphs: Vec<Vec<[f32; 3]>> = CANONICAL_EXPRESSIONS
        .iter()
        .enumerate()
        .map(|(slot, _)| vec![[0.0, 0.002 * (slot as f32 + 1.0), 0.0]; face_positions.len()])
        .collect();

    let mut sink = BinSink::new();
    let body_pos = sink.accessor_vec3(&body_positions);
    let body_joints_acc = sink.accessor_vec4_u16(&body_joints);
    let body_weights_acc = sink.accessor_vec4_f32(&body_weights);
    let body_idx = sink.accessor_indices(&body_indices);
    let face_pos = sink.accessor_vec3(&face_positions);
    let face_joints_acc = sink.accessor_vec4_u16(&face_joints);
    let face_weights_acc = sink.accessor_vec4_f32(&face_weights);
    let face_idx = sink.accessor_indices(&face_indices);
    let mut face_targets = Vec::new();
    for deltas in &face_morphs {
        face_targets.push(json!({ "POSITION": sink.accessor_vec3(deltas) }));
    }
    let ibm = sink.accessor_mat4(&inverse_bind(&joint_positions));

    let mut nodes = joint_nodes(&joint_positions);
    let body_node = nodes.len();
    nodes.push(json!({ "name": "body", "mesh": 0, "skin": 0 }));
    let face_node = nodes.len();
    nodes.push(json!({ "name": "face", "mesh": 1, "skin": 0 }));

    let bin_length = sink.bin().len();
    let document = json!({
        "asset": {"version": "2.0", "generator": "torogao-meshfit fixtures"},
        "scene": 0,
        "scenes": [{ "nodes": [0, body_node, face_node] }],
        "nodes": nodes,
        "meshes": [
            { "name": "body", "primitives": [{
                "attributes": {
                    "POSITION": body_pos, "JOINTS_0": body_joints_acc, "WEIGHTS_0": body_weights_acc
                },
                "indices": body_idx
            }]},
            { "name": "face", "primitives": [{
                "attributes": {
                    "POSITION": face_pos, "JOINTS_0": face_joints_acc, "WEIGHTS_0": face_weights_acc
                },
                "indices": face_idx,
                "targets": face_targets
            }], "extras": { "targetNames": CANONICAL_EXPRESSIONS } }
        ],
        "skins": [{
            "joints": (0..CANONICAL_JOINTS.len()).collect::<Vec<usize>>(),
            "inverseBindMatrices": ibm,
            "skeleton": 0
        }],
        "buffers": [{ "byteLength": bin_length.div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors()
    });
    GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    }
    .to_bytes()
}

/// A single-part canonical base (TG-3 regression control,
/// 2026-11-29): the same 65-joint skeleton and ring-box body as
/// [`synthetic_base_glb`], but the figure is ONE skinned part
/// and the 28 canonical expressions live on that part itself.
/// A pipeline run on this base must produce exactly the export
/// the pre-TG-3 single-part code produced — byte for byte —
/// because there is no second part for the multi-part export
/// to carry.
pub fn synthetic_single_part_base_glb() -> Vec<u8> {
    let height = 1.75f32;
    let joint_positions = canonical_joint_positions(height);
    let (body_positions, body_indices) = ring_box(0.40, height, 0.25, 9);
    let body_joints: Vec<[u16; 4]> = body_positions
        .iter()
        .map(|p| weight_row(p[1], p[0]).0)
        .collect();
    let body_weights: Vec<[f32; 4]> = body_positions
        .iter()
        .map(|p| weight_row(p[1], p[0]).1)
        .collect();
    let body_morphs: Vec<Vec<[f32; 3]>> = CANONICAL_EXPRESSIONS
        .iter()
        .enumerate()
        .map(|(slot, _)| vec![[0.0, 0.002 * (slot as f32 + 1.0), 0.0]; body_positions.len()])
        .collect();

    let mut sink = BinSink::new();
    let body_pos = sink.accessor_vec3(&body_positions);
    let body_joints_acc = sink.accessor_vec4_u16(&body_joints);
    let body_weights_acc = sink.accessor_vec4_f32(&body_weights);
    let body_idx = sink.accessor_indices(&body_indices);
    let mut body_targets = Vec::new();
    for deltas in &body_morphs {
        body_targets.push(json!({ "POSITION": sink.accessor_vec3(deltas) }));
    }
    let ibm = sink.accessor_mat4(&inverse_bind(&joint_positions));

    let mut nodes = joint_nodes(&joint_positions);
    let body_node = nodes.len();
    nodes.push(json!({ "name": "body", "mesh": 0, "skin": 0 }));

    let bin_length = sink.bin().len();
    let document = json!({
        "asset": {"version": "2.0", "generator": "torogao-meshfit fixtures"},
        "scene": 0,
        "scenes": [{ "nodes": [0, body_node] }],
        "nodes": nodes,
        "meshes": [
            { "name": "body", "primitives": [{
                "attributes": {
                    "POSITION": body_pos, "JOINTS_0": body_joints_acc, "WEIGHTS_0": body_weights_acc
                },
                "indices": body_idx,
                "targets": body_targets
            }], "extras": { "targetNames": CANONICAL_EXPRESSIONS } }
        ],
        "skins": [{
            "joints": (0..CANONICAL_JOINTS.len()).collect::<Vec<usize>>(),
            "inverseBindMatrices": ibm,
            "skeleton": 0
        }],
        "buffers": [{ "byteLength": bin_length.div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors()
    });
    GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    }
    .to_bytes()
}

/// The synthetic donor GLB: generator-style output — unskinned,
/// two parts (body ring-box, hair box), no skeleton, no morphs.
/// Slightly larger than the synthetic base, as a generator's
/// take on the same character would be.
/// A miniature of the canonical base's encoding (lumen-factory
/// base_blended.glb, factory-line Vela S0, 2026-11-29): ONE mesh
/// with several primitives, the morph targets living on the
/// LAST primitive only, and the names carried once at mesh
/// level in extras.targetNames. `with_targets` false plants the
/// adversarial twin: names at mesh level that no primitive's
/// targets answer to, which intake must still refuse.
/// A miniature of the canonical base's rig shape (factory-line
/// Vela, 2026-11-29): ONE mesh with two skinned primitives —
/// a torso block (y 0.92..1.50) and a leg segment (foot ring,
/// knee ring, hip ring; no shin-interior vertices) — under one
/// 2-joint skin. No single primitive spans the figure, so the
/// separation/registration body reference must be the merged
/// mesh or the shin band read refuses.
pub fn single_mesh_fragmented_rig_glb() -> Vec<u8> {
    fn push(
        bin: &mut Vec<u8>,
        views: &mut Vec<Value>,
        accessors: &mut Vec<Value>,
        bytes: &[u8],
        component: u32,
        count: usize,
        kind: &str,
    ) -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}));
        accessors.push(json!({
            "bufferView": views.len() - 1, "componentType": component,
            "count": count, "type": kind
        }));
        accessors.len() - 1
    }
    fn prim(
        bin: &mut Vec<u8>,
        views: &mut Vec<Value>,
        accessors: &mut Vec<Value>,
        verts: &[[f32; 3]],
    ) -> Value {
        let mut pos_bytes = Vec::new();
        for vertex in verts {
            for component in vertex {
                pos_bytes.extend_from_slice(&component.to_le_bytes());
            }
        }
        let pos = push(bin, views, accessors, &pos_bytes, 5126, verts.len(), "VEC3");
        let mut joint_bytes = Vec::new();
        for _ in verts {
            for v in [0u16, 0, 0, 0] {
                joint_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let joints = push(
            bin,
            views,
            accessors,
            &joint_bytes,
            5123,
            verts.len(),
            "VEC4",
        );
        let mut weight_bytes = Vec::new();
        for _ in verts {
            for v in [1.0f32, 0.0, 0.0, 0.0] {
                weight_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let weights = push(
            bin,
            views,
            accessors,
            &weight_bytes,
            5126,
            verts.len(),
            "VEC4",
        );
        let mut index_bytes = Vec::new();
        for index in [0u16, 1, 2, 0, 2, 3] {
            index_bytes.extend_from_slice(&index.to_le_bytes());
        }
        let idx = push(bin, views, accessors, &index_bytes, 5123, 6, "SCALAR");
        json!({
            "attributes": {"POSITION": pos, "JOINTS_0": joints, "WEIGHTS_0": weights},
            "indices": idx
        })
    }
    let torso: [[f32; 3]; 4] = [
        [-0.2, 0.92, -0.1],
        [0.2, 0.92, -0.1],
        [0.2, 1.50, -0.1],
        [-0.2, 1.50, -0.1],
    ];
    let leg: [[f32; 3]; 4] = [
        [-0.08, 0.01, -0.05],
        [0.08, 0.01, -0.05],
        [0.08, 0.98, -0.05],
        [-0.08, 0.98, -0.05],
    ];
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let prim0 = prim(&mut bin, &mut views, &mut accessors, &torso);
    let prim1 = prim(&mut bin, &mut views, &mut accessors, &leg);
    let mut ibm_bytes = Vec::new();
    for _ in 0..2 {
        for v in [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ] {
            ibm_bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let ibm = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &ibm_bytes,
        5126,
        2,
        "MAT4",
    );
    GlbDocument {
        json: json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": views,
            "accessors": accessors,
            "meshes": [{"name": "BaseMesh", "primitives": [prim0, prim1]}],
            "skins": [{"joints": [0, 1], "inverseBindMatrices": ibm, "skeleton": 0}],
            "nodes": [
                {"name": "Hips", "children": [1]},
                {"name": "Spine"},
                {"name": "BaseMesh", "mesh": 0, "skin": 0}
            ],
            "scenes": [{"nodes": [0, 2]}],
            "scene": 0
        }),
        bin,
    }
    .to_bytes()
}

pub fn multi_primitive_morph_glb(with_targets: bool) -> Vec<u8> {
    let positions: [[f32; 3]; 4] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let deltas: [[f32; 3]; 4] = [[0.0, 0.25, 0.0]; 4];
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let mut bin = Vec::new();
    for vertex in positions.iter().chain(deltas.iter()) {
        for component in vertex {
            bin.extend_from_slice(&component.to_le_bytes());
        }
    }
    let indices_offset = bin.len();
    for index in &indices {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let morph_primitive = if with_targets {
        json!({
            "attributes": {"POSITION": 0}, "indices": 2,
            "targets": [{"POSITION": 1}]
        })
    } else {
        json!({"attributes": {"POSITION": 0}, "indices": 2})
    };
    GlbDocument {
        json: json!({
            "asset": {"version": "2.0"},
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 48},
                {"buffer": 0, "byteOffset": 48, "byteLength": 48},
                {"buffer": 0, "byteOffset": indices_offset, "byteLength": 12}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"}
            ],
            "meshes": [{"name": "BaseMesh", "primitives": [
                {"attributes": {"POSITION": 0}, "indices": 2},
                morph_primitive
            ], "extras": {"targetNames": ["Fac_Test"]}}],
            "nodes": [{"mesh": 0}],
            "scenes": [{"nodes": [0]}],
            "scene": 0
        }),
        bin,
    }
    .to_bytes()
}

pub fn synthetic_donor_glb() -> Vec<u8> {
    let (body_positions, body_indices) = ring_box(0.42, 1.76, 0.26, 9);
    let (hair_positions, hair_indices) = box_mesh([0.24, 0.16, 0.24]);
    let hair_positions = translate(&hair_positions, [-0.12, 1.70, -0.12]);
    let mut sink = BinSink::new();
    let body_pos = sink.accessor_vec3(&body_positions);
    let body_idx = sink.accessor_indices(&body_indices);
    let hair_pos = sink.accessor_vec3(&hair_positions);
    let hair_idx = sink.accessor_indices(&hair_indices);
    let bin_length = sink.bin().len();
    let document = json!({
        "asset": {"version": "2.0", "generator": "synthetic generator"},
        "scene": 0,
        "scenes": [{ "nodes": [0, 1] }],
        "nodes": [{ "mesh": 0 }, { "mesh": 1 }],
        "meshes": [
            { "name": "body", "primitives": [{ "attributes": {"POSITION": body_pos}, "indices": body_idx }] },
            { "name": "hair", "primitives": [{ "attributes": {"POSITION": hair_pos}, "indices": hair_idx }] }
        ],
        "buffers": [{ "byteLength": bin_length.div_ceil(4) * 4 }],
        "bufferViews": sink.buffer_views(),
        "accessors": sink.accessors()
    });
    GlbDocument {
        json: document,
        bin: sink.bin().to_vec(),
    }
    .to_bytes()
}
