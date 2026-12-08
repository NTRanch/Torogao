//! Gates for part sets (estate `EXT_SECT` extension
//! `ai.qompass.torogao.part-sets`; SPEC Lane A A3 in
//! `~/workspace/weighted-mesh-puppet-20261129/SPEC.md`).
//!
//! Validation: one collection of two sets over three swap
//! groups (two claimed, one unclaimed) — stepping the
//! collection selector swaps the claimed groups' members
//! atomically, the unclaimed group follows its own selector,
//! the claimed groups ignore theirs, and exactly-one-visible
//! holds every frame (the empty member is the absent state).
//! Adversarial: every import refusal case in SPEC A3 as a
//! typed error, plus the combined import round-trip fixture
//! carrying both new sections (skinning + part-sets).

use torogao_rig::math::Vec2;
use torogao_rig::model::{
    Drawable, Mesh, Node, NodeKind, Param, Part, PartSet, PartSetCollection, Puppet, SwapGroup,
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

fn part_node(uuid: u32, name: &str, parent: Option<usize>) -> Node {
    node(
        uuid,
        name,
        parent,
        NodeKind::Part(Part {
            mesh: Mesh {
                verts: vec![Vec2::new(0.0, 0.0)],
                uvs: vec![Vec2::ZERO],
                indices: Vec::new(),
                origin: Vec2::ZERO,
            },
            drawable: Drawable::default(),
            texture_slots: [None, None, None],
        }),
    )
}

fn scalar_param(uuid: u32, name: &str, max: f32) -> Param {
    Param {
        uuid,
        name: name.to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(max, 0.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 1.0], vec![0.0]],
        bindings: Vec::new(),
    }
}

/// Face fixture: root(0); eyes group members eye_a(1),
/// eye_b(2), and the declared empty member at position 2;
/// mouth group members mouth_a(3), mouth_b(4); hair group
/// (unclaimed) members hair_a(5), hair_b(6). Params: ParamEyes
/// (0, the eyes group's own selector), ParamMouth (1), ParamHair
/// (2), ParamFaceSet (3, the collection selector, range [0, 1]
/// over two sets). Collection "face" claims eyes + mouth:
/// face01 = (eyes 0, mouth 1); face02 = (eyes 2 [empty],
/// mouth 0).
fn face_fixture() -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        part_node(2, "eye_a", Some(0)),
        part_node(3, "eye_b", Some(0)),
        part_node(4, "mouth_a", Some(0)),
        part_node(5, "mouth_b", Some(0)),
        part_node(6, "hair_a", Some(0)),
        part_node(7, "hair_b", Some(0)),
    ];
    let params = vec![
        scalar_param(10, "ParamEyes", 2.0),
        scalar_param(11, "ParamMouth", 1.0),
        scalar_param(12, "ParamHair", 1.0),
        scalar_param(13, "ParamFaceSet", 1.0),
    ];
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params,
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: vec![
            SwapGroup {
                name: "eyes".to_owned(),
                selector: 0,
                members: vec![Some(1), Some(2), None],
            },
            SwapGroup {
                name: "mouth".to_owned(),
                selector: 1,
                members: vec![Some(3), Some(4)],
            },
            SwapGroup {
                name: "hair".to_owned(),
                selector: 2,
                members: vec![Some(5), Some(6)],
            },
        ],
        constraints: Vec::new(),
        softbody: None,
        skin: None,
        part_sets: vec![PartSetCollection {
            name: "face".to_owned(),
            selector: 3,
            sets: vec![
                PartSet {
                    name: "face01".to_owned(),
                    selections: vec![(0, 0), (1, 1)],
                },
                PartSet {
                    name: "face02".to_owned(),
                    selections: vec![(0, 2), (1, 0)],
                },
            ],
        }],
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

/// Run one frame: (face set, eyes own, mouth own, hair own).
fn frame(ev: &mut Evaluator, face_set: f32, eyes: f32, mouth: f32, hair: f32) {
    ev.begin_frame();
    ev.set_param_index(3, Vec2::new(face_set, 0.0));
    ev.set_param_index(0, Vec2::new(eyes, 0.0));
    ev.set_param_index(1, Vec2::new(mouth, 0.0));
    ev.set_param_index(2, Vec2::new(hair, 0.0));
    ev.end_frame(0.0);
}

fn visible_members(ev: &Evaluator) -> Vec<usize> {
    (1..=6).filter(|&n| ev.node_visible(n)).collect()
}

// ----------------------------------------------------------------
// Validation
// ----------------------------------------------------------------

#[test]
fn part_set_swaps_claimed_groups_atomically_unclaimed_unaffected() {
    let mut ev = Evaluator::new(face_fixture());
    // face01 active; the claimed groups' own selectors point
    // elsewhere (eyes own would pick member 1, mouth own
    // member 0) and must be overridden by the set; hair
    // follows its own selector.
    frame(&mut ev, 0.0, 1.0, 0.0, 0.0);
    assert_eq!(ev.active_part_set(0), 0);
    assert_eq!(
        visible_members(&ev),
        vec![1, 4, 5],
        "face01: eye_a + mouth_b; hair_a by its own selector"
    );
    // Step the collection selector: both claimed groups swap
    // in the same frame — eyes to the empty member (absent),
    // mouth to member 0 — while hair steps only when its own
    // selector steps.
    frame(&mut ev, 1.0, 1.0, 0.0, 1.0);
    assert_eq!(ev.active_part_set(0), 1);
    assert_eq!(
        visible_members(&ev),
        vec![3, 6],
        "face02: no eye (empty member) + mouth_a; hair_b by its own selector"
    );
    // Back again, hair held: the swap is a pure function of
    // the frame's inputs.
    frame(&mut ev, 0.0, 0.0, 0.0, 1.0);
    assert_eq!(visible_members(&ev), vec![1, 4, 6]);
}

#[test]
fn exactly_one_visible_per_group_every_frame() {
    let mut ev = Evaluator::new(face_fixture());
    for face_set in [0.0, 1.0] {
        for own in [0.0, 1.0, 2.0] {
            frame(&mut ev, face_set, own, own, own);
            let model = ev.model();
            for group in &model.swap_groups {
                let visible = group
                    .members
                    .iter()
                    .filter(|member| member.is_some_and(|n| ev.node_visible(n)))
                    .count();
                assert!(
                    visible <= 1,
                    "group {} shows {visible} members at face_set={face_set}, own={own}",
                    group.name
                );
            }
            // Draw lists agree with visibility.
            for &drawn in ev.draw_root() {
                assert!(ev.node_visible(drawn));
            }
        }
    }
}

#[test]
fn census_counts_part_sets() {
    let census = face_fixture().census();
    assert_eq!(census.part_set_collections, 1);
    assert_eq!(census.part_sets, 2);
    assert_eq!(census.bones, 0);
    assert_eq!(census.skinned_parts, 0);
}

// ----------------------------------------------------------------
// INP byte fixtures (load-level gates)
// ----------------------------------------------------------------

fn be32(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

/// Minimal INP container: root with parts eye01, eye02,
/// mouth01, mouth02 (4 verts each) and group bone_a; params
/// ParamEyes [0, 1], ParamMouth [0, 1], ParamFaceSet [0, 1],
/// ParamVec (vec2). The given EXT_SECT entries are attached.
fn inp_bytes(extensions: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let part = |uuid: u32, name: &str| -> String {
        format!(
            "{{\"uuid\":{uuid},\"name\":\"{name}\",\"type\":\"Part\",\
             \"mesh\":{{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\
             \"indices\":[0,1,2,0,2,3]}},\"textures\":[]}}"
        )
    };
    let scalar = |uuid: u32, name: &str| -> String {
        format!(
            "{{\"uuid\":{uuid},\"name\":\"{name}\",\"is_vec2\":false,\
             \"min\":[0,0],\"max\":[1,0],\"defaults\":[0,0],\
             \"axis_points\":[[0,1],[0]],\"bindings\":[]}}"
        )
    };
    let payload = format!(
        "{{\"nodes\":{{\"uuid\":1,\"name\":\"root\",\"type\":\"Node\",\"children\":[\
         {},{},{},{},\
         {{\"uuid\":6,\"name\":\"bone_a\",\"type\":\"Node\"}}]}},\
         \"param\":[{},{},{},\
         {{\"uuid\":13,\"name\":\"ParamVec\",\"is_vec2\":true,\
          \"min\":[0,0],\"max\":[1,1],\"defaults\":[0,0],\
          \"axis_points\":[[0,1],[0,1]],\"bindings\":[]}}]}}",
        part(2, "eye01"),
        part(3, "eye02"),
        part(4, "mouth01"),
        part(5, "mouth02"),
        scalar(10, "ParamEyes"),
        scalar(11, "ParamMouth"),
        scalar(12, "ParamFaceSet"),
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

const SWAP: &str = "ai.qompass.torogao.swap-groups";
const PART_SETS: &str = "ai.qompass.torogao.part-sets";
const SKINNING: &str = "ai.qompass.torogao.skinning";

fn swap_payload() -> Vec<u8> {
    concat!(
        "{\"version\":1,\"groups\":[",
        "{\"name\":\"eyes\",\"selector\":\"ParamEyes\",\"members\":[\"eye01\",\"eye02\"]},",
        "{\"name\":\"mouth\",\"selector\":\"ParamMouth\",\"members\":[\"mouth01\",\"mouth02\"]}",
        "]}"
    )
    .as_bytes()
    .to_vec()
}

fn sets_payload(collections_json: &str) -> Vec<u8> {
    format!("{{\"version\":1,\"collections\":[{collections_json}]}}").into_bytes()
}

fn collection_json(name: &str, selector: &str, sets_json: &str) -> String {
    format!("{{\"name\":\"{name}\",\"selector\":\"{selector}\",\"sets\":[{sets_json}]}}")
}

fn set_json(name: &str, select_json: &str) -> String {
    format!("{{\"name\":\"{name}\",\"select\":{{{select_json}}}}}")
}

const VALID_SETS: &str = "\"eyes\":0,\"mouth\":0";
const VALID_SETS_2: &str = "\"eyes\":1,\"mouth\":1";

fn valid_collection() -> String {
    collection_json(
        "face",
        "ParamFaceSet",
        &format!(
            "{},{}",
            set_json("face01", VALID_SETS),
            set_json("face02", VALID_SETS_2)
        ),
    )
}

fn load_with(collections_json: &str) -> Result<Puppet, torogao_rig::RigError> {
    let bytes = inp_bytes(&[
        (SWAP, swap_payload()),
        (PART_SETS, sets_payload(collections_json)),
    ]);
    load_inp(&bytes)
}

fn load_err(collections_json: &str) -> torogao_rig::RigError {
    load_with(collections_json).expect_err("load must refuse")
}

#[test]
fn import_round_trip_both_new_sections_resolve() {
    // One fixture carrying swap-groups + part-sets + skinning:
    // every name resolves to the declared arena index.
    let skinning = concat!(
        "{\"version\":1,\"bones\":[\"bone_a\"],\"parts\":[",
        "{\"part\":\"eye01\",\"weights\":[",
        "[[\"bone_a\",1.0]],[[\"bone_a\",1.0]],[[\"bone_a\",1.0]],[[\"bone_a\",1.0]]]}]}"
    )
    .as_bytes()
    .to_vec();
    let bytes = inp_bytes(&[
        (SWAP, swap_payload()),
        (PART_SETS, sets_payload(&valid_collection())),
        (SKINNING, skinning),
    ]);
    let model = load_inp(&bytes).expect("all sections load");
    // Part sets: params are ParamEyes(0), ParamMouth(1),
    // ParamFaceSet(2), ParamVec(3); groups eyes(0), mouth(1).
    assert_eq!(model.part_sets.len(), 1);
    let collection = &model.part_sets[0];
    assert_eq!(collection.name, "face");
    assert_eq!(collection.selector, 2);
    assert_eq!(collection.sets.len(), 2);
    assert_eq!(collection.sets[0].name, "face01");
    assert_eq!(collection.sets[0].selections, vec![(0, 0), (1, 0)]);
    assert_eq!(collection.sets[1].selections, vec![(0, 1), (1, 1)]);
    // Skinning: bone_a is node 5, eye01 is node 1.
    let skin = model.skin.as_ref().expect("skin declaration present");
    assert_eq!(skin.bones, vec![5]);
    assert_eq!(skin.parts[0].part, 1);
    assert_eq!(skin.parts[0].influences.len(), 4);
    let census = model.census();
    assert_eq!(
        (
            census.bones,
            census.skinned_parts,
            census.skinned_vertices,
            census.part_set_collections,
            census.part_sets
        ),
        (1, 1, 4, 1, 2)
    );
    // And the imported model evaluates the sets: ParamFaceSet
    // at the top of its range selects face02.
    let mut ev = Evaluator::new(model);
    ev.begin_frame();
    ev.set_param_index(2, Vec2::new(1.0, 0.0));
    ev.end_frame(0.0);
    assert!(ev.node_visible(2) && ev.node_visible(4), "face02 members");
    assert!(
        !ev.node_visible(1) && !ev.node_visible(3),
        "face01 members hidden"
    );
}

// ----------------------------------------------------------------
// Adversarial: one typed refusal per SPEC A3 case
// ----------------------------------------------------------------

#[test]
fn refusal_duplicate_section() {
    let bytes = inp_bytes(&[
        (SWAP, swap_payload()),
        (PART_SETS, sets_payload(&valid_collection())),
        (PART_SETS, sets_payload(&valid_collection())),
    ]);
    let err = load_inp(&bytes).expect_err("duplicate section must refuse");
    assert_eq!(err.code, "TRG-EXT-001");
}

#[test]
fn refusal_unknown_selector() {
    let bad = collection_json("face", "ParamNope", &set_json("face01", VALID_SETS));
    assert_eq!(load_err(&bad).code, "TRG-EXT-002");
}

#[test]
fn refusal_unknown_group() {
    let bad = collection_json(
        "face",
        "ParamFaceSet",
        &set_json("face01", "\"eyes\":0,\"nope\":0"),
    );
    assert_eq!(load_err(&bad).code, "TRG-EXT-002");
}

#[test]
fn refusal_vec2_selector() {
    let bad = collection_json("face", "ParamVec", &set_json("face01", VALID_SETS));
    assert_eq!(load_err(&bad).code, "TRG-EXT-003");
}

#[test]
fn refusal_member_position_out_of_range() {
    let bad = collection_json(
        "face",
        "ParamFaceSet",
        &set_json("face01", "\"eyes\":5,\"mouth\":0"),
    );
    assert_eq!(load_err(&bad).code, "TRG-EXT-003");
}

#[test]
fn refusal_set_selects_same_group_twice() {
    // A duplicate key in the raw select object — invisible to
    // a parsed JSON object, caught by the raw-text scan.
    let bad = collection_json(
        "face",
        "ParamFaceSet",
        &set_json("face01", "\"eyes\":0,\"eyes\":1,\"mouth\":0"),
    );
    assert_eq!(load_err(&bad).code, "TRG-EXT-003");
}

#[test]
fn refusal_two_collections_claim_same_group() {
    let two = format!(
        "{},{}",
        valid_collection(),
        collection_json(
            "face_b",
            "ParamFaceSet",
            &format!(
                "{},{}",
                set_json("alt01", VALID_SETS),
                set_json("alt02", VALID_SETS_2)
            ),
        )
    );
    assert_eq!(load_err(&two).code, "TRG-EXT-003");
}

#[test]
fn refusal_collection_with_zero_sets() {
    let bad = collection_json("face", "ParamFaceSet", "");
    assert_eq!(load_err(&bad).code, "TRG-EXT-001");
}

#[test]
fn refusal_duplicate_set_names() {
    let bad = collection_json(
        "face",
        "ParamFaceSet",
        &format!(
            "{},{}",
            set_json("face01", VALID_SETS),
            set_json("face01", VALID_SETS_2)
        ),
    );
    assert_eq!(load_err(&bad).code, "TRG-EXT-001");
}

#[test]
fn refusal_duplicate_collection_names() {
    let two = format!("{},{}", valid_collection(), valid_collection());
    assert_eq!(load_err(&two).code, "TRG-EXT-001");
}

#[test]
fn refusal_partial_set() {
    // face02 names only eyes; the collection claims eyes +
    // mouth (face01 names both), so face02 is partial.
    let bad = collection_json(
        "face",
        "ParamFaceSet",
        &format!(
            "{},{}",
            set_json("face01", VALID_SETS),
            set_json("face02", "\"eyes\":1")
        ),
    );
    assert_eq!(load_err(&bad).code, "TRG-EXT-003");
}
