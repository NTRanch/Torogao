//! Stage-1 renderer gates: node-tree decode of a synthetic specimen
//! built byte-by-byte from the grammar, refusal-by-name cases, and
//! the twin-run frame-hash gate (two renders of the same bytes must
//! produce identical frame-hash sequences).
#![forbid(unsafe_code)]

use efk_player::nodes::{GenLocation, NodeKind, Scaling, Translation, decode_body, decode_file};
use efk_player::render::render_effect;

struct W {
    buf: Vec<u8>,
}

impl W {
    fn new() -> W {
        W { buf: Vec::new() }
    }
    fn tag(&mut self, t: &[u8; 4]) {
        self.buf.extend_from_slice(t);
    }
    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
}

/// The synthetic BIN_ body: SKFE 1610, one sprite emitter under the
/// root (life 30..=60, interval 10, cap 4, PVA translation with
/// velocity (0.05, 0, 0), fixed scaling (2, 2, 2), point location at
/// the origin, fixed red tint, 4x4-unit quad corners, additive
/// blending).
fn synthetic_bin() -> Vec<u8> {
    let mut w = W::new();
    w.tag(b"SKFE");
    w.i32(1610);
    for _ in 0..6 {
        w.i32(0); // resource lists: color, normal, distortion, sound, model, material
    }
    w.i32(0); // curves list
    w.i32(0); // procedural models
    w.i32(0); // dynamic inputs
    w.i32(0); // dynamic equations
    w.i32(0); // rendering nodes count
    w.i32(0); // rendering nodes threshold
    w.f32(1.0); // magnification
    w.i32(42); // default random seed
    w.i32(0); // culling shape: none
    // root node
    w.i32(-1);
    w.i32(1); // one child
    // sprite node
    w.i32(2);
    w.i32(1); // rendered
    w.i32(0); // rendering priority
    // CommonValues, 80-byte >= 14 layout
    w.i32(80);
    w.i32(-1); // RefEqMaxGeneration
    w.i32(-1);
    w.i32(-1); // RefEqLife
    w.i32(-1);
    w.i32(-1); // RefEqGenerationTime
    w.i32(-1);
    w.i32(-1); // RefEqGenerationTimeOffset
    w.i32(4); // MaxGeneration
    w.i32(0); // TranslationBind
    w.i32(0); // RotationBind
    w.i32(0); // ScalingBind
    w.i32(1); // RemoveWhenLifeIsExtinct
    w.i32(0);
    w.i32(0);
    w.i32(60);
    w.i32(30); // life {max, min}
    w.f32(10.0);
    w.f32(10.0); // generation interval {max, min}
    w.f32(0.0);
    w.f32(0.0); // generation offset {max, min}
    // translation: PVA, location at origin, velocity (0.05, 0, 0)
    w.i32(1);
    w.i32(96);
    for _ in 0..6 {
        w.i32(-1); // RefEq x3, each {Max, Min}
    }
    for _ in 0..6 {
        w.f32(0.0); // location {max, min} at origin
    }
    w.f32(0.05);
    w.f32(0.0);
    w.f32(0.0); // velocity max
    w.f32(0.05);
    w.f32(0.0);
    w.f32(0.0); // velocity min
    for _ in 0..6 {
        w.f32(0.0); // acceleration {max, min} zero
    }
    // force fields: none
    w.i32(0);
    // rotation: Fixed (0, 0, 0)
    w.i32(0);
    w.i32(16);
    w.i32(-1);
    w.f32(0.0);
    w.f32(0.0);
    w.f32(0.0);
    // scaling: Fixed (2, 2, 2)
    w.i32(0);
    w.i32(16);
    w.i32(-1);
    w.f32(2.0);
    w.f32(2.0);
    w.f32(2.0);
    // generation location: point at origin
    w.i32(0); // effects rotation
    w.i32(0); // type: point
    for _ in 0..6 {
        w.f32(0.0); // random_vector3d {max, min} at origin
    }
    // depth values (32 bytes at version >= 15)
    w.f32(0.0);
    w.i32(0);
    w.i32(0);
    w.f32(0.0);
    w.f32(0.0);
    w.i32(0);
    w.i32(0);
    w.f32(0.0);
    // renderer common
    w.i32(0); // material: Default
    w.f32(1.0); // emissive scaling (>= 1600)
    w.i32(-1); // texture color
    w.i32(-1); // texture normal
    for _ in 0..5 {
        w.i32(-1); // alpha, uv distortion, blend, blend alpha, blend uv distortion
    }
    w.i32(1); // alpha blend: Add
    w.i32(0);
    w.i32(0); // filter/wrap 0
    w.i32(0);
    w.i32(0); // filter/wrap 1
    for _ in 0..5 {
        w.i32(0);
        w.i32(0); // filter/wrap 2..6
    }
    w.i32(1); // ztest
    w.i32(0); // zwrite
    w.i32(0); // fade in: off
    w.i32(0); // fade out: none
    w.i32(0); // UV 0: default
    w.i32(0); // UV 1
    w.i32(0); // UV 2
    w.f32(0.0); // uv distortion intensity
    w.i32(0); // UV 3
    w.i32(0); // texture blend type
    w.i32(0); // UV 4
    w.i32(0); // UV 5
    w.f32(0.0); // blend uv distortion intensity
    w.i32(0); // color bind type
    w.f32(0.0); // distortion intensity
    w.i32(0); // custom data 1: none
    w.i32(0); // custom data 2: none
    // alpha cutoff: disabled
    w.i32(0);
    // falloff: disabled
    w.i32(0);
    // soft particle distances
    w.f32(0.0);
    w.f32(0.0);
    w.f32(0.0);
    // renderer parameter: sprite
    w.i32(2); // type word repeats the node type
    w.i32(0); // rendering order
    w.i32(0); // billboard
    w.i32(0); // all color: fixed
    w.bytes(&[255, 0, 0, 255]); // red, opaque
    w.i32(0); // sprite color: default
    w.i32(0); // sprite position: default (corners follow at version >= 8)
    for (x, y) in [(-2.0f32, -2.0f32), (2.0, -2.0), (-2.0, 2.0), (2.0, 2.0)] {
        w.f32(x);
        w.f32(y);
    }
    // sound: none
    w.i32(0);
    // children: none
    w.i32(0);
    w.buf
}

fn synthetic_efkefc() -> Vec<u8> {
    let bin = synthetic_bin();
    let mut info = W::new();
    info.i32(1610);
    for _ in 0..7 {
        info.i32(0); // six lists + curves
    }
    let mut w = W::new();
    w.tag(b"EFKE");
    w.i32(0); // container version
    w.tag(b"INFO");
    w.i32(info.buf.len() as i32);
    w.bytes(&info.buf);
    w.tag(b"EDIT");
    w.i32(0);
    w.tag(b"BIN_");
    w.i32(bin.len() as i32);
    w.bytes(&bin);
    w.buf
}

#[test]
fn synthetic_body_decodes_exactly() {
    let bin = synthetic_bin();
    let fx = decode_body(&bin).expect("synthetic body must decode");
    assert_eq!(fx.version, 1610);
    assert_eq!(fx.seed, 42);
    assert_eq!(fx.magnification, 1.0);
    assert_eq!(fx.root.kind, NodeKind::Root);
    assert_eq!(fx.root.children.len(), 1);
    let sprite = &fx.root.children[0];
    assert_eq!(sprite.kind, NodeKind::Sprite);
    assert_eq!(sprite.max_generation, 4);
    assert_eq!((sprite.life.min, sprite.life.max), (30, 60));
    match sprite.translation {
        Translation::Pva { vel, .. } => {
            assert_eq!(vel.min, [0.05, 0.0, 0.0]);
            assert_eq!(vel.max, [0.05, 0.0, 0.0]);
        }
        other => panic!("expected PVA translation, got {other:?}"),
    }
    assert_eq!(sprite.scaling, Scaling::Fixed([2.0, 2.0, 2.0]));
    assert!(matches!(sprite.location, GenLocation::Point(_)));
    assert_eq!(sprite.tex_color, -1);
    assert_eq!(sprite.alpha_blend, 1);
    assert_eq!(
        sprite.sprite_corners,
        Some([[-2.0, -2.0], [2.0, -2.0], [-2.0, 2.0], [2.0, 2.0]])
    );
    assert_eq!(sprite.all_color.fixed_or_white(), [255, 0, 0, 255]);
}

#[test]
fn synthetic_file_decodes_through_container() {
    let bytes = synthetic_efkefc();
    let fx = decode_file(&bytes).expect("synthetic file must decode");
    assert_eq!(fx.root.subtree_nodes(), 2);
}

#[test]
fn twin_run_frame_hashes_are_identical() {
    let bytes = synthetic_efkefc();
    let fx = decode_file(&bytes).unwrap();
    let bin = synthetic_bin();
    let a = render_effect(&fx, &bin, 120);
    let b = render_effect(&fx, &bin, 120);
    assert_eq!(a.frame_hashes, b.frame_hashes);
    assert_eq!(a.chain_hash, b.chain_hash);
    assert_eq!(a.frame_hashes.len(), 120);
}

#[test]
fn render_spawns_and_caps_particles() {
    let bytes = synthetic_efkefc();
    let fx = decode_file(&bytes).unwrap();
    let bin = synthetic_bin();
    let out = render_effect(&fx, &bin, 120);
    assert!(out.total_spawned > 0, "emitter must spawn");
    assert!(
        out.max_particles > 0,
        "particles must be alive in some frame"
    );
    assert!(
        out.max_particles <= 4,
        "MaxGeneration caps live instances at 4, saw {}",
        out.max_particles
    );
    // The sequence must not be one repeated empty frame.
    let distinct: std::collections::HashSet<&String> = out.frame_hashes.iter().collect();
    assert!(distinct.len() > 1, "frames must change as particles move");
}

#[test]
fn empty_effect_renders_blank_frames() {
    // A root with no children: every frame is the opaque-black
    // background; two runs still agree.
    let mut w = W::new();
    w.tag(b"SKFE");
    w.i32(1610);
    for _ in 0..6 {
        w.i32(0);
    }
    w.i32(0);
    w.i32(0);
    w.i32(0);
    w.i32(0);
    w.i32(0);
    w.i32(0);
    w.f32(1.0);
    w.i32(-1);
    w.i32(0);
    w.i32(-1); // root
    w.i32(0); // no children
    let fx = decode_body(&w.buf).unwrap();
    let out = render_effect(&fx, &w.buf, 8);
    assert_eq!(out.total_spawned, 0);
    let distinct: std::collections::HashSet<&String> = out.frame_hashes.iter().collect();
    assert_eq!(distinct.len(), 1, "blank frames are all identical");
    // And the blank chain differs from the populated specimen's.
    let bytes = synthetic_efkefc();
    let fx2 = decode_file(&bytes).unwrap();
    let bin = synthetic_bin();
    let out2 = render_effect(&fx2, &bin, 8);
    assert_ne!(out.chain_hash, out2.chain_hash);
}

#[test]
fn refusals_name_the_cause() {
    let bin = synthetic_bin();
    // Truncated body.
    let err = decode_body(&bin[..40]).unwrap_err();
    assert!(err.contains("truncated"), "got: {err}");
    // Bad SKFE version (offset 4).
    let mut bad = bin.clone();
    bad[4..8].copy_from_slice(&9999i32.to_le_bytes());
    let err = decode_body(&bad).unwrap_err();
    assert!(err.contains("unsupported SKFE version 9999"), "got: {err}");
    // Unknown node type: the sprite type word sits after the root
    // type word and its child count (node tree starts at byte 68:
    // 8 header + 24 list counts + 4 curves + 4 pm + 4 dyn + 4 eq +
    // 8 rendering pair + 4 magnification + 4 seed + 4 culling).
    let mut bad = bin.clone();
    bad[68 + 8..68 + 12].copy_from_slice(&99i32.to_le_bytes());
    let err = decode_body(&bad).unwrap_err();
    assert!(err.contains("node type 99 unknown"), "got: {err}");
    // CommonValues size word corrupted (sprite node starts at 68;
    // +4 type +4 rendered +4 priority +4 root... locate by the 80).
    let mut bad = bin.clone();
    let cv_off = 68 + 8 + 4 + 4 + 4; // root(-1)+count, sprite type, rendered, priority
    bad[cv_off..cv_off + 4].copy_from_slice(&79i32.to_le_bytes());
    let err = decode_body(&bad).unwrap_err();
    assert!(err.contains("common values size 79"), "got: {err}");
}
