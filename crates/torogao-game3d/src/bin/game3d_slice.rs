//! The G-T2 proof slice (GT2-DESIGN §4): one room, one
//! fight, one save — mirroring Kotama's first tranche,
//! shrunk to the layer gate. All fixtures are generated
//! here (estate-authored, §3-clean): a skinned blocky
//! humanoid GLB, five motion-clip/1 documents, and the
//! game3d/1 scene/anim/profile/staging documents.
//!
//! Default run: the headless scripted replay with its
//! assertions (collision clamp, profile fight, staging
//! hits, save → load → continue hash-chain equality,
//! twin-run chain identity). `--render --out DIR` adds
//! the GPU gate: three frames through the Vulkan backend,
//! each rendered twice (twin-hash), mutually different,
//! non-blank, PNGs written to DIR.

use std::collections::BTreeMap;
use std::process::ExitCode;

use serde_json::{Value, json};
use torogao_game3d::anim::{ModelSkeleton, parse_clip_document};
use torogao_game3d::spec::{AnimDoc, ProfileDoc, Savestate, Scene, StagingDoc};
use torogao_game3d::world::Docs;
use torogao_game3d::{Event, Input, World};
use torogao_render3d::math::Mat4;
use torogao_render3d::model::{Model, load_model};

const DEF_TOKEN: &str = "game3d-fixture/1";

// (name, parent bone index, rest translation)
const BONES: [(&str, Option<usize>, [f64; 3]); 7] = [
    ("hips", None, [0.0, 0.95, 0.0]),
    ("spine", Some(0), [0.0, 0.28, 0.0]),
    ("head", Some(1), [0.0, 0.32, 0.0]),
    ("arm_l", Some(1), [0.3, 0.22, 0.0]),
    ("arm_r", Some(1), [-0.3, 0.22, 0.0]),
    ("leg_l", Some(0), [0.13, -0.02, 0.0]),
    ("leg_r", Some(0), [-0.13, -0.02, 0.0]),
];

fn quat_x(angle: f64) -> [f64; 4] {
    [(angle / 2.0).sin(), 0.0, 0.0, (angle / 2.0).cos()]
}

// ---------- GLB fixture ----------

struct BinWriter {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinWriter {
    fn new() -> BinWriter {
        BinWriter {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }
    fn add_accessor(&mut self, bytes: &[u8], component_type: u32, ty: &str, count: usize) -> usize {
        while self.data.len() % 4 != 0 {
            self.data.push(0);
        }
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()}));
        self.accessors.push(json!({"bufferView":self.views.len()-1,"componentType":component_type,"count":count,"type":ty}));
        self.accessors.len() - 1
    }
}

fn f32_bytes(v: &[[f32; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 12);
    for p in v {
        for x in p {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
    out
}

fn build_glb() -> Vec<u8> {
    // Mesh: stacked boxes, one per bone region.
    // (center, size, bone)
    let boxes: [([f32; 3], [f32; 3], usize); 7] = [
        ([0.0, 0.98, 0.0], [0.44, 0.24, 0.28], 0),
        ([0.0, 1.3, 0.0], [0.52, 0.6, 0.3], 1),
        ([0.0, 1.68, 0.0], [0.27, 0.3, 0.27], 2),
        ([0.4, 1.22, 0.0], [0.13, 0.56, 0.13], 3),
        ([-0.4, 1.22, 0.0], [0.13, 0.56, 0.13], 4),
        ([0.13, 0.46, 0.0], [0.17, 0.88, 0.17], 5),
        ([-0.13, 0.46, 0.0], [0.17, 0.88, 0.17], 6),
    ];
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-1.0, -1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, 1.0, 1.0],
                [-1.0, 1.0, 1.0],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [1.0, -1.0, -1.0],
                [-1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [1.0, 1.0, -1.0],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [1.0, -1.0, 1.0],
                [1.0, -1.0, -1.0],
                [1.0, 1.0, -1.0],
                [1.0, 1.0, 1.0],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [-1.0, -1.0, 1.0],
                [-1.0, 1.0, 1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, -1.0],
                [-1.0, 1.0, -1.0],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-1.0, -1.0, -1.0],
                [1.0, -1.0, -1.0],
                [1.0, -1.0, 1.0],
                [-1.0, -1.0, 1.0],
            ],
        ),
    ];
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut joints: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for (center, size, bone) in boxes {
        for (normal, corners) in &faces {
            let base = positions.len() as u32;
            for c in corners {
                positions.push([
                    center[0] + c[0] * size[0] / 2.0,
                    center[1] + c[1] * size[1] / 2.0,
                    center[2] + c[2] * size[2] / 2.0,
                ]);
                normals.push(*normal);
                joints.push([bone as u16, 0, 0, 0]);
                weights.push([1.0, 0.0, 0.0, 0.0]);
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    let mut w = BinWriter::new();
    let pos_acc = w.add_accessor(&f32_bytes(&positions), 5126, "VEC3", positions.len());
    if let Value::Object(a) = &mut w.accessors[pos_acc] {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        a.insert("min".into(), json!(min));
        a.insert("max".into(), json!(max));
    }
    let nrm_acc = w.add_accessor(&f32_bytes(&normals), 5126, "VEC3", normals.len());
    let mut joint_bytes = Vec::with_capacity(joints.len() * 8);
    for j in &joints {
        for x in j {
            joint_bytes.extend_from_slice(&x.to_le_bytes());
        }
    }
    let joint_acc = w.add_accessor(&joint_bytes, 5123, "VEC4", joints.len());
    let mut weight_bytes = Vec::with_capacity(weights.len() * 16);
    for wt in &weights {
        for x in wt {
            weight_bytes.extend_from_slice(&x.to_le_bytes());
        }
    }
    let weight_acc = w.add_accessor(&weight_bytes, 5126, "VEC4", weights.len());
    let mut idx_bytes = Vec::with_capacity(indices.len() * 4);
    for i in &indices {
        idx_bytes.extend_from_slice(&i.to_le_bytes());
    }
    let idx_acc = w.add_accessor(&idx_bytes, 5125, "SCALAR", indices.len());
    // Inverse bind matrices: inverse of each bone's world
    // matrix (rest pose).
    let mut locals = Vec::new();
    for (_, _, t) in BONES {
        locals.push(Mat4::from_trs(t, [0.0, 0.0, 0.0, 1.0], [1.0; 3]));
    }
    let mut ibm_bytes = Vec::with_capacity(7 * 64);
    for (i, (_, parent, _)) in BONES.iter().enumerate() {
        let mut world = locals[i];
        let mut p = *parent;
        while let Some(pi) = p {
            world = locals[pi].multiply(world);
            p = BONES[pi].1;
        }
        let inv = world.inverse();
        for c in inv.to_f32_cols() {
            ibm_bytes.extend_from_slice(&c.to_le_bytes());
        }
    }
    let ibm_acc = w.add_accessor(&ibm_bytes, 5126, "MAT4", 7);

    let mut nodes: Vec<Value> = Vec::new();
    for (i, (name, _, t)) in BONES.iter().enumerate() {
        let children: Vec<usize> = BONES
            .iter()
            .enumerate()
            .filter(|(_, (_, p, _))| *p == Some(i))
            .map(|(j, _)| j)
            .collect();
        let mut node = json!({"name": name, "translation": t});
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    nodes.push(json!({"name":"body-node","mesh":0}));

    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 7]}],
        "nodes": nodes,
        "meshes": [{"name": "body", "primitives": [{
            "attributes": {"POSITION": pos_acc, "NORMAL": nrm_acc, "JOINTS_0": joint_acc, "WEIGHTS_0": weight_acc},
            "indices": idx_acc, "material": 0}]}],
        "materials": [{"name": "body-mat", "pbrMetallicRoughness": {"baseColorFactor": [0.75, 0.55, 0.45, 1.0], "roughnessFactor": 0.85}}],
        "skins": [{"name": "skin", "joints": [0, 1, 2, 3, 4, 5, 6], "inverseBindMatrices": ibm_acc, "skeleton": 0}],
        "buffers": [{"byteLength": w.data.len()}],
        "bufferViews": w.views,
        "accessors": w.accessors,
    });
    let mut json_bytes = serde_json::to_vec(&gltf).expect("gltf json");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin = w.data.clone();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

// ---------- clip fixtures ----------

type Keys = Vec<(u32, [f64; 4])>;
type VKeys = Vec<(u32, [f64; 3])>;

fn clip_doc(
    id: &str,
    frames: u32,
    loop_: bool,
    rotations: Vec<(&str, Keys)>,
    translations: Vec<(&str, VKeys)>,
    sha: &str,
) -> String {
    // One track per bone (TMC-202), tracks ascending by
    // bone name (TMC-205 canonical order): merge the
    // rotation and translation channels per bone through
    // a BTreeMap, which yields both properties.
    let mut by_bone: BTreeMap<&str, Value> = BTreeMap::new();
    for (bone, keys) in rotations {
        let ks: Vec<Value> = keys
            .iter()
            .map(|(f, v)| json!({"frame": f, "value": v, "interpolation": "linear"}))
            .collect();
        by_bone.entry(bone).or_insert_with(|| json!({"bone": bone}))["rotation"] = json!(ks);
    }
    for (bone, keys) in translations {
        let ks: Vec<Value> = keys
            .iter()
            .map(|(f, v)| json!({"frame": f, "value": v, "interpolation": "linear"}))
            .collect();
        by_bone.entry(bone).or_insert_with(|| json!({"bone": bone}))["translation"] = json!(ks);
    }
    let tracks: Vec<Value> = by_bone.into_values().collect();
    let doc = json!({
        "format": "torogao-motion-clip/1",
        "id": id,
        "skeleton": {"def": DEF_TOKEN, "sha256": sha},
        "frames": frames,
        "loop": loop_,
        "groups": [{"kind": "body", "tracks": tracks}],
        "layers": [],
        "provenance": {"format": "torogao-take-provenance/1",
            "groups": [{"group": "body", "source_class": "authored", "converter": "authored"}]},
    });
    serde_json::to_string(&doc).expect("clip json")
}

fn build_clips(sha: &str) -> BTreeMap<String, torogao_motion_clip::Clip> {
    let docs: Vec<(String, String)> = vec![
        (
            "idle".into(),
            clip_doc(
                "idle",
                60,
                true,
                vec![],
                vec![(
                    "hips",
                    vec![
                        (0, [0.0, 0.95, 0.0]),
                        (30, [0.0, 0.965, 0.0]),
                        (59, [0.0, 0.95, 0.0]),
                    ],
                )],
                sha,
            ),
        ),
        (
            "run".into(),
            clip_doc(
                "run",
                40,
                true,
                vec![
                    (
                        "leg_l",
                        vec![
                            (0, quat_x(-0.55)),
                            (10, quat_x(0.0)),
                            (20, quat_x(0.55)),
                            (30, quat_x(0.0)),
                            (39, quat_x(-0.55)),
                        ],
                    ),
                    (
                        "leg_r",
                        vec![
                            (0, quat_x(0.55)),
                            (10, quat_x(0.0)),
                            (20, quat_x(-0.55)),
                            (30, quat_x(0.0)),
                            (39, quat_x(0.55)),
                        ],
                    ),
                    (
                        "arm_l",
                        vec![(0, quat_x(0.35)), (20, quat_x(-0.35)), (39, quat_x(0.35))],
                    ),
                    (
                        "arm_r",
                        vec![(0, quat_x(-0.35)), (20, quat_x(0.35)), (39, quat_x(-0.35))],
                    ),
                ],
                vec![(
                    "hips",
                    vec![
                        (0, [0.0, 0.93, 0.0]),
                        (10, [0.0, 0.97, 0.0]),
                        (20, [0.0, 0.93, 0.0]),
                        (30, [0.0, 0.97, 0.0]),
                        (39, [0.0, 0.93, 0.0]),
                    ],
                )],
                sha,
            ),
        ),
        (
            "attack".into(),
            clip_doc(
                "attack",
                86,
                false,
                vec![
                    (
                        "arm_r",
                        vec![
                            (0, quat_x(0.0)),
                            (30, quat_x(-1.1)),
                            (48, quat_x(0.85)),
                            (70, quat_x(0.2)),
                            (85, quat_x(0.0)),
                        ],
                    ),
                    (
                        "spine",
                        vec![
                            (0, quat_x(0.0)),
                            (30, quat_x(-0.15)),
                            (48, quat_x(0.25)),
                            (85, quat_x(0.0)),
                        ],
                    ),
                ],
                vec![],
                sha,
            ),
        ),
        (
            "hit".into(),
            clip_doc(
                "hit",
                30,
                false,
                vec![(
                    "spine",
                    vec![
                        (0, quat_x(0.0)),
                        (8, quat_x(0.4)),
                        (20, quat_x(0.15)),
                        (29, quat_x(0.0)),
                    ],
                )],
                vec![(
                    "hips",
                    vec![
                        (0, [0.0, 0.95, 0.0]),
                        (8, [0.0, 0.95, -0.12]),
                        (29, [0.0, 0.95, 0.0]),
                    ],
                )],
                sha,
            ),
        ),
        (
            "die".into(),
            clip_doc(
                "die",
                40,
                false,
                vec![("hips", vec![(0, quat_x(0.0)), (39, quat_x(-1.45))])],
                vec![("hips", vec![(0, [0.0, 0.95, 0.0]), (39, [0.0, 0.4, 0.0])])],
                sha,
            ),
        ),
    ];
    let mut out = BTreeMap::new();
    for (name, text) in docs {
        let clip = parse_clip_document(&format!("clips/{name}.json"), text.as_bytes())
            .unwrap_or_else(|e| panic!("fixture clip {name} must parse: {e}"));
        out.insert(name, clip);
    }
    out
}

// ---------- game3d documents ----------

fn anim_doc(id: &str, attack_staging: &str) -> AnimDoc {
    let doc = json!({
        "format": "game3d/1", "kind": "anim", "id": id,
        "clips": {
            "idle": {"source": "clips/idle.json"},
            "run": {"source": "clips/run.json"},
            "attack": {"source": "clips/attack.json"},
            "hit": {"source": "clips/hit.json"},
            "die": {"source": "clips/die.json"}
        },
        "segments": {"attack": [
            {"name": "start", "clip": "attack", "from": 0, "to": 30},
            {"name": "middle", "clip": "attack", "from": 30, "to": 48},
            {"name": "end", "clip": "attack", "from": 48, "to": 86}
        ]},
        "states": [
            {"name": "idle", "clip": "idle", "loop": true},
            {"name": "run", "clip": "run", "loop": true},
            {"name": "attack", "segments": "attack", "loop": false, "staging": attack_staging},
            {"name": "hit", "clip": "hit", "loop": false},
            {"name": "die", "clip": "die", "loop": false}
        ],
        "transitions": [
            {"from": "idle", "to": "run", "on": "cond:speed_gt:0.1"},
            {"from": "run", "to": "idle", "on": "cond:speed_le:0.1"},
            {"from": "*", "to": "attack", "on": "trigger:attack"},
            {"from": "*", "to": "hit", "on": "trigger:hit"},
            {"from": "attack", "to": "idle", "on": "end"},
            {"from": "hit", "to": "idle", "on": "end"}
        ],
        "initial": "idle", "blend_ticks": 6
    });
    AnimDoc::parse(serde_json::to_string(&doc).expect("json").as_bytes()).expect("anim doc parses")
}

fn grunt_profile() -> ProfileDoc {
    let doc = json!({
        "format": "game3d/1", "kind": "profile", "id": "grunt", "hp": 20,
        "states": [
            {"name": "idle", "anim": "idle"},
            {"name": "chase", "anim": "run", "move": {"toward": "target", "speed": 2.2}},
            {"name": "attack", "anim": "attack", "staging": "grunt-attack"},
            {"name": "recover", "anim": "idle"},
            {"name": "hit", "anim": "hit"},
            {"name": "dead", "anim": "die"}
        ],
        "transitions": [
            {"from": "idle", "to": "chase", "on": "dist_lt:4.5"},
            {"from": "chase", "to": "attack", "on": "dist_lt:1.7"},
            {"from": "attack", "to": "recover", "on": "anim_end"},
            {"from": "recover", "to": "chase", "on": "timer:30"},
            {"from": "*", "to": "hit", "on": "hit_taken"},
            {"from": "hit", "to": "chase", "on": "anim_end"},
            {"from": "*", "to": "dead", "on": "hp_le:0"}
        ],
        "initial": "idle"
    });
    ProfileDoc::parse(serde_json::to_string(&doc).expect("json").as_bytes())
        .expect("profile parses")
}

fn staging_doc(id: &str, strike: &str, with_camera: bool) -> StagingDoc {
    let mut steps = vec![
        json!({"at": 0, "do": "play", "target": "self", "state": "attack"}),
        json!({"at": 30, "do": "hitbox_on", "target": "self", "collider": strike, "damage": 10}),
        json!({"at": 48, "do": "hitbox_off", "target": "self", "collider": strike}),
    ];
    if with_camera {
        steps.insert(
            1,
            json!({"at": 8, "do": "camera", "keys": [
                {"tick": 8, "pos": [6.6, 1.7, -1.4], "look_at": "self"},
                {"tick": 24, "pos": [5.6, 1.4, -2.8], "look_at": "self"}
            ]}),
        );
        steps.insert(
            2,
            json!({"at": 20, "do": "event", "name": "strike_landed_window"}),
        );
    }
    let doc = json!({
        "format": "game3d/1", "kind": "staging", "id": id, "duration_ticks": 86, "steps": steps
    });
    StagingDoc::parse(serde_json::to_string(&doc).expect("json").as_bytes())
        .expect("staging parses")
}

fn scene_doc() -> Scene {
    scene_doc_impl(false, false, 0.0)
}

fn scene_doc_toon() -> Scene {
    scene_doc_impl(true, false, 0.0)
}

/// The P4 outline variant: the toon fixture whose
/// bindings also author an inverted-hull outline (width
/// + ink colour) on the room pieces and on both actors.
fn scene_doc_outline() -> Scene {
    scene_doc_impl(true, true, 0.02)
}

/// The outline gate's layer-off control: the SAME
/// bindings as the outline variant, width zeroed. The
/// toon shading is identical on both sides, so the
/// frame diff is the hull footprint and nothing else.
fn scene_doc_outline_off() -> Scene {
    scene_doc_impl(true, true, 0.0)
}

/// The P5 fixture scene: the E4 toon scene plus a
/// `toon_textures` authoring document (the scene's
/// painted textures come from render3d's authoring
/// route, not hand-made fixtures) and, when `grade`
/// is set, the scene's grade binding.
fn scene_doc_tex(grade: bool) -> Scene {
    let mut doc = scene_doc_json(true, false, 0.0);
    doc["toon_textures"] = toontex_doc();
    if grade {
        doc["grade"] = grade_doc();
    }
    Scene::parse(serde_json::to_string(&doc).expect("json").as_bytes()).expect("scene parses")
}

// The fixture authors the rim OFF, twice over: the
// material-3 params set the per-ID rim colour black,
// and the settings set the rim master strength to 0.
// Both the character path's rim and the set path's
// rim read the master strength, and both are
// continuous fresnel terms; this fixture's grammar is
// the authored ramp's banding, so the fixture chooses
// no rim. (Measured: with the contract defaults the
// frame smears to ~90 colours against legacy's ~40;
// clustered at byte/8 the band structure is the same
// 27-28 clusters — the spread is the continuous rim
// gradient crossing byte boundaries, not new bands.)
fn toontex_doc() -> Value {
    json!({
        "format": "torogao-toontex/1",
        "materials": [
            {"id": 3,
             "ramp": {"warm": [{"up_to": 0.35, "tint": [0.42, 0.38, 0.52]},
                               {"up_to": 1.0, "tint": [1.0, 0.98, 0.94]}],
                      "cool": [{"up_to": 0.35, "tint": [0.34, 0.38, 0.60]},
                               {"up_to": 1.0, "tint": [0.90, 0.94, 1.0]}]},
             "params": {"spec_exponent": 96.0, "rim_color": [0.0, 0.0, 0.0]}}
        ],
        "packed": {"size": [16, 16],
                   "background": {"material_id": 3, "ao": 1.0, "spec": 0.0, "metal": 0.0},
                   "islands": [{"rect": [0, 0, 4, 4], "material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0}]},
        "face_sdf": {"size": [4, 4],
                     "sdf": [[1.0, 1.0, 1.0, 1.0],
                             [1.0, 1.0, 1.0, 1.0],
                             [1.0, 1.0, 1.0, 1.0],
                             [1.0, 1.0, 1.0, 1.0]]},
        "sphere": {"size": [16, 16], "background": [0.0, 0.0, 0.0],
                   "center": [0.5, 0.35], "radius": 0.45, "softness": 0.5,
                   "color": [1.0, 1.0, 1.0]},
        "settings": {"rim_strength": 0.0}
    })
}

fn grade_doc() -> Value {
    json!({
        "palette": [
            [0.10, 0.09, 0.13], [0.16, 0.15, 0.19], [0.24, 0.22, 0.30],
            [0.35, 0.33, 0.38], [0.45, 0.42, 0.50], [0.50, 0.30, 0.25],
            [0.62, 0.55, 0.66], [0.78, 0.74, 0.82], [0.95, 0.93, 0.90]
        ],
        "grain": 0.0,
        "cell": 4
    })
}

fn scene_doc_impl(toon: bool, outline: bool, width: f64) -> Scene {
    let doc = scene_doc_json(toon, outline, width);
    Scene::parse(serde_json::to_string(&doc).expect("json").as_bytes()).expect("scene parses")
}

fn scene_doc_json(toon: bool, outline: bool, width: f64) -> Value {
    let mat = |albedo: [f64; 3]| {
        if outline {
            json!({"albedo": albedo, "roughness": 0.9,
                   "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0,
                            "outline_width": width,
                            "outline_color": [0.02, 0.02, 0.03]}})
        } else if toon {
            json!({"albedo": albedo, "roughness": 0.9,
                   "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0}})
        } else {
            json!({"albedo": albedo, "roughness": 0.9})
        }
    };
    let actor = |anim: &str| {
        if outline {
            json!({"type": "skinned_actor", "model": "hero.glb", "anim": anim,
                   "toon": {"material_id": 3, "ao": 0.92, "spec": 0.0, "metal": 0.0,
                            "outline_width": width,
                            "outline_color": [0.02, 0.02, 0.03]}})
        } else {
            json!({"type": "skinned_actor", "model": "hero.glb", "anim": anim})
        }
    };
    let piece = |name: &str, size: [f64; 3], t: [f64; 3], albedo: [f64; 3]| {
        json!({"name": name, "geometry": {"box": size}, "transform": {"t": t},
               "material": mat(albedo), "collider": "box"})
    };
    let aabb = |min: [f64; 3], max: [f64; 3]| json!({"aabb": {"min": min, "max": max}});
    let actor_colliders = vec![
        json!({"type": "collider", "shape": aabb([-0.35, 0.0, -0.35], [0.35, 1.75, 0.35]), "mode": "dynamic"}),
        json!({"type": "collider", "shape": aabb([-0.35, 0.0, -0.35], [0.35, 1.75, 0.35]), "mode": "hurtbox"}),
    ];
    let mut hero_components = vec![actor("hero-anim")];
    hero_components.extend(actor_colliders.clone());
    hero_components.push(json!({"type": "player"}));
    let mut grunt_components = vec![actor("grunt-anim")];
    grunt_components.extend(actor_colliders);
    grunt_components.push(json!({"type": "behaviour", "profile": "grunt"}));
    let doc = json!({
        "format": "game3d/1", "kind": "scene", "id": "room-01",
        "world": {"background": [0.16, 0.15, 0.19],
                  "sun": {"dir": [0.4, 0.8, 0.45], "energy": 3.0},
                  "fill": {"dir": [-0.5, 0.3, -0.6], "energy": 1.1},
                  "gravity": -18.0},
        "pieces": [
            piece("floor", [12.0, 0.2, 10.0], [0.0, -0.1, 0.0], [0.35, 0.33, 0.38]),
            piece("wall-n", [12.0, 2.4, 0.3], [0.0, 1.2, -5.0], [0.45, 0.42, 0.5]),
            piece("wall-s-w", [5.4, 2.4, 0.3], [-3.3, 1.2, 5.0], [0.45, 0.42, 0.5]),
            piece("wall-s-e", [5.4, 2.4, 0.3], [3.3, 1.2, 5.0], [0.45, 0.42, 0.5]),
            piece("wall-w", [0.3, 2.4, 10.0], [-6.0, 1.2, 0.0], [0.45, 0.42, 0.5]),
            piece("wall-e", [0.3, 2.4, 10.0], [6.0, 1.2, 0.0], [0.45, 0.42, 0.5]),
            piece("block", [1.5, 1.2, 1.5], [0.0, 0.6, -3.0], [0.5, 0.3, 0.25])
        ],
        "entities": [
            {"id": "hero", "parent": null, "transform": {"t": [0.0, 0.0, 2.5]}, "components": hero_components},
            {"id": "hero-strike", "parent": "hero", "transform": {"t": [0.0, 1.25, 0.6]},
             "components": [json!({"type": "collider", "shape": {"sphere": {"c": [0.0, 0.0, 0.0], "r": 0.6}}, "mode": "hitbox"})]},
            {"id": "grunt", "parent": null, "transform": {"t": [5.0, 0.0, -4.0]}, "components": grunt_components},
            {"id": "grunt-strike", "parent": "grunt", "transform": {"t": [0.0, 1.25, 0.6]},
             "components": [json!({"type": "collider", "shape": {"sphere": {"c": [0.0, 0.0, 0.0], "r": 0.6}}, "mode": "hitbox"})]},
            {"id": "savepoint", "parent": null, "transform": {"t": [4.8, 0.0, 4.2]},
             "components": [
                json!({"type": "collider", "shape": aabb([-0.7, 0.0, -0.7], [0.7, 1.6, 0.7]), "mode": "trigger"}),
                json!({"type": "save_point"})
             ]}
        ],
        "camera": {"mode": "follow", "target": "hero", "offset": [0.0, 3.4, 6.0], "look_offset": [0.0, 1.1, 0.0], "lerp": 0.2}
    });
    doc
}

// ---------- the replay ----------

struct Fixture {
    scene: Scene,
    docs: Docs,
    skeletons: BTreeMap<String, ModelSkeleton>,
    model: Model,
}

fn build_fixture() -> Fixture {
    build_fixture_with(scene_doc())
}

fn build_fixture_with(scene: Scene) -> Fixture {
    let glb = build_glb();
    let model = load_model(&glb).expect("fixture GLB loads");
    let skeleton = ModelSkeleton::new(&model, DEF_TOKEN);
    let sha = skeleton.sha256();
    let clips = build_clips(&sha);
    let mut docs = Docs::default();
    docs.anims
        .insert("hero-anim".into(), anim_doc("hero-anim", "hero-attack"));
    docs.anims
        .insert("grunt-anim".into(), anim_doc("grunt-anim", "grunt-attack"));
    docs.profiles.insert("grunt".into(), grunt_profile());
    docs.stagings.insert(
        "hero-attack".into(),
        staging_doc("hero-attack", "hero-strike", false),
    );
    docs.stagings.insert(
        "grunt-attack".into(),
        staging_doc("grunt-attack", "grunt-strike", true),
    );
    docs.clips.insert("hero-anim".into(), clips.clone());
    docs.clips.insert("grunt-anim".into(), clips);
    let mut skeletons = BTreeMap::new();
    skeletons.insert("hero.glb".into(), skeleton);
    Fixture {
        scene,
        docs,
        skeletons,
        model,
    }
}

struct Checker {
    failures: Vec<String>,
}

impl Checker {
    fn check(&mut self, cond: bool, msg: &str) {
        if cond {
            println!("  ok: {msg}");
        } else {
            println!("  FAIL: {msg}");
            self.failures.push(msg.to_string());
        }
    }
}

fn dist(world: &World, a: usize, b: usize) -> f64 {
    let pa = world.entity_position(a);
    let pb = world.entity_position(b);
    pa.minus(pb).length()
}

fn run_replay(fx: &Fixture) -> (Vec<String>, Checker) {
    let mut ck = Checker {
        failures: Vec::new(),
    };
    let mut world = World::load(&fx.scene, &fx.docs, &fx.skeletons).expect("world loads");
    let hero = world.entity_index("hero").expect("hero");
    let grunt = world.entity_index("grunt").expect("grunt");
    let mut chain: Vec<String> = Vec::new();
    let mut all_events: Vec<Event> = Vec::new();
    let step = |world: &mut World, input: &Input, chain: &mut Vec<String>, all: &mut Vec<Event>| {
        let evs = world.step(input).expect("step runs");
        chain.push(world.last_hash().to_string());
        all.extend(evs);
    };

    // Phase A: run north into the interior block; the
    // collision clamp stops the hero at the exact face.
    let north = Input {
        move_: [0.0, -1.0],
        ..Default::default()
    };
    for _ in 0..85 {
        step(&mut world, &north, &mut chain, &mut all_events);
    }
    let hp = world.entity_position(hero);
    ck.check(
        (hp.z - (-1.90)).abs() < 1e-9,
        &format!("collision clamp: hero z == -1.90 exactly (got {})", hp.z),
    );
    ck.check(hp.x.abs() < 1e-9, "hero ran straight (x == 0)");
    ck.check(
        world.profile_state_of(grunt) == Some("idle"),
        "grunt still idle (hero outside its chase range)",
    );

    // Phase B: close on the grunt; it chases, attacks, and
    // its staging hit lands on the hero.
    let mut grunt_hit_hero = false;
    let mut hero_was_hit = false;
    let mut staging_event = false;
    for _ in 0..400 {
        let a = world.entity_position(hero);
        let b = world.entity_position(grunt);
        let d = [b.x - a.x, b.z - a.z];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
        let input = Input {
            move_: [d[0] / l, d[1] / l],
            ..Default::default()
        };
        let before = all_events.len();
        step(&mut world, &input, &mut chain, &mut all_events);
        for e in &all_events[before..] {
            match e {
                Event::Hit {
                    source,
                    target,
                    damage,
                    ..
                } if source == "grunt" && target == "hero" && *damage == 10 => {
                    grunt_hit_hero = true;
                }
                Event::Named { name, .. } if name == "strike_landed_window" => staging_event = true,
                _ => {}
            }
        }
        if world.anim_state_of(hero) == Some("hit") {
            hero_was_hit = true;
        }
        if grunt_hit_hero && hero_was_hit {
            break;
        }
    }
    ck.check(
        staging_event,
        "grunt staging fired its named event (strike_landed_window)",
    );
    ck.check(
        grunt_hit_hero,
        "grunt staging hit landed on the hero (hit event, damage 10)",
    );
    ck.check(
        hero_was_hit,
        "hero entered the hit anim state on the following tick",
    );

    // Phase C: the hero attacks twice; the grunt dies.
    let mut hero_hits = 0usize;
    for _ in 0..600 {
        if world.profile_state_of(grunt) == Some("dead") {
            break;
        }
        let d = dist(&world, hero, grunt);
        let state = world.anim_state_of(hero).unwrap_or("").to_string();
        let before = all_events.len();
        let input = if d <= 1.15 && (state == "idle" || state == "run") {
            Input {
                attack: true,
                ..Default::default()
            }
        } else if d > 1.0 {
            let a = world.entity_position(hero);
            let b = world.entity_position(grunt);
            let dd = [b.x - a.x, b.z - a.z];
            let l = (dd[0] * dd[0] + dd[1] * dd[1]).sqrt().max(1e-9);
            Input {
                move_: [dd[0] / l, dd[1] / l],
                ..Default::default()
            }
        } else {
            Input::default()
        };
        step(&mut world, &input, &mut chain, &mut all_events);
        for e in &all_events[before..] {
            if let Event::Hit {
                source,
                target,
                damage,
                ..
            } = e
            {
                if source == "hero" && target == "grunt" && *damage == 10 {
                    hero_hits += 1;
                }
            }
        }
    }
    ck.check(
        hero_hits == 2,
        &format!("hero staging hit landed exactly twice (got {hero_hits})"),
    );
    ck.check(
        world.profile_state_of(grunt) == Some("dead"),
        "grunt profile reached dead after two hits",
    );
    ck.check(world.hp_of(grunt) == Some(0), "grunt hp is 0");
    ck.check(
        world.anim_state_of(grunt) == Some("die"),
        "grunt anim state is die",
    );
    let save0 = world.save();
    ck.check(
        save0.entities["grunt"].alive == false,
        "savestate records the grunt as not alive",
    );

    // Phase D: walk to the save point, save, continue,
    // load, continue identically.
    let sp = world.entity_index("savepoint").expect("savepoint");
    let _ = sp;
    let mut entered = false;
    for _ in 0..400 {
        if world.save_armed() {
            break;
        }
        let a = world.entity_position(hero);
        let d = [4.8 - a.x, 4.2 - a.z];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
        let before = all_events.len();
        step(
            &mut world,
            &Input {
                move_: [d[0] / l, d[1] / l],
                ..Default::default()
            },
            &mut chain,
            &mut all_events,
        );
        for e in &all_events[before..] {
            if let Event::TriggerEnter {
                trigger, entity, ..
            } = e
            {
                if trigger == "savepoint" && entity == "hero" {
                    entered = true;
                }
            }
        }
    }
    ck.check(entered, "save point trigger enter fired for the hero");
    ck.check(
        world.save_armed(),
        "saving is armed standing in the save point",
    );
    // Settle: no staging running and the hero back at idle
    // with its crossfade spent — the savestate document
    // carries neither stagings nor blend state (spec §7:
    // state not listed does not exist), so the save is
    // taken at a boundary where both are empty.
    for _ in 0..300 {
        if world.stagings_active() == 0 && world.anim_state_of(hero) == Some("idle") {
            break;
        }
        step(&mut world, &Input::default(), &mut chain, &mut all_events);
    }
    ck.check(
        world.stagings_active() == 0,
        "no staging running at the save boundary",
    );
    for _ in 0..10 {
        step(&mut world, &Input::default(), &mut chain, &mut all_events);
    }
    let save = world.save();
    let save_doc = save.to_document();
    let parsed = Savestate::parse(save_doc.as_bytes()).expect("own savestate verifies");
    ck.check(parsed == save, "savestate survives document round-trip");

    let east = Input {
        move_: [1.0, 0.0],
        ..Default::default()
    };
    let mut chain_a: Vec<String> = Vec::new();
    for _ in 0..60 {
        let evs = world.step(&east).expect("step runs");
        all_events.extend(evs);
        chain_a.push(world.last_hash().to_string());
    }
    world.apply_save(&parsed).expect("load restores");
    ck.check(world.tick() == save.tick, "load restores the tick");
    ck.check(
        world.state_hash() == save.hash(),
        "load restores the exact saved state hash",
    );
    let mut chain_b: Vec<String> = Vec::new();
    for _ in 0..60 {
        world.step(&east).expect("step runs");
        chain_b.push(world.last_hash().to_string());
    }
    ck.check(
        chain_a == chain_b,
        "save → load → continue reproduces the uninterrupted hash chain",
    );
    chain.extend(chain_a);
    (chain, ck)
}

// ---------- hitstop gate (addendum §10, B5) ----------
//
// Delilah's HitStop FSM waits 0.1 s on a normal hit
// (MINING-C1 §4.6) = 6 ticks at this layer's 1/60 clock.
// The scenario: a passive grunt, the hero walks up and
// attacks once; the hero staging turns its hitbox on at
// local tick 30 and (in the hitstop variant) fires
// `hitstop 6` on the same tick, after the hitbox step in
// document order, so the hit lands on the firing tick and
// the freeze covers the six ticks after it.

const HITSTOP_TICKS: u32 = 6;

fn time_control_docs(fx: &Fixture, hitstop: bool) -> Docs {
    // A passive grunt: no transitions, so nothing on the
    // grunt side moves, attacks, or runs a staging — the
    // only staging in the scenario is the hero's.
    let profile = json!({
        "format": "game3d/1", "kind": "profile", "id": "grunt", "hp": 20,
        "states": [{"name": "idle", "anim": "idle"}],
        "transitions": [],
        "initial": "idle"
    });
    let mut steps = vec![
        json!({"at": 0, "do": "play", "target": "self", "state": "attack"}),
        json!({"at": 30, "do": "hitbox_on", "target": "self", "collider": "hero-strike", "damage": 10}),
    ];
    if hitstop {
        steps.push(json!({"at": 30, "do": "hitstop", "ticks": HITSTOP_TICKS}));
    }
    steps.push(json!({"at": 48, "do": "hitbox_off", "target": "self", "collider": "hero-strike"}));
    steps.push(json!({"at": 50, "do": "event", "name": "window_end"}));
    let staging = json!({
        "format": "game3d/1", "kind": "staging", "id": "hero-attack",
        "duration_ticks": 86, "steps": steps
    });
    let mut docs = Docs {
        anims: fx.docs.anims.clone(),
        profiles: fx.docs.profiles.clone(),
        stagings: fx.docs.stagings.clone(),
        clips: fx.docs.clips.clone(),
    };
    docs.profiles.insert(
        "grunt".into(),
        ProfileDoc::parse(serde_json::to_string(&profile).expect("json").as_bytes())
            .expect("passive profile parses"),
    );
    docs.stagings.insert(
        "hero-attack".into(),
        StagingDoc::parse(serde_json::to_string(&staging).expect("json").as_bytes())
            .expect("hitstop staging parses"),
    );
    docs
}

struct TcRun {
    chain: Vec<String>,
    hero_anim_tick: Vec<u32>,
    hero_state: Vec<String>,
    hitstop: Vec<u32>,
    named: Vec<(u64, String)>,
    hits: Vec<u64>,
}

/// Walk to the grunt, attack once, then stand for 140
/// ticks. Returns the recorded run, with the world left
/// at the final tick (the save gate drives its own).
fn tc_script(world: &mut World) -> TcRun {
    let hero = world.entity_index("hero").expect("hero");
    let grunt = world.entity_index("grunt").expect("grunt");
    let mut run = TcRun {
        chain: Vec::new(),
        hero_anim_tick: Vec::new(),
        hero_state: Vec::new(),
        hitstop: Vec::new(),
        named: Vec::new(),
        hits: Vec::new(),
    };
    let record = |world: &mut World, run: &mut TcRun, input: &Input| {
        let evs = world.step(input).expect("step runs");
        run.chain.push(world.last_hash().to_string());
        run.hero_anim_tick
            .push(world.anim_tick_of(hero).unwrap_or(0));
        run.hero_state
            .push(world.anim_state_of(hero).unwrap_or("").to_string());
        run.hitstop.push(world.hitstop_left());
        for e in evs {
            match e {
                Event::Named { tick, name } => run.named.push((tick, name)),
                Event::Hit { tick, .. } => run.hits.push(tick),
                _ => {}
            }
        }
    };
    for _ in 0..400 {
        if dist(world, hero, grunt) <= 1.15 {
            break;
        }
        let a = world.entity_position(hero);
        let b = world.entity_position(grunt);
        let d = [b.x - a.x, b.z - a.z];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
        record(
            world,
            &mut run,
            &Input {
                move_: [d[0] / l, d[1] / l],
                ..Default::default()
            },
        );
    }
    record(
        world,
        &mut run,
        &Input {
            attack: true,
            ..Default::default()
        },
    );
    for _ in 0..140 {
        record(world, &mut run, &Input::default());
    }
    run
}

fn run_time_control_gate(fx: &Fixture) -> Checker {
    let mut ck = Checker {
        failures: Vec::new(),
    };
    let docs_h = time_control_docs(fx, true);
    let docs_c = time_control_docs(fx, false);
    let mut w = World::load(&fx.scene, &docs_h, &fx.skeletons).expect("world loads");
    let h1 = tc_script(&mut w);
    let mut w = World::load(&fx.scene, &docs_h, &fx.skeletons).expect("world loads");
    let h2 = tc_script(&mut w);
    let mut w = World::load(&fx.scene, &docs_c, &fx.skeletons).expect("world loads");
    let c = tc_script(&mut w);

    ck.check(
        h1.chain == h2.chain,
        "hitstop run: twin-run hash chains identical",
    );
    ck.check(
        h1.hits.len() == 1 && c.hits.len() == 1 && h1.hits == c.hits,
        "the staging hit lands once, on the same tick, in both runs",
    );
    // T = the firing tick: first recorded tick whose
    // post-step hitstop remainder is the full window.
    let t = h1
        .hitstop
        .iter()
        .position(|&x| x == HITSTOP_TICKS)
        .expect("hitstop fired");
    ck.check(
        h1.chain[..t] == c.chain[..t],
        "chains identical before the hitstop window",
    );
    ck.check(
        (t..=t + HITSTOP_TICKS as usize).all(|i| h1.chain[i] != c.chain[i]),
        "chains diverge on the firing tick and every frozen tick",
    );
    ck.check(
        (t..=t + HITSTOP_TICKS as usize).all(|i| h1.hero_anim_tick[i] == h1.hero_anim_tick[t]),
        "anim tick frozen across the whole window",
    );
    ck.check(
        (t..t + HITSTOP_TICKS as usize).all(|i| c.hero_anim_tick[i + 1] == c.hero_anim_tick[i] + 1),
        "control anim tick advances every tick across the window",
    );
    // After the window the anim trajectory is the control
    // trajectory delayed by exactly the window length.
    let n = HITSTOP_TICKS as usize;
    ck.check(
        (0..(h1.hero_anim_tick.len() - t - n)).all(|i| {
            h1.hero_anim_tick[t + n + i] == c.hero_anim_tick[t + i]
                && h1.hero_state[t + n + i] == c.hero_state[t + i]
        }),
        "post-window anim state equals the control's, delayed by exactly the window",
    );
    let ev_h = h1
        .named
        .iter()
        .find(|(_, nm)| nm == "window_end")
        .map(|(tk, _)| *tk);
    let ev_c = c
        .named
        .iter()
        .find(|(_, nm)| nm == "window_end")
        .map(|(tk, _)| *tk);
    ck.check(
        ev_h.is_some() && ev_c.is_some() && ev_h.unwrap() == ev_c.unwrap() + HITSTOP_TICKS as u64,
        "the post-window staging event fires exactly one window later",
    );
    ck.check(
        h1.hero_state.last() == c.hero_state.last()
            && h1.hero_state.last().map(String::as_str) == Some("idle"),
        "both runs re-converge in the idle anim state",
    );

    // Save → load inside the window.
    let mut w = World::load(&fx.scene, &docs_h, &fx.skeletons).expect("world loads");
    let hero = w.entity_index("hero").expect("hero");
    let grunt = w.entity_index("grunt").expect("grunt");
    for _ in 0..400 {
        if dist(&w, hero, grunt) <= 1.15 {
            break;
        }
        let a = w.entity_position(hero);
        let b = w.entity_position(grunt);
        let d = [b.x - a.x, b.z - a.z];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-9);
        w.step(&Input {
            move_: [d[0] / l, d[1] / l],
            ..Default::default()
        })
        .expect("step runs");
    }
    w.step(&Input {
        attack: true,
        ..Default::default()
    })
    .expect("step runs");
    // Advance into the window until 3 freeze ticks remain.
    let mut guard = 0;
    while w.hitstop_left() != 3 {
        w.step(&Input::default()).expect("step runs");
        guard += 1;
        assert!(guard < 200, "hitstop window reached");
    }
    let save = w.save();
    ck.check(
        save.hitstop_ticks == 3,
        "savestate captures the mid-window hitstop remainder",
    );
    let parsed = Savestate::parse(save.to_document().as_bytes()).expect("own savestate verifies");
    ck.check(
        parsed == save,
        "mid-window savestate survives document round-trip",
    );
    let mut chain_a: Vec<String> = Vec::new();
    for _ in 0..50 {
        w.step(&Input::default()).expect("step runs");
        chain_a.push(w.last_hash().to_string());
    }
    w.apply_save(&parsed).expect("load restores");
    ck.check(
        w.tick() == save.tick && w.hitstop_left() == 3,
        "load restores the tick and the hitstop remainder",
    );
    ck.check(
        w.state_hash() == save.hash(),
        "load restores the exact mid-window state hash",
    );
    let mut chain_b: Vec<String> = Vec::new();
    for _ in 0..50 {
        w.step(&Input::default()).expect("step runs");
        chain_b.push(w.last_hash().to_string());
    }
    ck.check(
        chain_a == chain_b,
        "save → load inside the window reproduces the uninterrupted hash chain",
    );
    ck
}

fn headless_gate() -> i32 {
    let fx = build_fixture();
    println!("run 1:");
    let (chain1, ck1) = run_replay(&fx);
    println!("run 2 (twin):");
    let (chain2, ck2) = run_replay(&fx);
    let mut failures = ck1.failures.len() + ck2.failures.len();
    if chain1 != chain2 {
        println!("  FAIL: twin-run hash chains differ");
        failures += 1;
    } else {
        println!(
            "  ok: twin-run hash chains identical ({} ticks)",
            chain1.len()
        );
    }
    println!("chain head: {}", chain1.last().cloned().unwrap_or_default());
    println!("ticks: {}", chain1.len());
    println!("hitstop gate:");
    let ck3 = run_time_control_gate(&fx);
    failures += ck3.failures.len();
    if failures == 0 {
        println!("SLICE GATE: PASS");
        0
    } else {
        println!("SLICE GATE: FAIL ({failures} failures)");
        1
    }
}

// ---------- render gate ----------

fn render_gate(out_dir: &str) -> i32 {
    use torogao_game3d::render::render_world;
    use torogao_render3d::backend::RenderBackend;
    use torogao_render3d::backend::vulkan::VulkanBackend;
    use torogao_render3d::compare::{Image, sha256_hex, write_png};

    let fx = build_fixture();
    let mut models = BTreeMap::new();
    models.insert("hero.glb".to_string(), fx.model);
    let fx2_scene = &fx.scene;
    let _ = fx2_scene;
    let mut backend = match VulkanBackend::new() {
        Ok(b) => b,
        Err(e) => {
            println!("RENDER GATE: backend unavailable: {e}");
            return 1;
        }
    };
    println!("backend: {}", backend.describe());
    std::fs::create_dir_all(out_dir).expect("out dir");

    let frames: [(&str, Vec<Input>); 3] = [
        ("idle30", vec![Input::default(); 30]),
        (
            "run90",
            vec![
                Input {
                    move_: [1.0, 0.0],
                    ..Default::default()
                };
                90
            ],
        ),
        ("attack-mid", {
            let mut v = vec![Input {
                attack: true,
                ..Default::default()
            }];
            v.extend(vec![Input::default(); 38]);
            v
        }),
    ];
    let mut hashes: Vec<String> = Vec::new();
    let mut failures = 0usize;
    for (name, inputs) in &frames {
        let mut world = World::load(&fx.scene, &fx.docs, &fx.skeletons).expect("world loads");
        for input in inputs {
            world.step(input).expect("step runs");
        }
        let mut twin: Vec<String> = Vec::new();
        for _ in 0..2 {
            let frame = render_world(&world, &models, &mut backend, 480, 360).expect("render runs");
            let hash = sha256_hex(&frame.rgba);
            twin.push(hash);
            if twin.len() == 1 {
                let img = Image {
                    width: frame.width,
                    height: frame.height,
                    rgba: frame.rgba.clone(),
                };
                write_png(
                    &std::path::PathBuf::from(format!("{out_dir}/{name}.png")),
                    &img,
                )
                .expect("png writes");
                // Non-blank census: distinct colours and
                // non-background share (background = the
                // corner pixel).
                let bg = &frame.rgba[0..4];
                let mut colours = std::collections::BTreeSet::new();
                let mut non_bg = 0usize;
                for px in frame.rgba.chunks_exact(4) {
                    colours.insert([px[0], px[1], px[2]]);
                    if px[..3] != bg[..3] {
                        non_bg += 1;
                    }
                }
                let total = (frame.width * frame.height) as usize;
                let share = non_bg as f64 / total as f64;
                println!(
                    "{name}: colours={} non-background={:.1}%",
                    colours.len(),
                    share * 100.0
                );
                if colours.len() < 8 {
                    println!("  FAIL: fewer than 8 distinct colours");
                    failures += 1;
                }
                if share < 0.05 {
                    println!("  FAIL: under 5% non-background pixels");
                    failures += 1;
                }
            }
        }
        if twin[0] != twin[1] {
            println!(
                "{name}: FAIL twin render hashes differ ({} vs {})",
                twin[0], twin[1]
            );
            failures += 1;
        } else {
            println!("{name}: twin render hash {}", twin[0]);
        }
        hashes.push(twin[0].clone());
    }
    if hashes[0] == hashes[1] || hashes[1] == hashes[2] || hashes[0] == hashes[2] {
        println!("FAIL: frames at different ticks are not mutually different");
        failures += 1;
    }
    if failures == 0 {
        println!("RENDER GATE: PASS");
        0
    } else {
        println!("RENDER GATE: FAIL ({failures} failures)");
        1
    }
}

// ---------- toon finish gate (E4) ----------

/// Render a 12-tick moving sequence through the toon finish
/// layer (the fixture's room pieces carry a `toon` material
/// binding) and through the legacy path (same scene, no
/// binding), twin-rendering every toon frame. Proxies:
/// twin byte-identity per frame, and band consistency —
/// the toon frames' distinct-colour count must be strictly
/// below the legacy frames' on the same world states.
/// Fixture-class gate: box-room geometry, evidencing the
/// layer's binding, banding and determinism, not artwork.
fn render_toon_gate(out_dir: &str) -> i32 {
    use torogao_game3d::render::render_world;
    use torogao_render3d::backend::RenderBackend;
    use torogao_render3d::backend::vulkan::VulkanBackend;
    use torogao_render3d::compare::{Image, sha256_hex, write_png};

    let fx_toon = build_fixture_with(scene_doc_toon());
    let fx_legacy = build_fixture();
    let mut models = BTreeMap::new();
    models.insert("hero.glb".to_string(), fx_toon.model);
    let mut backend = match VulkanBackend::new() {
        Ok(b) => b,
        Err(e) => {
            println!("TOON RENDER GATE: backend unavailable: {e}");
            return 1;
        }
    };
    println!("backend: {}", backend.describe());
    std::fs::create_dir_all(out_dir).expect("out dir");

    let mut world_toon =
        World::load(&fx_toon.scene, &fx_toon.docs, &fx_toon.skeletons).expect("toon world loads");
    let mut world_legacy = World::load(&fx_legacy.scene, &fx_legacy.docs, &fx_legacy.skeletons)
        .expect("legacy world loads");
    let input = Input {
        move_: [1.0, 0.0],
        ..Default::default()
    };
    let mut failures = 0usize;
    let mut prev: Option<Vec<u8>> = None;
    for tick in 0..12 {
        world_toon.step(&input).expect("toon step runs");
        world_legacy.step(&input).expect("legacy step runs");
        let mut twin: Vec<String> = Vec::new();
        let mut frame_rgba: Vec<u8> = Vec::new();
        for _ in 0..2 {
            let frame =
                render_world(&world_toon, &models, &mut backend, 480, 360).expect("toon render");
            twin.push(sha256_hex(&frame.rgba));
            frame_rgba = frame.rgba;
        }
        if twin[0] != twin[1] {
            println!("tick {tick}: FAIL twin render hashes differ");
            failures += 1;
        }
        let legacy =
            render_world(&world_legacy, &models, &mut backend, 480, 360).expect("legacy render");
        let colours = |rgba: &[u8]| -> usize {
            rgba.chunks_exact(4)
                .map(|px| [px[0], px[1], px[2]])
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        };
        let (ct, cl) = (colours(&frame_rgba), colours(&legacy.rgba));
        // Adjacent-frame change fraction (temporal proxy,
        // reported, not gated: the camera follows the hero).
        let change = match &prev {
            Some(p) => {
                let diff = frame_rgba
                    .chunks_exact(4)
                    .zip(p.chunks_exact(4))
                    .filter(|(a, b)| a[..3] != b[..3])
                    .count();
                diff as f64 / (frame_rgba.len() / 4) as f64
            }
            None => 0.0,
        };
        println!(
            "tick {tick}: toon colours={ct} legacy colours={cl} change={change:.3} hash={}",
            &twin[0][..16]
        );
        if ct >= cl {
            println!("tick {tick}: FAIL banded colours {ct} !< legacy {cl}");
            failures += 1;
        }
        if tick == 11 {
            let img = Image {
                width: 480,
                height: 360,
                rgba: frame_rgba.clone(),
            };
            write_png(
                &std::path::PathBuf::from(format!("{out_dir}/toon-tick11.png")),
                &img,
            )
            .expect("png writes");
        }
        prev = Some(frame_rgba);
    }
    if failures == 0 {
        println!("TOON RENDER GATE: PASS");
        0
    } else {
        println!("TOON RENDER GATE: FAIL ({failures} failures)");
        1
    }
}

// ---------- painted-texture + grade gate (P5) ----------

/// Render the E4 toon fixture sequence three ways:
/// legacy (no binding), authored textures (the scene's
/// toon textures come from render3d's authoring route,
/// not hand-made fixtures), and authored textures plus
/// the scene grade. Proxies: twin byte-identity on the
/// authored and graded paths; band consistency of the
/// authored path against legacy (strictly fewer
/// distinct colours, the E4 family); the graded frames
/// are exactly the grade spec applied to the authored
/// frames — every graded pixel is a palette entry (the
/// fixture grade's grain is 0) and sampled pixels equal
/// the independently computed nearest palette entry of
/// the authored frame's pixel. Fixture-class gate, in
/// the E4 shape.
fn render_tex_gate(out_dir: &str) -> i32 {
    use torogao_game3d::render::render_world;
    use torogao_render3d::backend::RenderBackend;
    use torogao_render3d::backend::vulkan::VulkanBackend;
    use torogao_render3d::compare::{Image, sha256_hex, write_png};

    let fx_tex = build_fixture_with(scene_doc_tex(false));
    let fx_graded = build_fixture_with(scene_doc_tex(true));
    let fx_legacy = build_fixture();
    let mut models = BTreeMap::new();
    models.insert("hero.glb".to_string(), fx_tex.model);
    let mut backend = match VulkanBackend::new() {
        Ok(b) => b,
        Err(e) => {
            println!("TOONTEX RENDER GATE: backend unavailable: {e}");
            return 1;
        }
    };
    println!("backend: {}", backend.describe());
    std::fs::create_dir_all(out_dir).expect("out dir");

    // The fixture grade's palette, as bytes — the same
    // quantization the grade's parse performs, computed
    // here from the document so the per-pixel check is
    // an independent implementation of the spec.
    let palette: Vec<[u8; 3]> = grade_doc()["palette"]
        .as_array()
        .expect("palette array")
        .iter()
        .map(|e| {
            let a = e.as_array().expect("palette entry");
            [0usize, 1, 2].map(|i| (a[i].as_f64().expect("palette number") * 255.0).round() as u8)
        })
        .collect();
    let nearest = |px: &[u8]| -> [u8; 3] {
        let mut best = palette[0];
        let mut best_d = u32::MAX;
        for entry in &palette {
            let d: u32 = (0..3)
                .map(|c| {
                    let diff = i32::from(px[c]) - i32::from(entry[c]);
                    (diff * diff) as u32
                })
                .sum();
            if d < best_d {
                best_d = d;
                best = *entry;
            }
        }
        best
    };

    let mut world_tex =
        World::load(&fx_tex.scene, &fx_tex.docs, &fx_tex.skeletons).expect("tex world loads");
    let mut world_graded = World::load(&fx_graded.scene, &fx_graded.docs, &fx_graded.skeletons)
        .expect("graded world loads");
    let mut world_legacy = World::load(&fx_legacy.scene, &fx_legacy.docs, &fx_legacy.skeletons)
        .expect("legacy world loads");
    let input = Input {
        move_: [1.0, 0.0],
        ..Default::default()
    };
    let mut failures = 0usize;
    for tick in 0..12 {
        world_tex.step(&input).expect("tex step runs");
        world_graded.step(&input).expect("graded step runs");
        world_legacy.step(&input).expect("legacy step runs");
        let mut tex_twin: Vec<String> = Vec::new();
        let mut tex_rgba: Vec<u8> = Vec::new();
        for _ in 0..2 {
            let frame =
                render_world(&world_tex, &models, &mut backend, 480, 360).expect("tex render");
            tex_twin.push(sha256_hex(&frame.rgba));
            tex_rgba = frame.rgba;
        }
        if tex_twin[0] != tex_twin[1] {
            println!("tick {tick}: FAIL authored twin render hashes differ");
            failures += 1;
        }
        let mut graded_twin: Vec<String> = Vec::new();
        let mut graded_rgba: Vec<u8> = Vec::new();
        for _ in 0..2 {
            let frame = render_world(&world_graded, &models, &mut backend, 480, 360)
                .expect("graded render");
            graded_twin.push(sha256_hex(&frame.rgba));
            graded_rgba = frame.rgba;
        }
        if graded_twin[0] != graded_twin[1] {
            println!("tick {tick}: FAIL graded twin render hashes differ");
            failures += 1;
        }
        let legacy =
            render_world(&world_legacy, &models, &mut backend, 480, 360).expect("legacy render");
        let colours = |rgba: &[u8]| -> usize {
            rgba.chunks_exact(4)
                .map(|px| [px[0], px[1], px[2]])
                .collect::<std::collections::BTreeSet<_>>()
                .len()
        };
        let (ct, cl, cg) = (
            colours(&tex_rgba),
            colours(&legacy.rgba),
            colours(&graded_rgba),
        );
        // Grade exactness: every graded pixel is a
        // palette entry, and sampled pixels are the
        // nearest entry of the authored frame's pixel.
        let palette_set: std::collections::BTreeSet<[u8; 3]> =
            palette.iter().copied().collect();
        let mut off_palette = 0usize;
        let mut off_nearest = 0usize;
        for (i, px) in graded_rgba.chunks_exact(4).enumerate() {
            if !palette_set.contains(&[px[0], px[1], px[2]]) {
                off_palette += 1;
            }
            if i % 997 == 0 {
                let src = &tex_rgba[i * 4..i * 4 + 4];
                if nearest(src) != [px[0], px[1], px[2]] {
                    off_nearest += 1;
                }
            }
        }
        println!(
            "tick {tick}: tex colours={ct} legacy colours={cl} graded colours={cg} \
             off-palette={off_palette} off-nearest={off_nearest} hash={} graded={}",
            &tex_twin[0][..16],
            &graded_twin[0][..16]
        );
        if ct >= cl {
            println!("tick {tick}: FAIL banded colours {ct} !< legacy {cl}");
            failures += 1;
        }
        if off_palette > 0 || off_nearest > 0 {
            println!("tick {tick}: FAIL grade mapping inexact");
            failures += 1;
        }
        if tick == 11 {
            for (name, rgba) in [("tex-tick11", &tex_rgba), ("graded-tick11", &graded_rgba)] {
                let img = Image {
                    width: 480,
                    height: 360,
                    rgba: rgba.clone(),
                };
                write_png(
                    &std::path::PathBuf::from(format!("{out_dir}/{name}.png")),
                    &img,
                )
                .expect("png writes");
            }
        }
    }
    if failures == 0 {
        println!("TOONTEX RENDER GATE: PASS");
        0
    } else {
        println!("TOONTEX RENDER GATE: FAIL ({failures} failures)");
        1
    }
}

// ---------- outline gate (P4) ----------

/// Render a 12-tick moving sequence with inverted-hull
/// outlines authored on the room pieces and both actors
/// (the player through the character hull pass, the
/// bind-pose actor and the pieces through the set hull
/// pass), twin-rendering every outlined frame, and the
/// same world states with the same bindings at width
/// zero (the layer off, shading identical).
/// Outline statistics are computed from the frame bytes:
/// the per-pixel difference mask between the outlined
/// and off frames is the outline's own footprint, so the
/// gate checks its coverage (line-pixel fraction), its
/// width distribution (per-row run lengths of mask
/// pixels), and that mask pixels darken (ink, never a
/// brightening artefact). Fixture-class gate: box-room
/// geometry and a box-figure actor, evidencing the
/// passes' mechanics and determinism, not artwork.
fn render_outline_gate(out_dir: &str) -> i32 {
    use torogao_game3d::render::render_world;
    use torogao_render3d::backend::RenderBackend;
    use torogao_render3d::backend::vulkan::VulkanBackend;
    use torogao_render3d::compare::{Image, sha256_hex, write_png};

    let fx_on = build_fixture_with(scene_doc_outline());
    let fx_off = build_fixture_with(scene_doc_outline_off());
    let mut models = BTreeMap::new();
    models.insert("hero.glb".to_string(), fx_on.model);
    let mut backend = match VulkanBackend::new() {
        Ok(b) => b,
        Err(e) => {
            println!("OUTLINE RENDER GATE: backend unavailable: {e}");
            return 1;
        }
    };
    println!("backend: {}", backend.describe());
    std::fs::create_dir_all(out_dir).expect("out dir");

    let mut world_on =
        World::load(&fx_on.scene, &fx_on.docs, &fx_on.skeletons).expect("outline world loads");
    let mut world_off =
        World::load(&fx_off.scene, &fx_off.docs, &fx_off.skeletons).expect("off world loads");
    let input = Input {
        move_: [1.0, 0.0],
        ..Default::default()
    };
    let total_px = (480 * 360) as f64;
    let mut failures = 0usize;
    for tick in 0..12 {
        world_on.step(&input).expect("outline step runs");
        world_off.step(&input).expect("off step runs");
        let mut twin: Vec<String> = Vec::new();
        let mut on_rgba: Vec<u8> = Vec::new();
        for _ in 0..2 {
            let frame =
                render_world(&world_on, &models, &mut backend, 480, 360).expect("outline render");
            twin.push(sha256_hex(&frame.rgba));
            on_rgba = frame.rgba;
        }
        if twin[0] != twin[1] {
            println!("tick {tick}: FAIL twin render hashes differ");
            failures += 1;
        }
        let off = render_world(&world_off, &models, &mut backend, 480, 360).expect("off render");
        // The outline footprint: pixels the layer changed.
        // Width is judged on run MEDIANS in both axes: a
        // silhouette line is thin in at least one axis (a
        // floor edge legitimately runs the frame's full
        // width), while a filled blob is thick in both.
        let mut mask_px = 0usize;
        let mut darkened = 0usize;
        let mut runs: Vec<usize> = Vec::new();
        let mut vruns: Vec<usize> = Vec::new();
        let mut longest_row = 0usize;
        for y in 0..360usize {
            let mut run = 0usize;
            for x in 0..480usize {
                let i = (y * 480 + x) * 4;
                let differs = on_rgba[i..i + 3] != off.rgba[i..i + 3];
                if differs {
                    mask_px += 1;
                    let on_sum: u32 = on_rgba[i..i + 3].iter().map(|v| u32::from(*v)).sum();
                    let off_sum: u32 = off.rgba[i..i + 3].iter().map(|v| u32::from(*v)).sum();
                    if on_sum < off_sum {
                        darkened += 1;
                    }
                    run += 1;
                } else if run > 0 {
                    runs.push(run);
                    run = 0;
                }
            }
            if run > 0 {
                if run == 480 {
                    longest_row = y;
                }
                runs.push(run);
            }
        }
        for x in 0..480usize {
            let mut run = 0usize;
            for y in 0..360usize {
                let i = (y * 480 + x) * 4;
                if on_rgba[i..i + 3] != off.rgba[i..i + 3] {
                    run += 1;
                } else if run > 0 {
                    vruns.push(run);
                    run = 0;
                }
            }
            if run > 0 {
                vruns.push(run);
            }
        }
        runs.sort_unstable();
        vruns.sort_unstable();
        let med = |v: &Vec<usize>| if v.is_empty() { 0 } else { v[v.len() / 2] };
        let run_med = med(&runs);
        let vrun_med = med(&vruns);
        let run_max = runs.last().copied().unwrap_or(0);
        let coverage = mask_px as f64 / total_px;
        let dark_frac = if mask_px == 0 {
            0.0
        } else {
            darkened as f64 / mask_px as f64
        };
        println!(
            "tick {tick}: outline px={mask_px} coverage={coverage:.4} darkened={dark_frac:.3} \
             runs med={run_med} vruns med={vrun_med} run max={run_max} (row {longest_row}) hash={}",
            &twin[0][..16]
        );
        if mask_px == 0 {
            println!("tick {tick}: FAIL no outline pixels against the layer-off frame");
            failures += 1;
        }
        if dark_frac < 0.99 {
            println!("tick {tick}: FAIL only {dark_frac:.3} of outline pixels darken");
            failures += 1;
        }
        if run_med > 4 && vrun_med > 4 {
            println!(
                "tick {tick}: FAIL outline footprint is blob-thick in both axes \
                 (run med {run_med}, vrun med {vrun_med})"
            );
            failures += 1;
        }
        if tick == 11 {
            let img = Image {
                width: 480,
                height: 360,
                rgba: on_rgba.clone(),
            };
            write_png(
                &std::path::PathBuf::from(format!("{out_dir}/outline-tick11.png")),
                &img,
            )
            .expect("png writes");
        }
    }
    if failures == 0 {
        println!("OUTLINE RENDER GATE: PASS");
        0
    } else {
        println!("OUTLINE RENDER GATE: FAIL ({failures} failures)");
        1
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--render-outline") {
        let out = args
            .windows(2)
            .find(|w| w[0] == "--out")
            .map(|w| w[1].clone())
            .unwrap_or_else(|| "game3d-outline-evidence".to_string());
        ExitCode::from(render_outline_gate(&out) as u8)
    } else if args.iter().any(|a| a == "--render-toontex") {
        let out = args
            .windows(2)
            .find(|w| w[0] == "--out")
            .map(|w| w[1].clone())
            .unwrap_or_else(|| "game3d-toontex-evidence".to_string());
        ExitCode::from(render_tex_gate(&out) as u8)
    } else if args.iter().any(|a| a == "--render-toon") {
        let out = args
            .windows(2)
            .find(|w| w[0] == "--out")
            .map(|w| w[1].clone())
            .unwrap_or_else(|| "game3d-toon-evidence".to_string());
        ExitCode::from(render_toon_gate(&out) as u8)
    } else if args.iter().any(|a| a == "--render") {
        let out = args
            .windows(2)
            .find(|w| w[0] == "--out")
            .map(|w| w[1].clone())
            .unwrap_or_else(|| "game3d-evidence".to_string());
        ExitCode::from(render_gate(&out) as u8)
    } else {
        ExitCode::from(headless_gate() as u8)
    }
}
