//! Gates for the part-set clip bridge (Decision 23,
//! 2026-11-30): a motion-clip `part_set` channel's sampled
//! selections, driven through
//! `Evaluator::set_part_set_selection`, must produce the
//! SAME visibility as the parameter encoding they replace
//! — the Séraphine gesture clip's face channel in both
//! encodings (PART-SET-CHANNEL-KIND-SPEC section 5),
//! against a fixture replicating the proof model's face
//! system (collection "face" over brow/eyeL/eyeR/mouth,
//! sets face01/face02 selecting member 0/1 of each group).
//!
//! Controls (verifier clause): the name-swapped driver
//! must DISAGREE with the faithful driver at frame 0 — a
//! gate that passes everything is not a gate — and
//! unknown collection/set names refuse at bind time with
//! TRG-EVAL-004, never a substituted fallback set.

use torogao_format::motion_clip_eval::parse_clip2;
use torogao_rig::Evaluator;
use torogao_rig::math::Vec2;
use torogao_rig::model::{
    Drawable, Mesh, Node, NodeKind, Param, Part, PartSet, PartSetCollection, Puppet, SwapGroup,
    TransformOffset,
};

// ----------------------------------------------------------------
// Fixture: the Séraphine proof model's face system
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

/// Nodes: root(0); brow_face01(1), brow_face02(2),
/// eyeL_face01(3), eyeL_face02(4), eyeR_face01(5),
/// eyeR_face02(6), mouth_face01(7), mouth_face02(8).
/// Params: the four groups' own selectors (0..=3, inert —
/// the collection claims every group) and FaceSet (4, the
/// collection selector, range [0, 1] over two sets).
fn face_fixture() -> Puppet {
    let nodes = vec![
        node(1, "root", None, NodeKind::Group),
        part_node(2, "brow_face01", Some(0)),
        part_node(3, "brow_face02", Some(0)),
        part_node(4, "eyeL_face01", Some(0)),
        part_node(5, "eyeL_face02", Some(0)),
        part_node(6, "eyeR_face01", Some(0)),
        part_node(7, "eyeR_face02", Some(0)),
        part_node(8, "mouth_face01", Some(0)),
        part_node(9, "mouth_face02", Some(0)),
    ];
    let params = vec![
        scalar_param(10, "BrowSel", 1.0),
        scalar_param(11, "EyeLSel", 1.0),
        scalar_param(12, "EyeRSel", 1.0),
        scalar_param(13, "MouthSel", 1.0),
        scalar_param(14, "FaceSet", 1.0),
    ];
    let group = |name: &str, selector: usize, a: usize, b: usize| SwapGroup {
        name: name.to_owned(),
        selector,
        members: vec![Some(a), Some(b)],
    };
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
            group("brow", 0, 1, 2),
            group("eyeL", 1, 3, 4),
            group("eyeR", 2, 5, 6),
            group("mouth", 3, 7, 8),
        ],
        constraints: Vec::new(),
        softbody: None,
        skin: None,
        part_sets: vec![PartSetCollection {
            name: "face".to_owned(),
            selector: 4,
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
        }],
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

// ----------------------------------------------------------------
// The gesture clip's face channel, in both encodings
// (PART-SET-CHANNEL-KIND-SPEC section 5)
// ----------------------------------------------------------------

const DOC_PARAMETER: &str = r#"{"format":"torogao-motion-clip/2","name":"gesture-face-parameter",
"rate":{"num":30,"den":1},"range":{"start":0,"end":120},"loop":null,"rig":"proof",
"channels":[{"target":{"kind":"parameter","name":"FaceSet","property":"value"},
"keys":[{"frame":0,"interp":"step","value":1.0},{"frame":90,"interp":"step","value":0.0}]}]}"#;

const DOC_PART_SET: &str = r#"{"format":"torogao-motion-clip/2","name":"gesture-face-part-set",
"rate":{"num":30,"den":1},"range":{"start":0,"end":120},"loop":null,"rig":"proof",
"channels":[{"target":{"kind":"part_set","name":"face","property":"set"},
"keys":[{"frame":0,"interp":"step","value":"face02"},{"frame":90,"interp":"step","value":"face01"}]}]}"#;

/// One frame's read-back: the visible face parts and the
/// active set index, as a comparable tuple.
fn readback(ev: &Evaluator) -> (Vec<bool>, usize) {
    (
        (1..=8).map(|n| ev.node_visible(n)).collect(),
        ev.active_part_set(0),
    )
}

#[test]
fn part_set_encoding_matches_parameter_encoding_at_every_frame() {
    let param_clip = parse_clip2(DOC_PARAMETER.as_bytes()).expect("parameter doc parses");
    let part_set_clip = parse_clip2(DOC_PART_SET.as_bytes()).expect("part-set doc parses");
    let mut ev_param = Evaluator::new(face_fixture());
    let mut ev_bridge = Evaluator::new(face_fixture());
    for frame in 0..=120_i64 {
        let t = frame as f64;
        // Driver A: the current encoding — the selector
        // parameter channel, sampled and set by name.
        ev_param.begin_frame();
        let value = param_clip.channels[0].sample(t)[0] as f32;
        ev_param
            .set_param("FaceSet", Vec2::new(value, 0.0))
            .expect("FaceSet is declared");
        ev_param.end_frame(0.0);
        // Driver B: the new kind — the evaluator's sampled
        // selections, applied through the bridge by name.
        ev_bridge.begin_frame();
        for (collection, set) in part_set_clip.part_set_selections(t) {
            ev_bridge
                .set_part_set_selection(collection, set)
                .expect("selection binds");
        }
        ev_bridge.end_frame(0.0);
        assert_eq!(
            readback(&ev_param),
            readback(&ev_bridge),
            "frame {frame}: the two encodings disagree"
        );
    }
    // Pinned expectations, not just mutual agreement: the
    // gesture opens on face02 and settles to face01 at 90.
    let mut ev = Evaluator::new(face_fixture());
    ev.begin_frame();
    ev.set_part_set_selection("face", "face02").expect("binds");
    ev.end_frame(0.0);
    assert_eq!(ev.active_part_set(0), 1, "face02 is set index 1");
    assert!(
        ev.node_visible(2) && ev.node_visible(4),
        "face02 parts visible"
    );
    assert!(
        !ev.node_visible(1) && !ev.node_visible(3),
        "face01 parts hidden"
    );
}

#[test]
fn name_swapped_selections_disagree_control() {
    // Positive control: driving the bridge with the WRONG
    // set name must produce different visibility — if this
    // ever passes, the equivalence gate above is vacuous.
    let part_set_clip = parse_clip2(DOC_PART_SET.as_bytes()).expect("part-set doc parses");
    let mut faithful = Evaluator::new(face_fixture());
    let mut swapped = Evaluator::new(face_fixture());
    faithful.begin_frame();
    for (collection, set) in part_set_clip.part_set_selections(0.0) {
        faithful
            .set_part_set_selection(collection, set)
            .expect("binds");
    }
    faithful.end_frame(0.0);
    swapped.begin_frame();
    swapped
        .set_part_set_selection("face", "face01")
        .expect("binds");
    swapped.end_frame(0.0);
    assert_ne!(
        readback(&faithful),
        readback(&swapped),
        "the swapped driver must disagree at frame 0"
    );
}

#[test]
fn unknown_collection_or_set_refuses_at_bind() {
    let mut ev = Evaluator::new(face_fixture());
    let err = ev
        .set_part_set_selection("hair", "face01")
        .expect_err("unknown collection refuses");
    assert_eq!(err.code, "TRG-EVAL-004");
    let err = ev
        .set_part_set_selection("face", "face03")
        .expect_err("unknown set refuses");
    assert_eq!(err.code, "TRG-EVAL-004");
    // A refused bind substitutes nothing: the selector
    // state is exactly where the frame's defaults left it.
    assert_eq!(ev.active_part_set(0), 0);
}
