//! G-9 two-body contact battery: half validation, half
//! adversarial (Tiger Style). Synthetic mini-rigs are built
//! in-code as GLBs; the shipped TS-1 fixture documents are
//! validated from `tests/golden/motion-contact-9/`.
//!
//! The scene-scale gates (TS-1…TS-4 against the cured rigs)
//! run through the `motion-contact-check` bin; their numbers
//! live in the lane record, not in this battery.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use torogao_format::motion_contact as mc;

// ---------------------------------------------------------------------
// Synthetic GLB construction.
// ---------------------------------------------------------------------

struct GlbBuilder {
    json_chunks: Vec<u8>,
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl GlbBuilder {
    fn new() -> GlbBuilder {
        GlbBuilder {
            json_chunks: Vec::new(),
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn add_accessor(&mut self, data: &[u8], component: u64, ty: &str, count: usize) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(data);
        let view = self.views.len();
        self.views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": data.len(),
        }));
        let acc = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": view, "componentType": component, "type": ty, "count": count,
        }));
        acc
    }

    fn f32s(&mut self, vals: &[f32], ty: &str, ncomp: usize) -> usize {
        let mut bytes = Vec::new();
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.add_accessor(&bytes, 5126, ty, vals.len() / ncomp)
    }

    fn u16s(&mut self, vals: &[u16], ty: &str, ncomp: usize) -> usize {
        let mut bytes = Vec::new();
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.add_accessor(&bytes, 5123, ty, vals.len() / ncomp)
    }

    fn u32s(&mut self, vals: &[u32]) -> usize {
        let mut bytes = Vec::new();
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.add_accessor(&bytes, 5125, "SCALAR", vals.len())
    }

    fn finish(self, doc: Value) -> Vec<u8> {
        let mut doc = doc;
        doc["bufferViews"] = json!(self.views);
        doc["accessors"] = json!(self.accessors);
        doc["buffers"] = json!([{ "byteLength": self.bin.len() }]);
        let mut json_bytes = serde_json::to_vec(&doc).unwrap();
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let mut bin = self.bin;
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }
}

/// Builds a mini rig: a Hips root with a Spine→Head chain
/// and one arm chain, plus a body "shell" made of `verts`
/// (position, dominant joint index into the joint list).
/// Joints: 0 Hips, 1 Spine, 2 Spine2, 3 Neck, 4 Head,
/// 5 LeftArm, 6 LeftForeArm, 7 LeftHand, 8 LeftUpLeg.
fn mini_rig(verts: &[([f32; 3], u16)]) -> Vec<u8> {
    let mut b = GlbBuilder::new();
    let mut pos: Vec<f32> = Vec::new();
    let mut joi: Vec<u16> = Vec::new();
    let mut wei: Vec<f32> = Vec::new();
    for (p, j) in verts {
        pos.extend_from_slice(p);
        joi.extend_from_slice(&[*j, 0, 0, 0]);
        wei.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
    }
    let pos_acc = b.f32s(&pos, "VEC3", 3);
    let joi_acc = b.u16s(&joi, "VEC4", 4);
    let wei_acc = b.f32s(&wei, "VEC4", 4);
    let idx: Vec<u32> = (0..verts.len() as u32).collect();
    let idx_acc = b.u32s(&idx);
    // IBMs: identity for 9 joints.
    let mut ibm: Vec<f32> = Vec::new();
    for _ in 0..9 {
        ibm.extend_from_slice(&[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
    }
    let ibm_acc = b.f32s(&ibm, "MAT4", 16);
    let names = [
        "mixamorig:Hips",
        "mixamorig:Spine",
        "mixamorig:Spine2",
        "mixamorig:Neck",
        "mixamorig:Head",
        "mixamorig:LeftArm",
        "mixamorig:LeftForeArm",
        "mixamorig:LeftHand",
        "mixamorig:LeftUpLeg",
    ];
    // Node tree: 0 Hips (root) -> 1 Spine -> 2 Spine2 ->
    // {3 Neck -> 4 Head, 5 LeftArm -> 6 LeftForeArm ->
    // 7 LeftHand}; 0 -> 8 LeftUpLeg. Joint translations
    // place the arm chain along +X at height 1.
    let translations: [[f32; 3]; 9] = [
        [0.0, 0.9, 0.0],
        [0.0, 0.15, 0.0],
        [0.0, 0.15, 0.0],
        [0.0, 0.15, 0.0],
        [0.0, 0.12, 0.0],
        [0.15, 0.12, 0.0],
        [0.25, 0.0, 0.0],
        [0.25, 0.0, 0.0],
        [0.1, -0.05, 0.0],
    ];
    let children: [&[usize]; 9] = [&[1, 8], &[2], &[3, 5], &[4], &[], &[6], &[7], &[], &[]];
    let nodes: Vec<Value> = (0..9)
        .map(|i| {
            json!({
                "name": names[i],
                "translation": translations[i],
                "children": children[i],
            })
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": [{
            "name": "Body",
            "primitives": [{
                "attributes": {"POSITION": pos_acc, "JOINTS_0": joi_acc, "WEIGHTS_0": wei_acc},
                "indices": idx_acc,
            }],
        }],
        "skins": [{
            "joints": [0, 1, 2, 3, 4, 5, 6, 7, 8],
            "inverseBindMatrices": ibm_acc,
        }],
    });
    b.finish(doc)
}

fn rig_from(verts: &[([f32; 3], u16)]) -> mc::Rig {
    mc::Rig::load_glb(&mini_rig(verts)).expect("mini rig loads")
}

/// A clip document for the mini rig: one rotation channel
/// (Hips), a Hips translation, one parameter.
fn mini_clip(rig_pin: &str) -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": "mini",
        "rig": rig_pin,
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": 10},
        "channels": [
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "rotation"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
                {"frame": 10, "interp": "linear", "value": [0.0, 1.0, 0.0, 0.0]},
             ]},
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "translation"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": [0.0, 0.98, 0.0]},
                {"frame": 10, "interp": "linear", "value": [0.0, 0.98, 0.0]},
             ]},
            {"target": {"kind": "parameter", "name": "tense"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": 380.0},
                {"frame": 10, "interp": "linear", "value": 380.0},
             ]},
        ],
    })
}

fn anchors_doc(rig: &mc::Rig) -> Value {
    json!({
        "format": "torogao-motion-contact-anchors/0",
        "rig_name": "mini",
        "rig_doc_pin": "aa",
        "rig_glb_sha256": rig.file_sha256,
        "anchors": [
            {"name": "hand_palm.L", "kind": "centroid", "joints": ["mixamorig:LeftHand"]},
            {"name": "waist.L", "kind": "offset", "joints": ["mixamorig:Hips"],
             "offset_local_m": [0.1, 0.0, 0.0]},
            {"name": "head_face", "kind": "joint", "joints": ["mixamorig:Head"]},
            {"name": "ear.L", "kind": "offset", "joints": ["mixamorig:Head"],
             "offset_local_m": [-0.08, 0.0, 0.0], "provisional": true},
        ],
    })
}

fn contact_doc() -> Value {
    json!({
        "format": "torogao-motion-contact/0",
        "name": "mini/ts",
        "span": {"start": 0, "end": 10},
        "roles": {
            "front": {"rig": "mini", "clip": "mini/front", "clip_src_sha256": ""},
            "behind": {"rig": "mini", "clip": "mini/behind", "clip_src_sha256": ""},
        },
        "pairs": [
            {"id": "grip.L", "mode": "hold", "a": "behind:hand_palm.L", "b": "front:waist.L",
             "span": {"start": 0, "end": 10},
             "band_mm": {"touch_max_gap": 5, "authored_depth_max": 30}},
            {"id": "earlean", "mode": "approach", "a": "behind:head_face", "b": "front:ear.L",
             "span": {"start": 0, "end": 10},
             "band_mm": {"touch_max_gap": 5, "authored_depth_max": 30},
             "beats": [{"frame": 0, "target_distance_m": 0.30}, {"frame": 9, "target_distance_m": 0.10}]},
        ],
        "reaction_couplings": [],
    })
}

// ---------------------------------------------------------------------
// Validation.
// ---------------------------------------------------------------------

#[test]
fn rig_loads_and_rest_fk_places_the_arm_chain() {
    // One vertex per joint area; rest FK must place the
    // Hand joint at hips(0,0.9,0)+spine(.15)+spine2(.15)
    // +arm offset(.15,.12)+fore(.25)+hand(.25) in x.
    // Tolerance is 1e-6, not 1e-9: the builder writes the
    // node translations as f32 values into the GLB JSON,
    // so the document itself carries only f32 precision
    // (0.15 arrives as 0.15000000596046448). FK composes
    // in f64 exactly; the residual against the decimal
    // expectation is the fixture's own quantisation
    // (five-term chain bound ~4.4e-8; observed worst
    // 1.5e-8). 1e-6 sits ~20x above that bound and five
    // orders below the smallest chain translation
    // (0.12 m), so the composition stays discriminated.
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let glob = rig.globals_at(&BTreeMap::new());
    let hand = rig.node_index("mixamorig:LeftHand").unwrap();
    let p = glob[hand].translation_of();
    assert!((p[0] - 0.65).abs() < 1e-6, "hand x {p:?}");
    assert!((p[1] - 1.32).abs() < 1e-6, "hand y {p:?}");
}

#[test]
fn fk_convention_b_composes_rest_then_key() {
    // A key rotation of +90° about Z on the ForeArm must
    // swing the Hand from +X of the elbow toward +Y —
    // under convention (b) the key acts in the rest frame.
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let fore = rig.node_index("mixamorig:LeftForeArm").unwrap();
    let hand = rig.node_index("mixamorig:LeftHand").unwrap();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let mut ov = BTreeMap::new();
    ov.insert(fore, [0.0, 0.0, s, s]);
    let glob = rig.globals_at(&ov);
    let hp = glob[hand].translation_of();
    let fp = glob[fore].translation_of();
    // Hand offset from elbow was (0.25, 0, 0); rotated +90°
    // about Z it is (0, 0.25, 0).
    assert!((hp[0] - fp[0]).abs() < 1e-9, "dx {}", hp[0] - fp[0]);
    assert!((hp[1] - fp[1] - 0.25).abs() < 1e-9, "dy {}", hp[1] - fp[1]);
}

#[test]
fn sampler_slerps_and_clamps() {
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let clip = mc::ClipSampler::parse(&mini_clip("sha256:aa"), &rig).unwrap();
    // Frame 5 is halfway between identity and 180° about Y:
    // the slerp midpoint is 90° about Y.
    let ov = clip.base_overrides(5);
    let hips = rig.node_index("mixamorig:Hips").unwrap();
    let q = ov[&hips];
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert!((q[1].abs() - s).abs() < 1e-9 && q[3].abs() < 1e-9 || (q[1].abs() - s).abs() < 1e-9, "mid slerp {q:?}");
    // Clamp: frame before the first key == first key.
    let ov0 = clip.base_overrides(0);
    assert_eq!(ov0[&hips], [0.0, 0.0, 0.0, 1.0]);
    // Parameter channel reads through.
    assert_eq!(clip.parameter("tense", 3), Some(380.0));
    assert_eq!(clip.parameter("absent", 3), None);
}

#[test]
fn anchor_eval_joint_centroid_offset() {
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let set = mc::AnchorSet::parse(&anchors_doc(&rig), &rig).unwrap();
    let glob = rig.globals_at(&BTreeMap::new());
    let gq = rig.global_quats_at(&BTreeMap::new());
    // Tolerance 1e-6: the same f32-quantised fixture as
    // rig_loads_and_rest_fk_places_the_arm_chain (see its
    // note) — the head chain's observed deviation from
    // the decimal expectation is 8.6e-9, the waist's
    // 2.4e-8; anchor evaluation itself is exact.
    let head = set.eval(&rig, &glob, &gq, "head_face").unwrap();
    assert!((head[1] - 1.47).abs() < 1e-6, "head {head:?}");
    let waist = set.eval(&rig, &glob, &gq, "waist.L").unwrap();
    assert!((waist[0] - 0.1).abs() < 1e-6 && (waist[1] - 0.9).abs() < 1e-6);
    let palm = set.eval(&rig, &glob, &gq, "hand_palm.L").unwrap();
    assert!((palm[0] - 0.65).abs() < 1e-6);
}

#[test]
fn contact_set_beat_interpolation() {
    let set = mc::ContactSet::parse(&contact_doc()).unwrap();
    let pair = &set.pairs[1];
    assert_eq!(set.beat_target(pair, 0), Some(0.30));
    assert_eq!(set.beat_target(pair, 9), Some(0.10));
    let mid = set.beat_target(pair, 3).unwrap();
    assert!((mid - (0.30 - 0.20 * (3.0 / 9.0))).abs() < 1e-12);
    // Clamped beyond the table.
    assert_eq!(set.beat_target(pair, 99), Some(0.10));
}

#[test]
fn instrument_separated_bodies_are_clear() {
    // Two single-vertex bodies 0.5 m apart: clear, no inside.
    let front = rig_from(&[([0.0, 1.0, 0.0], 1)]);
    let behind = rig_from(&[([0.0, 1.0, 0.0], 1)]);
    let gf = front.globals_at(&BTreeMap::new());
    let mut gb = behind.globals_at(&BTreeMap::new());
    let shift = mc::Mat4::translation([0.0, 0.0, -0.5]);
    for g in gb.iter_mut() {
        *g = shift.mul(g);
    }
    let m = mc::frame_measure(&front, &behind, &gf, &gb);
    assert_eq!(m.class(), "clear");
    assert!(m.inside.is_empty());
    assert!((m.gap - 0.5).abs() < 1e-9);
}

#[test]
fn instrument_overlapping_vertex_is_unexplained() {
    // The behind vertex sits just inside the front vertex's
    // radial shadow: place the front vertex at (0,1.2,0)
    // dominated by Spine (joint at (0,1.05,0)); the behind
    // vertex at (0,1.19,0) is 10 mm from it, on the side
    // toward the joint -> radial sign negative -> inside,
    // unexplained (Spine is not an arm chain).
    let front = rig_from(&[([0.0, 1.2, 0.0], 1)]);
    let behind = rig_from(&[([0.0, 1.19, 0.0], 1)]);
    let gf = front.globals_at(&BTreeMap::new());
    let gb = behind.globals_at(&BTreeMap::new());
    let m = mc::frame_measure(&front, &behind, &gf, &gb);
    assert_eq!(m.inside.len(), 1, "inside {:?}", m.inside);
    assert_eq!(m.class(), "interpenetrating");
}

#[test]
fn instrument_arm_against_torso_is_authored() {
    // The instrument measures LBS-skinned positions, so
    // the raw positions are chosen to land the SKINNED
    // vertices where the configuration is defined:
    // skinning adds the dominant joint's global
    // translation (identity IBMs) — front (Hips at
    // (0,0.9,0)): raw (0,-0.1,0) -> skinned (0,0.8,0);
    // behind (LeftHand at (0.65,1.32,0)): raw
    // (-0.65,-0.51,0) -> skinned (0,0.81,0). The behind
    // vertex then sits 10 mm from the front vertex on
    // the joint side of its radial outward (front
    // outward is (0,-1,0), pointing away from Hips):
    // inside, arm chain x torso -> authored zone, not
    // unexplained.
    let front = rig_from(&[([0.0, -0.1, 0.0], 0)]);
    let behind = rig_from(&[([-0.65, -0.51, 0.0], 7)]);
    let gf = front.globals_at(&BTreeMap::new());
    let gb = behind.globals_at(&BTreeMap::new());
    let m = mc::frame_measure(&front, &behind, &gf, &gb);
    assert_eq!(m.inside.len(), 1, "inside {:?}", m.inside);
    assert!(mc::is_authored(&m.inside[0]), "should be authored: {:?}", m.inside[0]);
    assert_ne!(m.class(), "interpenetrating");
}

#[test]
fn fixture_documents_parse_and_validate() {
    // The shipped TS-1 fixture documents, validated against
    // a synthetic rig carrying exactly the joints they name.
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/motion-contact-9");
    let read = |name: &str| -> Value {
        let bytes = std::fs::read(format!("{dir}/{name}")).expect("golden fixture present");
        serde_json::from_slice(&bytes).unwrap()
    };
    let set_doc = read("contact-set-ts1.json");
    let set = mc::ContactSet::parse(&set_doc).unwrap();
    assert_eq!(set.pairs.len(), 3);
    // Collect the joint universe from both anchor documents.
    let mut names: Vec<String> = Vec::new();
    for f in ["anchors-solenne.json", "anchors-sable.json"] {
        let doc = read(f);
        for a in doc["anchors"].as_array().unwrap() {
            for j in a["joints"].as_array().unwrap() {
                let n = j.as_str().unwrap().to_string();
                if !names.contains(&n) {
                    names.push(n);
                }
            }
        }
    }
    // A rig whose nodes carry those names (geometry is
    // irrelevant to document validation).
    let verts: Vec<([f32; 3], u16)> = vec![([0.0, 0.0, 0.0], 0)];
    let _ = verts;
    let mut b = GlbBuilder::new();
    let pos_acc = b.f32s(&[0.0, 0.0, 0.0], "VEC3", 3);
    let joi_acc = b.u16s(&[0, 0, 0, 0], "VEC4", 4);
    let wei_acc = b.f32s(&[1.0, 0.0, 0.0, 0.0], "VEC4", 4);
    let idx_acc = b.u32s(&[0]);
    let nj = names.len();
    let mut ibm: Vec<f32> = Vec::new();
    for _ in 0..nj {
        ibm.extend_from_slice(&[
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
    }
    let ibm_acc = b.f32s(&ibm, "MAT4", 16);
    let nodes: Vec<Value> = names
        .iter()
        .map(|n| json!({"name": n, "translation": [0.0, 0.0, 0.0]}))
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
        "meshes": [{"name": "Body", "primitives": [{
            "attributes": {"POSITION": pos_acc, "JOINTS_0": joi_acc, "WEIGHTS_0": wei_acc},
            "indices": idx_acc}]}],
        "skins": [{"joints": (0..nj).collect::<Vec<_>>(), "inverseBindMatrices": ibm_acc}],
    });
    let glb = b.finish(doc);
    let rig = mc::Rig::load_glb(&glb).unwrap();
    // The fixture anchor docs pin their own GLB hashes,
    // which this synthetic rig does not carry: strip the
    // pin for the structural validation (the pin itself is
    // adversarially tested below).
    for f in ["anchors-solenne.json", "anchors-sable.json"] {
        let mut doc = read(f);
        doc["rig_glb_sha256"] = json!("");
        let set_a = mc::AnchorSet::parse(&doc, &rig).unwrap();
        assert_eq!(set_a.anchors.len(), 18, "{f}");
    }
}

// ---------------------------------------------------------------------
// Adversarial.
// ---------------------------------------------------------------------

#[test]
fn refuses_unknown_anchor_in_pair() {
    let mut doc = contact_doc();
    doc["pairs"][0]["b"] = json!("front:nope.L");
    let set = mc::ContactSet::parse(&doc).unwrap();
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let anchors = mc::AnchorSet::parse(&anchors_doc(&rig), &rig).unwrap();
    let mut sets = BTreeMap::new();
    sets.insert("front".to_string(), anchors.clone());
    sets.insert("behind".to_string(), anchors);
    let err = set.validate_against(&sets, &BTreeMap::new()).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-UNKNOWN-ANCHOR", "{err}");
}

#[test]
fn refuses_band_wider_than_probe_band() {
    let mut doc = contact_doc();
    doc["pairs"][0]["band_mm"]["authored_depth_max"] = json!(31);
    let err = mc::ContactSet::parse(&doc).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-BAND-TOO-WIDE", "{err}");
}

#[test]
fn refuses_float_frame() {
    let mut doc = contact_doc();
    doc["pairs"][0]["span"]["start"] = json!(0.5);
    let err = mc::ContactSet::parse(&doc).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-FLOAT-FRAME", "{err}");
}

#[test]
fn refuses_pair_span_outside_set_span() {
    let mut doc = contact_doc();
    doc["pairs"][0]["span"]["end"] = json!(11);
    let err = mc::ContactSet::parse(&doc).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-SPAN-OUTSIDE", "{err}");
}

#[test]
fn refuses_pair_span_beyond_clip_span() {
    let set = mc::ContactSet::parse(&contact_doc()).unwrap();
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let anchors = mc::AnchorSet::parse(&anchors_doc(&rig), &rig).unwrap();
    let mut sets = BTreeMap::new();
    sets.insert("front".to_string(), anchors.clone());
    sets.insert("behind".to_string(), anchors);
    let mut spans = BTreeMap::new();
    spans.insert("front".to_string(), (0, 5));
    spans.insert("behind".to_string(), (0, 5));
    let err = set.validate_against(&sets, &spans).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-SPAN-OUTSIDE", "{err}");
}

#[test]
fn refuses_hold_anchor_conflict_without_priority() {
    let mut doc = contact_doc();
    doc["pairs"].as_array_mut().unwrap().push(json!({
        "id": "grip.L2", "mode": "hold", "a": "behind:hand_palm.L", "b": "front:waist.L",
        "span": {"start": 2, "end": 8},
        "band_mm": {"touch_max_gap": 5, "authored_depth_max": 30},
    }));
    let err = mc::ContactSet::parse(&doc).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-ANCHOR-CONFLICT", "{err}");
    // With a declared priority the same set parses.
    doc["pairs"][2]["priority"] = json!(1);
    assert!(mc::ContactSet::parse(&doc).is_ok());
}

#[test]
fn refuses_rig_pin_mismatch() {
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let mut doc = anchors_doc(&rig);
    doc["rig_glb_sha256"] = json!("00".repeat(32));
    let err = mc::AnchorSet::parse(&doc, &rig).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-RIG-PIN", "{err}");
}

#[test]
fn refuses_unknown_joint_in_anchor() {
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let mut doc = anchors_doc(&rig);
    doc["anchors"][0]["joints"] = json!(["mixamorig:NoSuchJoint"]);
    let err = mc::AnchorSet::parse(&doc, &rig).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-UNKNOWN-JOINT", "{err}");
}

#[test]
fn refuses_bad_format_tokens() {
    let mut doc = contact_doc();
    doc["format"] = json!("torogao-motion-contact/9");
    assert_eq!(
        mc::ContactSet::parse(&doc).unwrap_err().code(),
        "TG-CONTACT-BAD-FORMAT"
    );
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let mut adoc = anchors_doc(&rig);
    adoc["format"] = json!("torogao-motion-contact-anchors/9");
    assert_eq!(
        mc::AnchorSet::parse(&adoc, &rig).unwrap_err().code(),
        "TG-CONTACT-BAD-FORMAT"
    );
}

#[test]
fn refuses_truncated_glb_without_panicking() {
    let bytes = mini_rig(&[([0.0, 0.0, 0.0], 0)]);
    assert!(mc::Rig::load_glb(&bytes[..10]).is_err());
    assert!(mc::Rig::load_glb(b"not a glb at all").is_err());
    assert!(mc::Rig::load_glb(&[]).is_err());
}

#[test]
fn refuses_duplicate_anchor_names() {
    let rig = rig_from(&[([0.0, 0.0, 0.0], 0)]);
    let mut doc = anchors_doc(&rig);
    let dup = doc["anchors"][0].clone();
    doc["anchors"].as_array_mut().unwrap().push(dup);
    let err = mc::AnchorSet::parse(&doc, &rig).unwrap_err();
    assert_eq!(err.code(), "TG-CONTACT-DUP-ANCHOR", "{err}");
}
