//! Gates for weighted skinning (estate `EXT_SECT` extension
//! `ai.qompass.torogao.skinning`; SPEC Lane A in
//! `~/workspace/weighted-mesh-puppet-20261129/SPEC.md`).
//!
//! Split per estate law: validation (FK / blend / IK against
//! hand-computed positions, determinism twin, no-skin
//! regression, census, import round-trip) and adversarial
//! (every import refusal case in SPEC A1 as a typed error).
//!
//! Tolerances: analytic expectations are exact in real
//! arithmetic; f32 matrix/inverse round-off puts the observed
//! error under 1e-2 on 100-unit bones, so gates assert 1e-2
//! unless the value is exact by construction (bind pose,
//! origin-pinned vertices), where 1e-3 is used.

use std::f32::consts::FRAC_PI_2;

use torogao_rig::math::{Vec2, Vec3};
use torogao_rig::model::{
    Binding, BindingKind, BindingValues, BoneWeight, Constraint, Drawable, IkConstraint, IkTarget,
    InterpolateMode, Mesh, Node, NodeKind, Param, Part, PartSkin, Puppet, SkinDecl,
    TransformOffset,
};
use torogao_rig::{Evaluator, load_inp};

// ----------------------------------------------------------------
// Fixture construction (in-code puppets)
// ----------------------------------------------------------------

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

fn joint(uuid: u32, name: &str, parent: Option<usize>, tx: f32, ty: f32) -> Node {
    let mut n = node(uuid, name, parent, NodeKind::Group);
    n.offset.translation = Vec3::new(tx, ty, 0.0);
    n
}

fn part_node(uuid: u32, name: &str, parent: Option<usize>, verts: Vec<Vec2>) -> Node {
    let uvs = vec![Vec2::ZERO; verts.len()];
    node(
        uuid,
        name,
        parent,
        NodeKind::Part(Part {
            mesh: Mesh {
                verts,
                uvs,
                indices: Vec::new(),
                origin: Vec2::ZERO,
            },
            drawable: Drawable::default(),
            texture_slots: [None, None, None],
        }),
    )
}

fn rotz_param(uuid: u32, name: &str, node: usize, end: f32) -> Param {
    Param {
        uuid,
        name: name.to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(1.0, 0.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0]],
        bindings: vec![Binding {
            node,
            kind: BindingKind::RotateZ,
            interpolate: InterpolateMode::Linear,
            values: BindingValues::Scalars(vec![vec![0.0], vec![end]]),
            is_set: Vec::new(),
        }],
    }
}

fn base_puppet(
    nodes: Vec<Node>,
    params: Vec<Param>,
    constraints: Vec<Constraint>,
    skin: Option<SkinDecl>,
) -> Puppet {
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params,
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints,
        softbody: None,
        skin,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

fn bw(bone: usize, weight: f32) -> BoneWeight {
    BoneWeight { bone, weight }
}

fn assert_close(actual: Vec2, expected: Vec2, tol: f32, what: &str) {
    let d = actual.distance(expected);
    assert!(
        d <= tol,
        "{what}: got {actual:?}, expected {expected:?} (distance {d} > {tol})"
    );
}

/// FK fixture: root(0); bone_root(1) at the origin, driven by
/// ParamBend (RotateZ 0..=90°); bone_tip(2), child of
/// bone_root at (100, 0); arm_mesh(3), a part under root with
/// verts (0, 0) bound fully to bone_root and (200, 0) bound
/// fully to bone_tip.
fn fk_fixture() -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "bone_root", Some(0), 0.0, 0.0),
        joint(3, "bone_tip", Some(1), 100.0, 0.0),
        part_node(
            4,
            "arm_mesh",
            Some(0),
            vec![Vec2::new(0.0, 0.0), Vec2::new(200.0, 0.0)],
        ),
    ];
    let params = vec![rotz_param(10, "ParamBend", 1, FRAC_PI_2)];
    let skin = SkinDecl {
        bones: vec![1, 2],
        parts: vec![PartSkin {
            part: 3,
            influences: vec![vec![bw(1, 1.0)], vec![bw(2, 1.0)]],
        }],
    };
    base_puppet(nodes, params, Vec::new(), Some(skin))
}

/// Blend fixture: root(0); bone_a(1) and bone_b(2) both at the
/// origin under root; mesh(3) with one vertex at (100, 0)
/// weighted 50/50 across the two bones. ParamBend rotates
/// bone_b only.
fn blend_fixture() -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "bone_a", Some(0), 0.0, 0.0),
        joint(3, "bone_b", Some(0), 0.0, 0.0),
        part_node(4, "mesh", Some(0), vec![Vec2::new(100.0, 0.0)]),
    ];
    let params = vec![rotz_param(10, "ParamBend", 2, FRAC_PI_2)];
    let skin = SkinDecl {
        bones: vec![1, 2],
        parts: vec![PartSkin {
            part: 3,
            influences: vec![vec![bw(1, 0.5), bw(2, 0.5)]],
        }],
    };
    base_puppet(nodes, params, Vec::new(), Some(skin))
}

// ----------------------------------------------------------------
// Validation
// ----------------------------------------------------------------

#[test]
fn fk_rotating_root_bone_moves_tip_vertex_analytically() {
    let mut ev = Evaluator::new(fk_fixture());
    // Bind pose: skin matrices are identity, verts as authored.
    let rest = ev.world_vertices(3);
    assert_close(rest[0], Vec2::new(0.0, 0.0), 1e-3, "bind v0");
    assert_close(rest[1], Vec2::new(200.0, 0.0), 1e-3, "bind v1");
    // Rotate bone_root by 90°: the tip vertex, bound to
    // bone_tip (bind origin (100, 0)), maps by
    // Rz90 · T(100,0) · T(-100,0) — hand-computed (0, 200).
    ev.begin_frame();
    ev.set_param_index(0, Vec2::new(1.0, 0.0));
    ev.end_frame(0.0);
    let posed = ev.world_vertices(3);
    assert_close(posed[0], Vec2::new(0.0, 0.0), 1e-3, "posed v0 (origin)");
    assert_close(posed[1], Vec2::new(0.0, 200.0), 1e-2, "posed v1 (tip)");
}

#[test]
fn blend_fifty_fifty_vertex_matches_hand_computed_value() {
    let mut ev = Evaluator::new(blend_fixture());
    ev.begin_frame();
    ev.set_param_index(0, Vec2::new(1.0, 0.0));
    ev.end_frame(0.0);
    // 0.5 · (100, 0) [bone_a unmoved] + 0.5 · Rz90(100, 0)
    // [bone_b rotated] = (50, 50).
    let verts = ev.world_vertices(3);
    assert_close(verts[0], Vec2::new(50.0, 50.0), 1e-3, "50/50 blend");
}

#[test]
fn ik_constraint_drives_skinned_end_effector_to_target() {
    // Arm chain (the constraints fixtures' shape): upper(1) at
    // the origin, fore(2) at (100, 0), hand(3) at (100, 0);
    // mesh(4) vertex at (200, 0) bound fully to hand. The IK
    // target is the vec2 param; pole +y.
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        joint(2, "upper", Some(0), 0.0, 0.0),
        joint(3, "fore", Some(1), 100.0, 0.0),
        joint(4, "hand", Some(2), 100.0, 0.0),
        part_node(5, "mesh", Some(0), vec![Vec2::new(200.0, 0.0)]),
    ];
    let target = Param {
        uuid: 10,
        name: "ParamTarget".to_owned(),
        is_vec2: true,
        min: Vec2::new(-1000.0, -1000.0),
        max: Vec2::new(1000.0, 1000.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0, 1.0]],
        bindings: Vec::new(),
    };
    let constraints = vec![Constraint::Ik(IkConstraint {
        name: "arm".to_owned(),
        root: 1,
        mid: 2,
        end: 3,
        target: IkTarget::Param(0),
        pole: Vec2::new(0.0, 1.0),
    })];
    let skin = SkinDecl {
        bones: vec![3],
        parts: vec![PartSkin {
            part: 4,
            influences: vec![vec![bw(3, 1.0)]],
        }],
    };
    let mut ev = Evaluator::new(base_puppet(nodes, vec![target], constraints, Some(skin)));
    ev.begin_frame();
    ev.set_param_index(0, Vec2::new(100.0, 100.0));
    ev.end_frame(0.0);
    // The hand origin reaches the target; the mid joint bends
    // to the pole side (hand-computed mid (0, 100) for two
    // 100-unit bones reaching (100, 100) with pole +y).
    assert_close(
        ev.absolute_matrix(3).translation2(),
        Vec2::new(100.0, 100.0),
        1e-2,
        "hand origin at target",
    );
    assert_close(
        ev.absolute_matrix(2).translation2(),
        Vec2::new(0.0, 100.0),
        1e-2,
        "mid joint on the pole side",
    );
    // The skinned tip vertex rides the hand bone to the target.
    let verts = ev.world_vertices(4);
    assert_close(
        verts[0],
        Vec2::new(100.0, 100.0),
        1e-2,
        "skinned tip at target",
    );
}

#[test]
fn determinism_twin_bit_identical_and_control_differs() {
    let run = |bend: f32| -> Vec<u32> {
        let mut ev = Evaluator::new(fk_fixture());
        let mut bits = Vec::new();
        for step in 0..4 {
            ev.begin_frame();
            ev.set_param_index(0, Vec2::new(bend * step as f32 / 3.0, 0.0));
            ev.end_frame(0.0);
            for v in ev.world_vertices(3) {
                bits.push(v.x.to_bits());
                bits.push(v.y.to_bits());
            }
        }
        bits
    };
    let a = run(1.0);
    let b = run(1.0);
    assert_eq!(a, b, "two fresh evaluators must be bit-identical");
    // Positive control: a different param script must produce
    // different bits, or the comparison above proves nothing.
    let control = run(0.5);
    assert_ne!(a, control, "control: different input, different bits");
}

#[test]
fn no_skin_regression_world_vertices_unchanged() {
    // The pre-skinning path, pinned exactly: a part under a
    // group translated (10, 20); world verts are the authored
    // verts plus the translation, bit-exact (pure translation
    // arithmetic), and the FNV-1a digest over the f32 bits is
    // the recorded value.
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1];
    let mut holder = joint(2, "holder", Some(0), 10.0, 20.0);
    holder.children = vec![2];
    let nodes = vec![
        root,
        holder,
        part_node(
            3,
            "quad",
            Some(1),
            vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(10.0, 0.0),
                Vec2::new(10.0, 10.0),
                Vec2::new(0.0, 10.0),
            ],
        ),
    ];
    let model = base_puppet(nodes, Vec::new(), Vec::new(), None);
    assert!(model.skin.is_none());
    let ev = Evaluator::new(model);
    let verts = ev.world_vertices(2);
    assert_eq!(
        verts,
        vec![
            Vec2::new(10.0, 20.0),
            Vec2::new(20.0, 20.0),
            Vec2::new(20.0, 30.0),
            Vec2::new(10.0, 30.0),
        ]
    );
    let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
    for v in &verts {
        for component in [v.x.to_bits(), v.y.to_bits()] {
            for byte in component.to_le_bytes() {
                digest ^= u64::from(byte);
                digest = digest.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    assert_eq!(digest, NO_SKIN_DIGEST, "no-skin digest drifted");
}

/// Recorded FNV-1a digest of the no-skin fixture's world
/// vertices (see `no_skin_regression_world_vertices_unchanged`).
const NO_SKIN_DIGEST: u64 = 1362141195417591813;

#[test]
fn census_counts_skinning() {
    let census = fk_fixture().census();
    assert_eq!(census.bones, 2);
    assert_eq!(census.skinned_parts, 1);
    assert_eq!(census.skinned_vertices, 2);
    assert_eq!(census.part_set_collections, 0);
    assert_eq!(census.part_sets, 0);
}

// ----------------------------------------------------------------
// INP byte fixtures (load-level gates)
// ----------------------------------------------------------------

fn be32(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

/// Minimal INP container: root with children bone_a (group),
/// bone_b (group at (100, 0)), mesh1 (part, 2 verts) and
/// mesh2 (part, 2 verts) whose child is bone_inner (group).
/// No params.
fn inp_bytes(extensions: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let payload = concat!(
        "{\"nodes\":{\"uuid\":1,\"name\":\"root\",\"type\":\"Node\",\"children\":[",
        "{\"uuid\":2,\"name\":\"bone_a\",\"type\":\"Node\"},",
        "{\"uuid\":3,\"name\":\"bone_b\",\"type\":\"Node\",",
        "\"transform\":{\"trans\":[100,0,0],\"rot\":[0,0,0],\"scale\":[1,1]}},",
        "{\"uuid\":4,\"name\":\"mesh1\",\"type\":\"Part\",",
        "\"mesh\":{\"verts\":[0,0,10,0],\"uvs\":[0,0,1,0],\"indices\":[0,1,0]},\"textures\":[]},",
        "{\"uuid\":5,\"name\":\"mesh2\",\"type\":\"Part\",",
        "\"mesh\":{\"verts\":[0,0,10,0],\"uvs\":[0,0,1,0],\"indices\":[0,1,0]},\"textures\":[],",
        "\"children\":[{\"uuid\":6,\"name\":\"bone_inner\",\"type\":\"Node\"}]}]},",
        "\"param\":[]}"
    );
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&be32(payload.len()));
    out.extend_from_slice(payload.as_bytes());
    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&be32(0));
    if !extensions.is_empty() {
        out.extend_from_slice(b"EXT_SECT");
        out.extend_from_slice(&be32(extensions.len()));
        for (name, payload) in extensions {
            out.extend_from_slice(&be32(name.len()));
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&be32(payload.len()));
            out.extend_from_slice(payload);
        }
    }
    out
}

const SKINNING: &str = "ai.qompass.torogao.skinning";

fn skin_payload(bones_json: &str, parts_json: &str) -> Vec<u8> {
    format!("{{\"version\":1,\"bones\":[{bones_json}],\"parts\":[{parts_json}]}}").into_bytes()
}

fn load_err(payload: Vec<u8>) -> torogao_rig::RigError {
    let bytes = inp_bytes(&[(SKINNING, payload)]);
    load_inp(&bytes).expect_err("load must refuse")
}

const VALID_PART: &str =
    "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",1.0]],[[\"bone_a\",0.5],[\"bone_b\",0.5]]]}";

#[test]
fn load_resolves_skinning_to_arena_indices() {
    let payload = skin_payload("\"bone_a\",\"bone_b\"", VALID_PART);
    let bytes = inp_bytes(&[(SKINNING, payload)]);
    let model = load_inp(&bytes).expect("valid skinning section loads");
    let skin = model.skin.as_ref().expect("skin declaration present");
    assert_eq!(skin.bones, vec![1, 2]);
    assert_eq!(skin.parts.len(), 1);
    assert_eq!(skin.parts[0].part, 3);
    assert_eq!(skin.parts[0].influences[0], vec![bw(1, 1.0)]);
    assert_eq!(skin.parts[0].influences[1], vec![bw(1, 0.5), bw(2, 0.5)]);
    let census = model.census();
    assert_eq!(
        (census.bones, census.skinned_parts, census.skinned_vertices),
        (2, 1, 2)
    );
    // And it evaluates at bind: verts as authored.
    let ev = Evaluator::new(model);
    assert_eq!(
        ev.world_vertices(3),
        vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)]
    );
}

// ----------------------------------------------------------------
// Adversarial: one typed refusal per SPEC A1 case
// ----------------------------------------------------------------

#[test]
fn refusal_duplicate_section() {
    let payload = skin_payload("\"bone_a\"", VALID_PART);
    let bytes = inp_bytes(&[(SKINNING, payload.clone()), (SKINNING, payload)]);
    let err = load_inp(&bytes).expect_err("duplicate section must refuse");
    assert_eq!(err.code, "TRG-EXT-001");
}

#[test]
fn refusal_unknown_bone_name() {
    let payload = skin_payload("\"bone_nope\"", VALID_PART);
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn refusal_unknown_part_name() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh_nope\",\"weights\":[[[\"bone_a\",1.0]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn refusal_unknown_influence_bone_name() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_nope\",1.0]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn refusal_part_named_twice() {
    // A single-bone part payload, so the duplicate-name check
    // is the first refusal the payload can trip.
    const PART_A: &str = "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",1.0]],[[\"bone_a\",1.0]]]}";
    let payload = skin_payload("\"bone_a\"", &format!("{PART_A},{PART_A}"));
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn refusal_vertex_count_mismatch() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn refusal_empty_influence_list() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn refusal_more_than_four_influences() {
    let five =
        "[[\"bone_a\",0.2],[\"bone_a\",0.2],[\"bone_a\",0.2],[\"bone_a\",0.2],[\"bone_a\",0.2]]";
    let payload = skin_payload(
        "\"bone_a\"",
        &format!("{{\"part\":\"mesh1\",\"weights\":[{five},[[\"bone_a\",1.0]]]}}"),
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn refusal_weight_outside_unit_range() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",1.5]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
    let negative = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",-0.5]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(negative).code, "TRG-EXT-001");
}

#[test]
fn refusal_weight_sum_off_one() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_a\",0.5]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-001");
}

#[test]
fn refusal_bone_is_skinned_parts_own_node() {
    let payload = skin_payload("\"mesh1\"", VALID_PART);
    assert_eq!(load_err(payload).code, "TRG-EXT-003");
}

#[test]
fn refusal_bone_descendant_of_skinned_part() {
    // bone_inner is a child of mesh2, and mesh2 is the
    // skinned part here: the bone lives inside the skinned
    // part's own subtree.
    let payload = skin_payload(
        "\"bone_inner\"",
        "{\"part\":\"mesh2\",\"weights\":[[[\"bone_inner\",1.0]],[[\"bone_inner\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-003");
}

#[test]
fn refusal_influence_bone_not_declared() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"mesh1\",\"weights\":[[[\"bone_b\",1.0]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-003");
}

#[test]
fn refusal_skinned_target_not_a_part() {
    let payload = skin_payload(
        "\"bone_a\"",
        "{\"part\":\"bone_b\",\"weights\":[[[\"bone_a\",1.0]],[[\"bone_a\",1.0]]]}",
    );
    assert_eq!(load_err(payload).code, "TRG-EXT-003");
}
