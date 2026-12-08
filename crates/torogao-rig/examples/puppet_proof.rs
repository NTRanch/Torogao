//! Lane B proof harness: Séraphine (light-show companion, SFW) as a
//! weighted-mesh puppet in torogao-rig code.
//!
//! Builds the puppet in code (18 bones, grid-meshed skinned parts,
//! one part-set collection "face" over 4 swap groups), generates
//! three clip documents in the motion-clip/2 channel shape
//! (proof-harness documents in the /2 channel shape — NOT /2
//! freezes; the /2 toolchain is unmerged), evaluates them with the
//! deterministic evaluator, gates the result against
//! local-weighted-mesh-puppet SKILL §8, renders named frames, and
//! writes a verdict JSON + frozen artefacts to the output dir.
//!
//! Coordinate convention (read from render.rs before keying):
//! - Canvas/art space: 288x576 px, x right, y DOWN (image rows).
//! - Model space: model = (px - 144, py - 288); the model origin
//!   projects to the canvas center in render_frame, and model +y
//!   maps to screen +y (down), so the figure renders upright with
//!   no flip. UV = (px / 288, py / 576), v = 0 at the top row
//!   (textures store rows top-down).
//! - Rotation: RotateZ positive angles rotate counterclockwise in
//!   model math (x-right / y-up reading); because model +y is
//!   screen-down, a positive RotateZ appears CLOCKWISE on screen.
//!   Clip signs below are authored in model math and the renders
//!   were judged on screen as rendered.
//!
//! Weight authoring rule (deterministic, asserted in the builder):
//! every part names a vertical bone chain (top bone, bottom bone,
//! joint canvas-y). A vertex at canvas y gets bottom weight
//! t = clamp((y - (joint - 18)) / 36, 0, 1) and top weight 1 - t
//! (a 36 px linear ramp centred on the joint); single-bone parts
//! are weight 1.0 on their bone. Sums asserted = 1 within 1e-4,
//! <= 4 influences, and the Lane A cycle rule (no bone is a skinned
//! part node or a descendant of one) asserted mechanically.
//!
//! Usage: puppet_proof --art-dir DIR --out DIR
//!   art-dir holds seraphine_frame0.rgba + seraphine_face02_donor.rgba
//!   (288x576 RGBA8 raw, rows top-down).

use std::collections::BTreeMap;
use std::process::ExitCode;

use serde_json::{Value, json};
use torogao_rig::math::{Vec2, Vec3};
use torogao_rig::model::{
    Binding, BindingKind, BindingValues, BoneWeight, Constraint, Drawable, IkConstraint, IkTarget,
    InterpolateMode, Mesh, Node, NodeKind, Param, Part, PartSet, PartSetCollection, PartSkin,
    Puppet, SkinDecl, SwapGroup, TransformOffset,
};
use torogao_rig::texture::Texture;
use torogao_rig::{Evaluator, render_frame};

// ----------------------------------------------------------------
// SHA-256 (hand-rolled; no new dependency for the proof's sake).
// Verified in-run against the published "abc" test vector.
// ----------------------------------------------------------------

fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Canonical JSON: object keys sorted, no whitespace. Numbers keep
/// serde_json's deterministic rendering of the authored values.
fn canon(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let inner: Vec<String> = keys
                .iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        canon(&Value::String((*k).clone())),
                        canon(&map[*k])
                    )
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canon).collect();
            format!("[{}]", inner.join(","))
        }
        other => other.to_string(),
    }
}

fn fnv1a_digest(chunks: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in chunks {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

// ----------------------------------------------------------------
// Puppet construction
// ----------------------------------------------------------------

const CANVAS_W: f32 = 288.0;
const CANVAS_H: f32 = 576.0;

fn to_model(px: f32, py: f32) -> Vec2 {
    Vec2::new(px - CANVAS_W / 2.0, py - CANVAS_H / 2.0)
}

struct BoneSpec {
    name: &'static str,
    parent: Option<usize>,
    /// Absolute canvas position of the joint.
    abs: (f32, f32),
}

/// Bone arena indices (declaration order = arena order after root).
const B_ROOT: usize = 0;
const B_SPINE: usize = 1;
const B_CHEST: usize = 2;
const B_NECK: usize = 3;
const B_HEAD: usize = 4;
const B_EYEL: usize = 5;
const B_EYER: usize = 6;
const B_HAIR1: usize = 7;
const B_HAIR2: usize = 8;
const B_SHL: usize = 9;
const B_ELL: usize = 10;
const B_SHR: usize = 11;
const B_ELR: usize = 12;
const B_WRISTR: usize = 13;
const B_HIPL: usize = 14;
const B_KNEEL: usize = 15;
const B_HIPR: usize = 16;
const B_KNEER: usize = 17;

fn bone_specs() -> Vec<BoneSpec> {
    vec![
        BoneSpec {
            name: "root",
            parent: None,
            abs: (144.0, 415.0),
        },
        BoneSpec {
            name: "spine",
            parent: Some(B_ROOT),
            abs: (144.0, 360.0),
        },
        BoneSpec {
            name: "chest",
            parent: Some(B_SPINE),
            abs: (144.0, 300.0),
        },
        BoneSpec {
            name: "neck",
            parent: Some(B_CHEST),
            abs: (144.0, 245.0),
        },
        BoneSpec {
            name: "head",
            parent: Some(B_NECK),
            abs: (144.0, 205.0),
        },
        BoneSpec {
            name: "eyeL",
            parent: Some(B_HEAD),
            abs: (140.0, 209.0),
        },
        BoneSpec {
            name: "eyeR",
            parent: Some(B_HEAD),
            abs: (120.0, 209.0),
        },
        BoneSpec {
            name: "hair1",
            parent: Some(B_HEAD),
            abs: (168.0, 168.0),
        },
        BoneSpec {
            name: "hair2",
            parent: Some(B_HAIR1),
            abs: (205.0, 240.0),
        },
        BoneSpec {
            name: "shoulder.L",
            parent: Some(B_CHEST),
            abs: (205.0, 268.0),
        },
        BoneSpec {
            name: "elbow.L",
            parent: Some(B_SHL),
            abs: (218.0, 330.0),
        },
        BoneSpec {
            name: "shoulder.R",
            parent: Some(B_CHEST),
            abs: (92.0, 268.0),
        },
        BoneSpec {
            name: "elbow.R",
            parent: Some(B_SHR),
            abs: (78.0, 332.0),
        },
        BoneSpec {
            name: "wrist.R",
            parent: Some(B_ELR),
            abs: (76.0, 395.0),
        },
        BoneSpec {
            name: "hip.L",
            parent: Some(B_ROOT),
            abs: (168.0, 420.0),
        },
        BoneSpec {
            name: "knee.L",
            parent: Some(B_HIPL),
            abs: (172.0, 498.0),
        },
        BoneSpec {
            name: "hip.R",
            parent: Some(B_ROOT),
            abs: (120.0, 420.0),
        },
        BoneSpec {
            name: "knee.R",
            parent: Some(B_HIPR),
            abs: (118.0, 498.0),
        },
    ]
}

struct PartSpec {
    name: &'static str,
    /// Canvas rect (x0, y0, x1, y1).
    rect: (f32, f32, f32, f32),
    texture: usize,
    zsort: f32,
    /// (top bone, bottom bone, joint canvas-y); bottom == top means
    /// a single-bone part.
    chain: (usize, usize, f32),
}

fn part_specs() -> Vec<PartSpec> {
    vec![
        PartSpec {
            name: "hair_back",
            rect: (95.0, 145.0, 175.0, 235.0),
            texture: 0,
            zsort: 20.0,
            chain: (B_HEAD, B_HEAD, 0.0),
        },
        PartSpec {
            name: "ponytail",
            rect: (160.0, 148.0, 240.0, 345.0),
            texture: 0,
            zsort: 18.0,
            chain: (B_HAIR1, B_HAIR2, 240.0),
        },
        PartSpec {
            name: "thigh.L",
            rect: (148.0, 418.0, 205.0, 502.0),
            texture: 0,
            zsort: 15.0,
            chain: (B_HIPL, B_KNEEL, 498.0),
        },
        PartSpec {
            name: "thigh.R",
            rect: (95.0, 418.0, 148.0, 502.0),
            texture: 0,
            zsort: 15.0,
            chain: (B_HIPR, B_KNEER, 498.0),
        },
        PartSpec {
            name: "shin_boot.L",
            rect: (145.0, 495.0, 215.0, 574.0),
            texture: 0,
            zsort: 15.0,
            chain: (B_KNEEL, B_KNEEL, 0.0),
        },
        PartSpec {
            name: "shin_boot.R",
            rect: (82.0, 495.0, 150.0, 574.0),
            texture: 0,
            zsort: 15.0,
            chain: (B_KNEER, B_KNEER, 0.0),
        },
        PartSpec {
            name: "pelvis",
            rect: (95.0, 372.0, 200.0, 428.0),
            texture: 0,
            zsort: 14.0,
            chain: (B_SPINE, B_ROOT, 400.0),
        },
        PartSpec {
            name: "arm_upper.L",
            rect: (192.0, 252.0, 238.0, 338.0),
            texture: 0,
            zsort: 12.0,
            chain: (B_SHL, B_ELL, 330.0),
        },
        PartSpec {
            name: "arm_upper.R",
            rect: (58.0, 252.0, 104.0, 338.0),
            texture: 0,
            zsort: 12.0,
            chain: (B_SHR, B_ELR, 332.0),
        },
        PartSpec {
            name: "forearm_hand.L",
            rect: (196.0, 330.0, 240.0, 418.0),
            texture: 0,
            zsort: 12.0,
            chain: (B_ELL, B_ELL, 0.0),
        },
        PartSpec {
            name: "forearm_hand.R",
            rect: (56.0, 330.0, 102.0, 418.0),
            texture: 0,
            zsort: 12.0,
            chain: (B_ELR, B_WRISTR, 395.0),
        },
        PartSpec {
            name: "torso",
            rect: (88.0, 238.0, 208.0, 380.0),
            texture: 0,
            zsort: 10.0,
            chain: (B_CHEST, B_SPINE, 330.0),
        },
        PartSpec {
            name: "head_base",
            rect: (95.0, 148.0, 205.0, 250.0),
            texture: 0,
            zsort: 8.0,
            chain: (B_NECK, B_HEAD, 225.0),
        },
        PartSpec {
            name: "brow_face01",
            rect: (105.0, 186.0, 162.0, 206.0),
            texture: 0,
            zsort: 2.0,
            chain: (B_HEAD, B_HEAD, 0.0),
        },
        PartSpec {
            name: "brow_face02",
            rect: (105.0, 186.0, 162.0, 206.0),
            texture: 1,
            zsort: 2.0,
            chain: (B_HEAD, B_HEAD, 0.0),
        },
        PartSpec {
            name: "eyeL_face01",
            rect: (128.0, 198.0, 158.0, 222.0),
            texture: 0,
            zsort: 2.0,
            chain: (B_EYEL, B_EYEL, 0.0),
        },
        PartSpec {
            name: "eyeL_face02",
            rect: (128.0, 198.0, 158.0, 222.0),
            texture: 1,
            zsort: 2.0,
            chain: (B_EYEL, B_EYEL, 0.0),
        },
        PartSpec {
            name: "eyeR_face01",
            rect: (104.0, 198.0, 130.0, 222.0),
            texture: 0,
            zsort: 2.0,
            chain: (B_EYER, B_EYER, 0.0),
        },
        PartSpec {
            name: "eyeR_face02",
            rect: (104.0, 198.0, 130.0, 222.0),
            texture: 1,
            zsort: 2.0,
            chain: (B_EYER, B_EYER, 0.0),
        },
        PartSpec {
            name: "mouth_face01",
            rect: (116.0, 216.0, 148.0, 236.0),
            texture: 0,
            zsort: 2.0,
            chain: (B_HEAD, B_HEAD, 0.0),
        },
        PartSpec {
            name: "mouth_face02",
            rect: (116.0, 216.0, 148.0, 236.0),
            texture: 1,
            zsort: 2.0,
            chain: (B_HEAD, B_HEAD, 0.0),
        },
    ]
}

/// Grid mesh over a canvas rect; verts in model/bind space, UVs
/// into the part's texture. Returns (verts, uvs, indices, canvas
/// positions per vertex for weight authoring).
type GridMesh = (Vec<Vec2>, Vec<Vec2>, Vec<u32>, Vec<(f32, f32)>);

fn grid_mesh(rect: (f32, f32, f32, f32)) -> GridMesh {
    let (x0, y0, x1, y1) = rect;
    let cols = (((x1 - x0) / 22.0).round() as usize).clamp(2, 6);
    let rows = (((y1 - y0) / 22.0).round() as usize).clamp(2, 8);
    let mut verts = Vec::new();
    let mut uvs = Vec::new();
    let mut canvas = Vec::new();
    for r in 0..=rows {
        for c in 0..=cols {
            let px = x0 + (x1 - x0) * (c as f32 / cols as f32);
            let py = y0 + (y1 - y0) * (r as f32 / rows as f32);
            canvas.push((px, py));
            verts.push(to_model(px, py));
            uvs.push(Vec2::new(px / CANVAS_W, py / CANVAS_H));
        }
    }
    let mut indices = Vec::new();
    let w = (cols + 1) as u32;
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let a = r * w + c;
            let b = a + 1;
            let d = a + w;
            let e = d + 1;
            indices.extend_from_slice(&[a, b, d, b, e, d]);
        }
    }
    (verts, uvs, indices, canvas)
}

/// The weight authoring rule (see module docs).
fn weights_for(canvas_y: f32, chain: (usize, usize, f32)) -> Vec<BoneWeight> {
    let (top, bottom, joint) = chain;
    if top == bottom {
        return vec![BoneWeight {
            bone: top,
            weight: 1.0,
        }];
    }
    let t = ((canvas_y - (joint - 18.0)) / 36.0).clamp(0.0, 1.0);
    if t <= 0.0 {
        vec![BoneWeight {
            bone: top,
            weight: 1.0,
        }]
    } else if t >= 1.0 {
        vec![BoneWeight {
            bone: bottom,
            weight: 1.0,
        }]
    } else {
        vec![
            BoneWeight {
                bone: top,
                weight: 1.0 - t,
            },
            BoneWeight {
                bone: bottom,
                weight: t,
            },
        ]
    }
}

fn node(uuid: u32, name: &str, parent: Option<usize>, kind: NodeKind) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind,
    }
}

fn scalar_param(
    uuid: u32,
    name: &str,
    min: f32,
    max: f32,
    default: f32,
    axis: Vec<f32>,
    bindings: Vec<Binding>,
) -> Param {
    Param {
        uuid,
        name: name.to_owned(),
        is_vec2: false,
        min: Vec2::new(min, 0.0),
        max: Vec2::new(max, 0.0),
        defaults: Vec2::new(default, 0.0),
        axis_points: [axis, vec![0.0]],
        bindings,
    }
}

fn binding(node: usize, kind: BindingKind, values: BindingValues) -> Binding {
    Binding {
        node,
        kind,
        interpolate: InterpolateMode::Linear,
        values,
        is_set: Vec::new(),
    }
}

/// RotateZ param whose value IS the angle in radians (identity grid).
fn rot_param(uuid: u32, name: &str, node: usize) -> Param {
    scalar_param(
        uuid,
        name,
        -1.0,
        1.0,
        0.0,
        vec![0.0, 0.5, 1.0],
        vec![binding(
            node,
            BindingKind::RotateZ,
            BindingValues::Scalars(vec![vec![-1.0], vec![0.0], vec![1.0]]),
        )],
    )
}

/// ScaleY param whose value IS the scale factor.
fn scaley_param(uuid: u32, name: &str, node: usize) -> Param {
    scalar_param(
        uuid,
        name,
        0.5,
        1.5,
        1.0,
        vec![0.0, 0.5, 1.0],
        vec![binding(
            node,
            BindingKind::ScaleY,
            BindingValues::Scalars(vec![vec![0.5], vec![1.0], vec![1.5]]),
        )],
    )
}

fn build_puppet(tex0: Vec<u8>, tex1: Vec<u8>) -> Puppet {
    let bones = bone_specs();
    let parts = part_specs();
    let mut nodes: Vec<Node> = Vec::new();
    // Bone nodes: offset = absolute position relative to parent.
    for (i, spec) in bones.iter().enumerate() {
        let mut n = node(100 + i as u32, spec.name, spec.parent, NodeKind::Group);
        let (px, py) = spec.parent.map(|p| bones[p].abs).unwrap_or((0.0, 0.0));
        n.offset.translation = if spec.parent.is_none() {
            let m = to_model(spec.abs.0, spec.abs.1);
            Vec3::new(m.x, m.y, 0.0)
        } else {
            Vec3::new(spec.abs.0 - px, spec.abs.1 - py, 0.0)
        };
        nodes.push(n);
    }
    // Part nodes under the root bone (arena 0); skinned verts are in
    // bind space, the part node's transform does not move them.
    let part_start = nodes.len();
    let mut part_skins: Vec<PartSkin> = Vec::new();
    for (i, spec) in parts.iter().enumerate() {
        let arena = part_start + i;
        let (verts, uvs, indices, canvas) = grid_mesh(spec.rect);
        let influences: Vec<Vec<BoneWeight>> = canvas
            .iter()
            .map(|&(_, py)| weights_for(py, spec.chain))
            .collect();
        part_skins.push(PartSkin {
            part: arena,
            influences,
        });
        let mut n = node(
            200 + i as u32,
            spec.name,
            Some(B_ROOT),
            NodeKind::Part(Part {
                mesh: Mesh {
                    verts,
                    uvs,
                    indices,
                    origin: Vec2::ZERO,
                },
                drawable: Drawable::default(),
                texture_slots: [Some(spec.texture), None, None],
            }),
        );
        n.zsort = spec.zsort;
        nodes.push(n);
    }
    // Children lists (pre-order arena: parents precede children).
    for i in 0..nodes.len() {
        if let Some(p) = nodes[i].parent {
            nodes[p].children.push(i);
        }
    }

    let mut params: Vec<Param> = vec![
        rot_param(1, "SpineRot", B_SPINE), // 0
        rot_param(2, "ChestRot", B_CHEST), // 1
        rot_param(3, "HeadRot", B_HEAD),   // 2
    ];
    params.push(scalar_param(
        4,
        "HeadSway",
        -20.0,
        20.0,
        0.0,
        vec![0.0, 0.5, 1.0],
        vec![binding(
            B_HEAD,
            BindingKind::Translate,
            BindingValues::Vectors(vec![
                vec![Vec2::new(-20.0, 0.0)],
                vec![Vec2::new(0.0, 0.0)],
                vec![Vec2::new(20.0, 0.0)],
            ]),
        )],
    )); // 3
    params.push(scaley_param(5, "SpineScaleY", B_SPINE)); // 4
    params.push(scaley_param(6, "ChestScaleY", B_CHEST)); // 5
    params.push(rot_param(7, "HairRot", B_HAIR1)); // 6
    params.push(rot_param(8, "Hair2Rot", B_HAIR2)); // 7
    params.push(rot_param(9, "ArmLRot", B_SHL)); // 8
    params.push(scalar_param(
        10,
        "Blink",
        0.0,
        1.0,
        1.0,
        vec![0.0, 1.0],
        vec![
            binding(
                B_EYEL,
                BindingKind::ScaleY,
                BindingValues::Scalars(vec![vec![0.0], vec![1.0]]),
            ),
            binding(
                B_EYER,
                BindingKind::ScaleY,
                BindingValues::Scalars(vec![vec![0.0], vec![1.0]]),
            ),
        ],
    )); // 9
    // Swap-group own selectors (claimed groups ignore these; the
    // collection drives them). Arena 10..13.
    for (k, gname) in ["GrpBrow", "GrpEyeL", "GrpEyeR", "GrpMouth"]
        .iter()
        .enumerate()
    {
        params.push(scalar_param(
            20 + k as u32,
            gname,
            0.0,
            1.0,
            0.0,
            vec![0.0, 1.0],
            Vec::new(),
        ));
    }
    // Vec2 wave target (IK). Arena 14.
    params.push(Param {
        uuid: 30,
        name: "WaveTarget".to_owned(),
        is_vec2: true,
        min: Vec2::new(-288.0, -288.0),
        max: Vec2::new(288.0, 288.0),
        defaults: Vec2::new(-68.0, 107.0), // wrist.R bind position, model space
        axis_points: [vec![0.0, 1.0], vec![0.0, 1.0]],
        bindings: Vec::new(),
    });
    // Face collection selector. Arena 15.
    params.push(scalar_param(
        31,
        "FaceSet",
        0.0,
        1.0,
        0.0,
        vec![0.0, 1.0],
        Vec::new(),
    ));
    let face_selector = params.len() - 1;
    assert_eq!(face_selector, 15);

    let part_idx = |name: &str| -> usize {
        part_start
            + parts
                .iter()
                .position(|p| p.name == name)
                .expect("part exists")
    };
    let swap_groups = vec![
        SwapGroup {
            name: "brow".to_owned(),
            selector: 10,
            members: vec![Some(part_idx("brow_face01")), Some(part_idx("brow_face02"))],
        },
        SwapGroup {
            name: "eyeL".to_owned(),
            selector: 11,
            members: vec![Some(part_idx("eyeL_face01")), Some(part_idx("eyeL_face02"))],
        },
        SwapGroup {
            name: "eyeR".to_owned(),
            selector: 12,
            members: vec![Some(part_idx("eyeR_face01")), Some(part_idx("eyeR_face02"))],
        },
        SwapGroup {
            name: "mouth".to_owned(),
            selector: 13,
            members: vec![
                Some(part_idx("mouth_face01")),
                Some(part_idx("mouth_face02")),
            ],
        },
    ];
    let part_sets = vec![PartSetCollection {
        name: "face".to_owned(),
        selector: face_selector,
        sets: vec![
            PartSet {
                name: "face01".to_owned(),
                selections: vec![(0, 0), (1, 0), (2, 0), (3, 0)],
            },
            PartSet {
                name: "face02".to_owned(),
                selections: vec![(0, 1), (1, 1), (2, 1), (3, 1)],
            },
        ],
    }];
    let skin = SkinDecl {
        bones: (0..bones.len()).collect(),
        parts: part_skins,
    };
    Puppet {
        name: Some("seraphine_puppet_proof".to_owned()),
        version: "proof-1".to_owned(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params,
        textures: vec![
            Texture {
                width: 288,
                height: 576,
                rgba: tex0,
            },
            Texture {
                width: 288,
                height: 576,
                rgba: tex1,
            },
        ],
        extensions: Vec::new(),
        swap_groups,
        constraints: vec![Constraint::Ik(IkConstraint {
            name: "wave_arm_r".to_owned(),
            root: B_SHR,
            mid: B_ELR,
            end: B_WRISTR,
            target: IkTarget::Param(14),
            pole: Vec2::new(-1.0, 0.0),
        })],
        softbody: None,
        skin: Some(skin),
        part_sets,
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

/// Builder contract assertions (import validation does not run for
/// in-code puppets — Lane A API notes): weight sums, influence cap,
/// cycle rule, part-set completeness. Panics are harness failures.
fn assert_builder_contract(p: &Puppet) -> Value {
    let skin = p.skin.as_ref().expect("skin present");
    let mut max_sum_err = 0.0f32;
    let mut max_influences = 0usize;
    for ps in &skin.parts {
        for v in &ps.influences {
            assert!(!v.is_empty(), "empty influence list");
            assert!(v.len() <= 4, "more than 4 influences");
            max_influences = max_influences.max(v.len());
            let sum: f32 = v.iter().map(|w| w.weight).sum();
            max_sum_err = max_sum_err.max((sum - 1.0).abs());
            assert!((sum - 1.0).abs() <= 1e-4, "weight sum {sum} != 1");
            for w in v {
                assert!(skin.bones.contains(&w.bone), "influence on undeclared bone");
                assert!((0.0..=1.0).contains(&w.weight), "weight out of range");
            }
        }
    }
    // Cycle rule: no declared bone is a skinned part node or a
    // descendant of a skinned part node.
    let skinned: Vec<usize> = skin.parts.iter().map(|ps| ps.part).collect();
    for &bone in &skin.bones {
        assert!(!skinned.contains(&bone), "bone is a skinned part");
        let mut cur = p.nodes[bone].parent;
        while let Some(a) = cur {
            assert!(!skinned.contains(&a), "bone descends from a skinned part");
            cur = p.nodes[a].parent;
        }
    }
    // Part-set completeness: every set selects every claimed group.
    for coll in &p.part_sets {
        let mut claimed: Vec<usize> = coll
            .sets
            .iter()
            .flat_map(|s| s.selections.iter().map(|(g, _)| *g))
            .collect();
        claimed.sort_unstable();
        claimed.dedup();
        for set in &coll.sets {
            assert_eq!(
                set.selections.len(),
                claimed.len(),
                "partial set {}",
                set.name
            );
            for (g, pos) in &set.selections {
                assert!(claimed.contains(g));
                assert!(
                    *pos < p.swap_groups[*g].members.len(),
                    "member out of range"
                );
            }
        }
    }
    json!({
        "max_weight_sum_error": max_sum_err,
        "max_influences_per_vertex": max_influences,
        "cycle_rule_ok": true,
        "part_set_completeness_ok": true,
    })
}

// ----------------------------------------------------------------
// Clip documents (motion-clip/2 channel shape; proof-harness
// documents, NOT /2 freezes)
// ----------------------------------------------------------------

fn key(frame: i64, interp: &str, value: Value) -> Value {
    json!({"frame": frame, "interp": interp, "value": value})
}

fn channel(name: &str, keys: Vec<Value>) -> Value {
    json!({
        "target": {"kind": "parameter", "name": name, "property": "value"},
        "keys": keys,
    })
}

/// The §3 cycle channels for one 2 s cycle starting at `offset`.
/// Amplitudes: spine -2.5 deg, chest +2.05 deg phase-opposed;
/// breathing spine 0.938 at midpoint, chest 1.030 -> 0.922 offset
/// by 10 frames (~1/3 s); head sway on its own carrier.
fn cycle_channels(offset: i64) -> Vec<Value> {
    let deg = |d: f32| -> Value { json!((d * std::f32::consts::PI / 180.0) as f64) };
    let lin = |f: i64, v: Value| key(offset + f, "linear", v);
    vec![
        channel(
            "SpineRot",
            vec![lin(0, deg(0.0)), lin(30, deg(-2.5)), lin(60, deg(0.0))],
        ),
        channel(
            "ChestRot",
            vec![lin(0, deg(0.0)), lin(30, deg(2.05)), lin(60, deg(0.0))],
        ),
        channel(
            "HeadRot",
            vec![lin(0, deg(0.0)), lin(30, deg(1.5)), lin(60, deg(0.0))],
        ),
        channel(
            "HeadSway",
            vec![
                lin(0, json!(0.0)),
                lin(15, json!(6.0)),
                lin(30, json!(0.0)),
                lin(45, json!(-6.0)),
                lin(60, json!(0.0)),
            ],
        ),
        channel(
            "SpineScaleY",
            vec![
                lin(0, json!(1.0)),
                lin(30, json!(0.938)),
                lin(60, json!(1.0)),
            ],
        ),
        channel(
            "ChestScaleY",
            vec![
                lin(0, json!(1.0)),
                lin(10, json!(1.030)),
                lin(40, json!(0.922)),
                lin(60, json!(1.0)),
            ],
        ),
        channel(
            "HairRot",
            vec![lin(0, deg(0.0)), lin(40, deg(2.0)), lin(60, deg(0.0))],
        ),
        channel(
            "Hair2Rot",
            vec![lin(0, deg(0.0)), lin(45, deg(3.0)), lin(60, deg(0.0))],
        ),
        channel(
            "ArmLRot",
            vec![lin(0, deg(0.0)), lin(30, deg(-1.5)), lin(60, deg(0.0))],
        ),
    ]
}

/// Repeat the cycle channels `times` times, merging the shared
/// boundary key (frame 60k value == frame 0 value by construction).
fn repeat_cycle(times: i64) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for t in 0..times {
        for ch in cycle_channels(t * 60) {
            if t == 0 {
                out.push(ch);
            } else {
                // find matching channel by target name and append keys past the boundary
                let name = ch["target"]["name"].as_str().unwrap().to_owned();
                let target = out
                    .iter_mut()
                    .find(|c| c["target"]["name"].as_str() == Some(name.as_str()))
                    .expect("cycle channel present");
                let keys = ch["keys"].as_array().unwrap();
                for k in keys.iter().skip(1) {
                    target["keys"].as_array_mut().unwrap().push(k.clone());
                }
            }
        }
    }
    out
}

fn clip_doc(name: &str, frames: i64, channels: Vec<Value>) -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "document_kind": "proof-harness document in the /2 channel shape (not a /2 freeze; the /2 toolchain is unmerged)",
        "name": name,
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": frames},
        "loop": name != "seraphine_gesture_wave",
        "channels": channels,
    })
}

fn build_clips() -> BTreeMap<String, Value> {
    let mut clips = BTreeMap::new();
    // idle_loop: 2 s, cycle only, ZERO blink keys.
    clips.insert(
        "seraphine_idle_loop".to_owned(),
        clip_doc("seraphine_idle_loop", 60, repeat_cycle(1)),
    );
    // idle_long: 10 s, cycle x5 + two baked blink pulses (~4.5 s at
    // frame 135, ~7.9 s at frame 237; SKILL §4 key shape
    // 1 -> 0.95 -> 0.002 -> 1 across ~0.3 s).
    let mut long_channels = repeat_cycle(5);
    let blink_keys = vec![
        key(0, "linear", json!(1.0)),
        key(135, "linear", json!(1.0)),
        key(137, "linear", json!(0.95)),
        key(140, "linear", json!(0.002)),
        key(144, "linear", json!(1.0)),
        key(237, "linear", json!(1.0)),
        key(239, "linear", json!(0.95)),
        key(242, "linear", json!(0.002)),
        key(246, "linear", json!(1.0)),
        key(300, "linear", json!(1.0)),
    ];
    long_channels.push(channel("Blink", blink_keys));
    clips.insert(
        "seraphine_idle_long".to_owned(),
        clip_doc("seraphine_idle_long", 300, long_channels),
    );
    // gesture_wave: 4 s. Face steps face01->face02 at frame 0 and
    // back at the authored, named settle point (frame 90, "settle").
    // Body cycle = idle cycle x2. Right-arm IK wave: raise, two
    // oscillations, return by settle.
    let settle = 90;
    let mut gesture_channels = repeat_cycle(2);
    gesture_channels.push(channel(
        "FaceSet",
        vec![key(0, "step", json!(1.0)), key(settle, "step", json!(0.0))],
    ));
    let rest = json!([-68.0, 107.0]);
    let a = json!([-89.0, -113.0]);
    let b = json!([-106.0, -96.0]);
    gesture_channels.push(channel(
        "WaveTarget",
        vec![
            key(0, "linear", rest.clone()),
            key(25, "linear", a.clone()),
            key(37, "linear", b.clone()),
            key(49, "linear", a.clone()),
            key(61, "linear", b.clone()),
            key(73, "linear", a),
            key(settle, "linear", rest),
        ],
    ));
    clips.insert(
        "seraphine_gesture_wave".to_owned(),
        clip_doc("seraphine_gesture_wave", 120, gesture_channels),
    );
    clips
}

// ----------------------------------------------------------------
// Clip sampling (step / linear; no cubic in these documents)
// ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum ChanVal {
    S(f32),
    V(Vec2),
}

fn sample_channel(ch: &Value, frame: i64) -> ChanVal {
    let keys = ch["keys"].as_array().expect("keys");
    let parse = |v: &Value| -> ChanVal {
        if let Some(x) = v.as_f64() {
            ChanVal::S(x as f32)
        } else {
            let a = v.as_array().expect("vec2 value");
            ChanVal::V(Vec2::new(
                a[0].as_f64().unwrap() as f32,
                a[1].as_f64().unwrap() as f32,
            ))
        }
    };
    let mut prev: Option<(i64, &str, ChanVal)> = None;
    for k in keys {
        let f = k["frame"].as_i64().unwrap();
        let interp = k["interp"].as_str().unwrap();
        let val = parse(&k["value"]);
        if frame < f {
            if let Some((pf, pi, pv)) = prev {
                if pi == "step" || pf == f {
                    return pv;
                }
                let t = (frame - pf) as f32 / (f - pf) as f32;
                return match (pv, val) {
                    (ChanVal::S(x), ChanVal::S(y)) => ChanVal::S(x + (y - x) * t),
                    (ChanVal::V(x), ChanVal::V(y)) => {
                        ChanVal::V(Vec2::new(x.x + (y.x - x.x) * t, x.y + (y.y - x.y) * t))
                    }
                    _ => pv,
                };
            }
            return val;
        }
        prev = Some((f, interp, val));
    }
    prev.map(|(_, _, v)| v).expect("channel has keys")
}

fn channel_map(clip: &Value) -> BTreeMap<&str, &Value> {
    clip["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["target"]["name"].as_str().unwrap(), c))
        .collect()
}

/// Evaluate one frame: set every param (channel value or default),
/// end_frame(0) — deterministic, no physics state.
fn eval_frame(ev: &mut Evaluator, clip: &Value, frame: i64) {
    let chans = channel_map(clip);
    ev.begin_frame();
    let defaults: Vec<(String, Vec2)> = ev
        .model()
        .params
        .iter()
        .map(|p| (p.name.clone(), p.defaults))
        .collect();
    for (name, def) in &defaults {
        let value = match chans.get(name.as_str()) {
            Some(ch) => match sample_channel(ch, frame) {
                ChanVal::S(x) => Vec2::new(x, 0.0),
                ChanVal::V(v) => v,
            },
            None => *def,
        };
        ev.set_param(name, value).expect("param exists");
    }
    ev.end_frame(0.0);
}

/// Per-frame digest over all part nodes' world vertices (f32 bits)
/// plus per-node visibility (so face swaps move the digest).
fn frame_digest(ev: &Evaluator) -> u64 {
    let mut bytes: Vec<u8> = Vec::new();
    for (i, n) in ev.model().nodes.iter().enumerate() {
        bytes.push(if ev.node_visible(i) { 1 } else { 0 });
        if matches!(n.kind, NodeKind::Part(_)) {
            for v in ev.world_vertices(i) {
                bytes.extend_from_slice(&v.x.to_bits().to_le_bytes());
                bytes.extend_from_slice(&v.y.to_bits().to_le_bytes());
            }
        }
    }
    fnv1a_digest(&bytes)
}

fn run_clip(puppet: &Puppet, clip: &Value) -> Vec<u64> {
    let end = clip["range"]["end"].as_i64().unwrap();
    let mut ev = Evaluator::new(puppet.clone());
    let mut digests = Vec::new();
    for f in 0..=end {
        eval_frame(&mut ev, clip, f);
        digests.push(frame_digest(&ev));
    }
    digests
}

// ----------------------------------------------------------------
// Model declaration (frozen artefact)
// ----------------------------------------------------------------

fn model_declaration(p: &Puppet) -> Value {
    let bones = bone_specs();
    let parts = part_specs();
    let skin = p.skin.as_ref().unwrap();
    let bone_json: Vec<Value> = bones
        .iter()
        .enumerate()
        .map(|(i, b)| {
            json!({
                "arena": i, "name": b.name, "parent": b.parent,
                "abs_canvas": [b.abs.0, b.abs.1],
            })
        })
        .collect();
    let part_json: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let arena = bones.len() + i;
            let ps = skin.skin_for_part(arena).unwrap();
            let weights: Vec<Value> = ps
                .influences
                .iter()
                .map(|v| {
                    Value::Array(
                        v.iter()
                            .map(|w| json!([bones[w.bone].name, w.weight]))
                            .collect(),
                    )
                })
                .collect();
            json!({
                "arena": arena, "name": s.name, "rect_canvas": [s.rect.0, s.rect.1, s.rect.2, s.rect.3],
                "texture": s.texture, "zsort": s.zsort, "weights": weights,
            })
        })
        .collect();
    json!({
        "model": "seraphine_puppet_proof",
        "coordinate_convention": "model = (canvas_px - (144, 288)); y down (image space); UV = px / (288, 576)",
        "weight_rule": "per part vertical chain (top bone, bottom bone, joint canvas-y); bottom weight t = clamp((y - (joint - 18)) / 36, 0, 1); single-bone parts weight 1.0",
        "bones": bone_json,
        "parts": part_json,
        "swap_groups": p.swap_groups.iter().map(|g| json!({
            "name": g.name,
            "members": g.members.iter().map(|m| m.map(|a| p.nodes[a].name.clone())).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "part_sets": p.part_sets.iter().map(|c| json!({
            "name": c.name,
            "sets": c.sets.iter().map(|s| json!({
                "name": s.name,
                "selections": s.selections.iter().map(|(g, pos)| json!([p.swap_groups[*g].name, pos])).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "params": p.params.iter().map(|q| q.name.clone()).collect::<Vec<_>>(),
        "constraints": ["wave_arm_r: Ik root=shoulder.R mid=elbow.R end=wrist.R target=WaveTarget pole=(-1,0)"],
    })
}

// ----------------------------------------------------------------
// Gates
// ----------------------------------------------------------------

fn blink_pulses(clip: &Value) -> Vec<(i64, i64, f32)> {
    // Sample Blink at every frame; a pulse is a maximal run below
    // 0.5. Returns (start, end, min) per pulse.
    let chans = channel_map(clip);
    let Some(ch) = chans.get("Blink") else {
        return Vec::new();
    };
    let end = clip["range"]["end"].as_i64().unwrap();
    let mut pulses = Vec::new();
    let mut run: Option<(i64, f32)> = None;
    for f in 0..=end {
        let v = match sample_channel(ch, f) {
            ChanVal::S(x) => x,
            _ => 1.0,
        };
        if v < 0.5 {
            match &mut run {
                Some((_, m)) => *m = m.min(v),
                None => run = Some((f, v)),
            }
        } else if let Some((s, m)) = run.take() {
            pulses.push((s, f - 1, m));
        }
    }
    if let Some((s, m)) = run {
        pulses.push((s, end, m));
    }
    pulses
}

fn main() -> ExitCode {
    assert_eq!(
        sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        "sha256 self-test"
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut art_dir = String::new();
    let mut out_dir = String::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--art-dir" => {
                i += 1;
                art_dir = args.get(i).cloned().unwrap_or_default();
            }
            "--out" => {
                i += 1;
                out_dir = args.get(i).cloned().unwrap_or_default();
            }
            other => {
                eprintln!("puppet_proof: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }
    if art_dir.is_empty() || out_dir.is_empty() {
        eprintln!("usage: puppet_proof --art-dir DIR --out DIR");
        return ExitCode::from(2);
    }
    let read_rgba = |name: &str| -> Vec<u8> {
        let path = format!("{art_dir}/{name}");
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
        assert_eq!(bytes.len(), 288 * 576 * 4, "{name} size");
        bytes
    };
    let tex0 = read_rgba("seraphine_frame0.rgba");
    let tex1 = read_rgba("seraphine_face02_donor.rgba");
    std::fs::create_dir_all(&out_dir).expect("create out dir");
    std::fs::create_dir_all(format!("{out_dir}/clips")).expect("clips dir");
    std::fs::create_dir_all(format!("{out_dir}/renders")).expect("renders dir");

    let puppet = build_puppet(tex0, tex1);
    let contract = assert_builder_contract(&puppet);
    let census = puppet.census();

    // --- Freeze: clips + model declaration, canonical + sha256 ---
    let clips = build_clips();
    let mut clip_hashes = BTreeMap::new();
    for (name, doc) in &clips {
        let canonical = canon(doc);
        let hash = sha256(canonical.as_bytes());
        clip_hashes.insert(name.clone(), hash.clone());
        std::fs::write(
            format!("{out_dir}/clips/{name}.json"),
            format!("{canonical}\n"),
        )
        .expect("write clip");
        // also a pretty copy for human reading
        std::fs::write(
            format!("{out_dir}/clips/{name}.pretty.json"),
            serde_json::to_string_pretty(doc).unwrap(),
        )
        .expect("write pretty clip");
    }
    let decl = model_declaration(&puppet);
    let decl_canon = canon(&decl);
    let decl_hash = sha256(decl_canon.as_bytes());
    std::fs::write(
        format!("{out_dir}/seraphine_model_declaration.json"),
        format!("{decl_canon}\n"),
    )
    .expect("write declaration");

    // --- Construction census gate ---
    let mut census_ok = true;
    for doc in clips.values() {
        for ch in doc["channels"].as_array().unwrap() {
            let name = ch["target"]["name"].as_str().unwrap();
            if puppet.param_index(name).is_none() {
                census_ok = false;
            }
        }
    }

    // --- Twin + loop closure ---
    let mut twin: BTreeMap<String, Value> = BTreeMap::new();
    let mut digests_by_clip: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for (name, doc) in &clips {
        let a = run_clip(&puppet, doc);
        let b = run_clip(&puppet, doc);
        let identical = a == b;
        twin.insert(
            name.clone(),
            json!({"frames": a.len(), "bit_identical": identical}),
        );
        digests_by_clip.insert(name.clone(), a);
    }
    let loop_digests = &digests_by_clip["seraphine_idle_loop"];
    let loop_closure = loop_digests[0] == loop_digests[60];
    let long_digests = &digests_by_clip["seraphine_idle_long"];
    let long_closure = long_digests[0] == long_digests[300];

    // --- Blink census ---
    let long_pulses = blink_pulses(&clips["seraphine_idle_long"]);
    let loop_blink_keys = clips["seraphine_idle_loop"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["target"]["name"].as_str() == Some("Blink"))
        .count();
    let blink_ok = long_pulses.len() == 2
        && long_pulses.iter().all(|&(_, _, m)| m <= 0.01)
        && long_pulses.iter().all(|&(s, e, _)| e - s <= 12)
        && loop_blink_keys == 0;

    // --- Swap-at-zero census (gesture face channel) ---
    let gesture = &clips["seraphine_gesture_wave"];
    let face_ch = channel_map(gesture)["FaceSet"];
    let face_keys: Vec<(i64, f64, String)> = face_ch["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["frame"].as_i64().unwrap(),
                k["value"].as_f64().unwrap(),
                k["interp"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let swap_ok = face_keys.len() == 2
        && face_keys[0].0 == 0
        && face_keys[0].1 == 1.0
        && face_keys[1].0 == 90
        && face_keys[1].1 == 0.0
        && face_keys.iter().all(|k| k.2 == "step");
    // Active set at named frames, from fresh evaluation.
    let set_at = |frame: i64| -> usize {
        let mut ev = Evaluator::new(puppet.clone());
        eval_frame(&mut ev, gesture, frame);
        ev.active_part_set(0)
    };
    let set_0 = set_at(0);
    let set_peak = set_at(49);
    let set_settle = set_at(100);

    // --- Body-cycle identity: gesture cycle block vs idle's ---
    let idle = &clips["seraphine_idle_loop"];
    let idle_map = channel_map(idle);
    let gesture_map = channel_map(gesture);
    let mut cycle_identity_ok = true;
    let mut cycle_detail: Vec<Value> = Vec::new();
    for name in [
        "SpineRot",
        "ChestRot",
        "HeadRot",
        "HeadSway",
        "SpineScaleY",
        "ChestScaleY",
        "HairRot",
        "Hair2Rot",
        "ArmLRot",
    ] {
        let idle_keys = idle_map[name]["keys"].as_array().unwrap();
        let g_keys = gesture_map[name]["keys"].as_array().unwrap();
        // first cycle: gesture keys with frame <= 60 must equal idle keys canonically
        let g_first: Vec<Value> = g_keys
            .iter()
            .filter(|k| k["frame"].as_i64().unwrap() <= 60)
            .cloned()
            .collect();
        let first_equal = canon(&Value::Array(g_first)) == canon(&Value::Array(idle_keys.clone()));
        // second cycle: gesture keys in (60, 120] == idle keys shifted +60 (minus boundary)
        let mut shifted: Vec<Value> = idle_keys
            .iter()
            .skip(1)
            .map(|k| {
                let mut k = k.clone();
                k["frame"] = json!(k["frame"].as_i64().unwrap() + 60);
                k
            })
            .collect();
        let g_second: Vec<Value> = g_keys
            .iter()
            .filter(|k| k["frame"].as_i64().unwrap() > 60)
            .cloned()
            .collect();
        let second_equal =
            canon(&Value::Array(std::mem::take(&mut shifted))) == canon(&Value::Array(g_second));
        cycle_identity_ok &= first_equal && second_equal;
        cycle_detail.push(json!({"channel": name, "first_cycle_byte_equal": first_equal, "second_cycle_shifted_equal": second_equal}));
    }

    // --- Blink squash, measured on world vertices ---
    // Eye-part y-extent at idle_long frame 120 (Blink = 1) vs frame
    // 140 (Blink = 0.002, pulse midpoint). The cycle phase differs
    // (140 = cycle frame 20), but the extent ratio is dominated by
    // the eye-bone ScaleY.
    let eye_extent = |frame: i64| -> f32 {
        let mut ev = Evaluator::new(puppet.clone());
        eval_frame(&mut ev, &clips["seraphine_idle_long"], frame);
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for name in ["eyeL_face01", "eyeR_face01"] {
            let idx = puppet.node_index(name).unwrap();
            if ev.node_visible(idx) {
                for v in ev.world_vertices(idx) {
                    lo = lo.min(v.y);
                    hi = hi.max(v.y);
                }
            }
        }
        hi - lo
    };
    let eye_open = eye_extent(120);
    let eye_shut = eye_extent(140);
    let blink_squash_ratio = eye_shut / eye_open;
    let blink_squash_ok = blink_squash_ratio < 0.05;

    // --- Planted-error controls (verifier clause) ---
    // (a) one weight altered in a copy of the model.
    let mut corrupted = puppet.clone();
    {
        let skin = corrupted.skin.as_mut().unwrap();
        'outer: for ps in skin.parts.iter_mut() {
            for v in ps.influences.iter_mut() {
                if v.len() == 2 {
                    v[0].weight = 0.4;
                    v[1].weight = 0.6;
                    break 'outer;
                }
            }
        }
    }
    let mut ev_a = Evaluator::new(puppet.clone());
    eval_frame(&mut ev_a, idle, 30);
    let digest_clean = frame_digest(&ev_a);
    let mut ev_b = Evaluator::new(corrupted);
    eval_frame(&mut ev_b, idle, 30);
    let digest_corrupt = frame_digest(&ev_b);
    let weight_control_tripped = digest_clean != digest_corrupt;
    // (b) one clip key shifted in a copy of the gesture document.
    let mut gesture_bad = gesture.clone();
    for ch in gesture_bad["channels"].as_array_mut().unwrap() {
        if ch["target"]["name"].as_str() == Some("WaveTarget") {
            ch["keys"][3]["value"] = json!([-40.0, -40.0]);
        }
    }
    let mut ev_c = Evaluator::new(puppet.clone());
    eval_frame(&mut ev_c, gesture, 49);
    let g_clean = frame_digest(&ev_c);
    let mut ev_d = Evaluator::new(puppet.clone());
    eval_frame(&mut ev_d, &gesture_bad, 49);
    let g_corrupt = frame_digest(&ev_d);
    let key_control_tripped = g_clean != g_corrupt;

    // --- Renders at named frames ---
    let render_one = |clip: &Value, frame: i64, name: &str| -> (String, usize) {
        let mut ev = Evaluator::new(puppet.clone());
        eval_frame(&mut ev, clip, frame);
        let canvas = render_frame(&ev, 288, 576, 1.0);
        let count = canvas.nontransparent_count();
        let img = image::RgbaImage::from_raw(288, 576, canvas.pixels).expect("canvas");
        let path = format!("{out_dir}/renders/{name}.png");
        img.save(&path).expect("save render");
        (path, count)
    };
    let (p_t0, n_t0) = render_one(idle, 0, "frame_t0_idle");
    let (p_blink, n_blink) = render_one(
        &clips["seraphine_idle_long"],
        140,
        "frame_blink_mid_idle_long",
    );
    let (p_wave, n_wave) = render_one(gesture, 49, "frame_wave_peak_gesture");
    let (p_settle, n_settle) = render_one(gesture, 100, "frame_settle_gesture");
    // Contact sheet 2x2 (construction class; captions in verdict).
    let mut sheet = image::RgbaImage::new(576, 1200);
    for (idx, path) in [&p_t0, &p_blink, &p_wave, &p_settle].iter().enumerate() {
        let img = image::open(path).expect("open frame").to_rgba8();
        let (ox, oy) = ((idx % 2) as u32 * 288, (idx / 2) as u32 * 600);
        image::imageops::overlay(&mut sheet, &img, ox as i64, oy as i64);
    }
    sheet
        .save(format!("{out_dir}/renders/contact_sheet.png"))
        .expect("sheet");

    // --- Verdict ---
    let twin_ok = twin
        .values()
        .all(|v| v["bit_identical"].as_bool().unwrap_or(false));
    let verdict = json!({
        "harness": "crates/torogao-rig/examples/puppet_proof.rs",
        "subject": "Seraphine (light-show companion, SFW)",
        "frame_class": "construction",
        "builder_contract": contract,
        "census": {
            "bones": census.bones, "parts": census.parts, "skinned_parts": census.skinned_parts,
            "skinned_vertices": census.skinned_vertices, "params": census.params,
            "swap_groups": puppet.swap_groups.len(),
            "part_set_collections": census.part_set_collections, "part_sets": census.part_sets,
            "nodes": census.nodes(),
        },
        "freeze": {
            "model_declaration_sha256": decl_hash,
            "clips_sha256": clip_hashes,
            "note": "canonical JSON (sorted keys, compact) of proof-harness documents in the motion-clip/2 channel shape; NOT /2 freezes",
        },
        "gates": {
            "construction_census": {"pass": census_ok, "detail": "every clip channel target exists as a param"},
            "twin_bit_identical": {"pass": twin_ok, "per_clip": twin},
            "loop_closure_idle_loop_frame60_eq_frame0": {"pass": loop_closure, "digest_frame0": format!("{:#018x}", loop_digests[0]), "digest_frame60": format!("{:#018x}", loop_digests[60])},
            "loop_closure_idle_long_frame300_eq_frame0": {"pass": long_closure},
            "blink_census": {"pass": blink_ok, "idle_long_pulses": long_pulses.iter().map(|(s,e,m)| json!({"start_frame": s, "end_frame": e, "min_scale": m})).collect::<Vec<_>>(), "idle_loop_blink_channels": loop_blink_keys},
            "blink_vertex_squash": {"pass": blink_squash_ok, "eye_y_extent_open_frame120": eye_open, "eye_y_extent_shut_frame140": eye_shut, "ratio": blink_squash_ratio},
            "swap_at_zero": {"pass": swap_ok, "face_keys": face_keys.iter().map(|(f,v,i)| json!({"frame": f, "value": v, "interp": i})).collect::<Vec<_>>(), "settle_frame": 90, "settle_name": "settle", "active_set_frame0": set_0, "active_set_frame49_wave_peak": set_peak, "active_set_frame100_after_settle": set_settle},
            "body_cycle_identity": {"pass": cycle_identity_ok, "channels": cycle_detail},
            "planted_error_weight_control": {"tripped": weight_control_tripped, "digest_clean": format!("{:#018x}", digest_clean), "digest_corrupt": format!("{:#018x}", digest_corrupt)},
            "planted_error_key_control": {"tripped": key_control_tripped, "digest_clean": format!("{:#018x}", g_clean), "digest_corrupt": format!("{:#018x}", g_corrupt)},
        },
        "renders": {
            "class": "construction",
            "captions": {
                "top_left": "idle_loop t=0 (frame 0), face01",
                "top_right": "idle_long blink midpoint (frame 140, eye scale 0.002)",
                "bottom_left": "gesture_wave wave peak (frame 49), face02 visible, right arm raised via IK",
                "bottom_right": "gesture_wave after settle (frame 100), face01 restored, arm returned",
            },
            "nontransparent": {"t0": n_t0, "blink_mid": n_blink, "wave_peak": n_wave, "settle": n_settle},
            "files": ["renders/frame_t0_idle.png", "renders/frame_blink_mid_idle_long.png", "renders/frame_wave_peak_gesture.png", "renders/frame_settle_gesture.png", "renders/contact_sheet.png"],
        },
        "skill_section8": {
            "construction_census": census_ok,
            "loop_closure": loop_closure && long_closure && cycle_identity_ok,
            "blink_placement": blink_ok,
            "swap_at_zero": swap_ok,
            "freeze_plus_twin": twin_ok && weight_control_tripped && key_control_tripped,
        },
    });
    std::fs::write(
        format!("{out_dir}/verdict.json"),
        serde_json::to_string_pretty(&verdict).unwrap(),
    )
    .expect("write verdict");
    println!("{}", serde_json::to_string_pretty(&verdict).unwrap());
    let all = census_ok
        && twin_ok
        && loop_closure
        && long_closure
        && blink_ok
        && blink_squash_ok
        && swap_ok
        && cycle_identity_ok
        && weight_control_tripped
        && key_control_tripped;
    if all {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
