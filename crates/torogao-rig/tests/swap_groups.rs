//! Gates for G2: the evaluator visibility mask and model-declared
//! swap groups (estate `EXT_SECT` extension
//! `ai.qompass.torogao.swap-groups`; PLAN.md §4 in
//! `~/workspace/torogao-gap-build-20261129/`).
//!
//! Split per estate law: validation (the machinery does what the
//! spec says) and adversarial (hostile or boundary inputs refuse
//! loudly or clamp per spec, never panic, never NaN).
//!
//! Selection rule under test (eval::selected_member, documented
//! in torogao-rig's eval module): the selector value is clamped
//! to the parameter's range, normalized across it, and mapped
//! to the nearest member index; exactly halfway selects the
//! higher member; a non-finite value selects member 0.

use torogao_rig::math::{Vec2, Vec3};
use torogao_rig::model::{
    Composite, Drawable, Mask, MaskMode, Mesh, Node, NodeKind, Param, Part, PhysicsMapMode,
    PhysicsNode, Puppet, SwapGroup, TransformOffset,
};
use torogao_rig::texture::Texture;
use torogao_rig::{Evaluator, load_inp, render_frame};

// ----------------------------------------------------------------
// Fixture construction (in-code puppets)
// ----------------------------------------------------------------

fn solid_texture(r: u8, g: u8, b: u8) -> Texture {
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        rgba.extend_from_slice(&[r, g, b, 255]);
    }
    Texture {
        width: 4,
        height: 4,
        rgba,
    }
}

fn quad_mesh() -> Mesh {
    Mesh {
        verts: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ],
        uvs: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        origin: Vec2::ZERO,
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

fn part_node(uuid: u32, name: &str, parent: Option<usize>, texture: usize) -> Node {
    node(
        uuid,
        name,
        parent,
        NodeKind::Part(Part {
            mesh: quad_mesh(),
            drawable: Drawable::default(),
            texture_slots: [Some(texture), None, None],
        }),
    )
}

fn selector_param(max: f32) -> Param {
    Param {
        uuid: 10,
        name: "ParamFace".to_owned(),
        is_vec2: false,
        min: Vec2::new(0.0, 0.0),
        max: Vec2::new(max, 0.0),
        defaults: Vec2::ZERO,
        axis_points: [vec![0.0, 0.5, 1.0], vec![0.0]],
        bindings: Vec::new(),
    }
}

fn base_puppet(nodes: Vec<Node>, params: Vec<Param>, textures: Vec<Texture>) -> Puppet {
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 100.0,
        gravity: 1.0,
        nodes,
        params,
        textures,
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody: None,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

/// root(0) with three overlapping face parts (1, 2, 3) in one
/// swap group selected by ParamFace (range [0, 2]).
fn face_fixture() -> Puppet {
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1, 2, 3];
    let nodes = vec![
        root,
        part_node(2, "face_a", Some(0), 0),
        part_node(3, "face_b", Some(0), 1),
        part_node(4, "face_c", Some(0), 2),
    ];
    let mut model = base_puppet(
        nodes,
        vec![selector_param(2.0)],
        vec![
            solid_texture(255, 0, 0),
            solid_texture(0, 255, 0),
            solid_texture(0, 0, 255),
        ],
    );
    model.swap_groups = vec![SwapGroup {
        name: "face".to_owned(),
        selector: 0,
        members: vec![Some(1), Some(2), Some(3)],
    }];
    model
}

fn frame(ev: &mut Evaluator, selector: f32) {
    ev.begin_frame();
    ev.set_param_index(0, Vec2::new(selector, 0.0));
    ev.end_frame(0.0);
}

fn count_matching(canvas: &torogao_rig::Canvas, f: impl Fn([u8; 4]) -> bool) -> usize {
    canvas
        .pixels
        .chunks_exact(4)
        .filter(|p| f([p[0], p[1], p[2], p[3]]))
        .count()
}

/// Pixels the red part covers: bilinear edge taps blend toward
/// the transparent border, so edge pixels are dimmer but still
/// purely red-channel.
fn red_dominant(c: &torogao_rig::Canvas) -> usize {
    count_matching(c, |p| p[0] > 0 && p[1] == 0 && p[2] == 0)
}

fn green_dominant(c: &torogao_rig::Canvas) -> usize {
    count_matching(c, |p| p[1] > 0 && p[0] == 0 && p[2] == 0)
}

fn blue_dominant(c: &torogao_rig::Canvas) -> usize {
    count_matching(c, |p| p[2] > 0 && p[0] == 0 && p[1] == 0)
}

// ----------------------------------------------------------------
// Validation
// ----------------------------------------------------------------

#[test]
fn swap_census_around_the_step() {
    let mut ev = Evaluator::new(face_fixture());
    // Rest evaluation (defaults): member 0.
    assert_eq!(ev.draw_root(), &[1]);
    frame(&mut ev, 0.0);
    assert_eq!(ev.draw_root(), &[1], "f-1: member 0, others absent");
    frame(&mut ev, 1.0);
    assert_eq!(ev.draw_root(), &[2], "f: member 1, others absent");
    frame(&mut ev, 1.0);
    assert_eq!(ev.draw_root(), &[2], "f+1: selection holds");
    frame(&mut ev, 2.0);
    assert_eq!(ev.draw_root(), &[3], "member 2, others absent");
    // Absent means absent: not in any composite list either, and
    // node_visible agrees with the draw lists.
    assert!(ev.draw_children().is_empty());
    assert!(ev.node_visible(3) && !ev.node_visible(1) && !ev.node_visible(2));
}

#[test]
fn render_matches_hand_built_reference() {
    // The fixture with member 1 selected must render exactly
    // like a model that only ever had that part.
    let mut ev = Evaluator::new(face_fixture());
    frame(&mut ev, 1.0);
    let swapped = render_frame(&ev, 40, 40, 1.0);

    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1];
    let reference = base_puppet(
        vec![root, part_node(3, "face_b", Some(0), 0)],
        vec![selector_param(2.0)],
        vec![solid_texture(0, 255, 0)],
    );
    let ev_ref = Evaluator::new(reference);
    let plain = render_frame(&ev_ref, 40, 40, 1.0);

    assert_eq!(swapped, plain);
    assert_eq!(green_dominant(&swapped), 100);
}

#[test]
fn fresh_evaluator_reproduces_streamed_frame() {
    // Seek-safety: visibility is a pure function of the frame's
    // inputs (unlike physics). Stream four frames, then jump a
    // fresh evaluator straight to the last one's inputs.
    let mut streamed = Evaluator::new(face_fixture());
    for value in [0.0, 1.0, 2.0, 1.0] {
        frame(&mut streamed, value);
    }
    let mut fresh = Evaluator::new(face_fixture());
    frame(&mut fresh, 1.0);
    assert_eq!(streamed.draw_root(), fresh.draw_root());
    assert_eq!(
        render_frame(&streamed, 40, 40, 1.0),
        render_frame(&fresh, 40, 40, 1.0)
    );
}

#[test]
fn render_twice_is_identical() {
    let mut ev = Evaluator::new(face_fixture());
    frame(&mut ev, 2.0);
    let a = render_frame(&ev, 40, 40, 1.0);
    let b = render_frame(&ev, 40, 40, 1.0);
    assert_eq!(a, b);
    assert_eq!(blue_dominant(&a), 100);
    assert_eq!(a.nontransparent_count(), 100);
}

#[test]
fn empty_member_selects_nothing() {
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1];
    let nodes = vec![root, part_node(2, "tear", Some(0), 0)];
    let mut model = base_puppet(
        nodes,
        vec![selector_param(1.0)],
        vec![solid_texture(255, 0, 0)],
    );
    model.swap_groups = vec![SwapGroup {
        name: "tear".to_owned(),
        selector: 0,
        members: vec![Some(1), None],
    }];
    let mut ev = Evaluator::new(model);
    frame(&mut ev, 0.0);
    assert_eq!(ev.draw_root(), &[1]);
    frame(&mut ev, 1.0);
    assert!(ev.draw_root().is_empty(), "empty member: no member drawn");
    assert!(!ev.node_visible(1));
    let canvas = render_frame(&ev, 40, 40, 1.0);
    assert_eq!(canvas.nontransparent_count(), 0);
}

#[test]
fn hidden_mask_source_stamps_no_coverage() {
    // card(3) is masked by face_b(2). While face_b is the
    // unselected variant it must not leak through the mask:
    // card draws nothing. When face_b is selected, its coverage
    // lets card draw (white, on top).
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1, 2, 3];
    let mut card = part_node(5, "card", Some(0), 2);
    if let NodeKind::Part(part) = &mut card.kind {
        part.drawable.masks = vec![Mask {
            source: 2,
            mode: MaskMode::Mask,
        }];
    }
    let nodes = vec![
        root,
        part_node(2, "face_a", Some(0), 0),
        part_node(3, "face_b", Some(0), 1),
        card,
    ];
    let mut model = base_puppet(
        nodes,
        vec![selector_param(1.0)],
        vec![
            solid_texture(255, 0, 0),
            solid_texture(0, 255, 0),
            solid_texture(255, 255, 255),
        ],
    );
    model.swap_groups = vec![SwapGroup {
        name: "face".to_owned(),
        selector: 0,
        members: vec![Some(1), Some(2)],
    }];
    let mut ev = Evaluator::new(model);

    frame(&mut ev, 0.0); // face_a selected, face_b hidden
    let canvas = render_frame(&ev, 40, 40, 1.0);
    // Only the white card contributes a blue channel; while its
    // mask source is hidden it must contribute nothing.
    assert_eq!(count_matching(&canvas, |p| p[2] > 0), 0, "no mask leak");
    assert_eq!(red_dominant(&canvas), 100);

    frame(&mut ev, 1.0); // face_b selected, mask source live
    let canvas = render_frame(&ev, 40, 40, 1.0);
    // 96, not 100: at the source quad's four corner pixels the
    // bilinear alpha is 0.49, under the 0.5 mask threshold, so
    // the card is not covered there — the threshold working as
    // specified, counted exactly.
    assert_eq!(count_matching(&canvas, |p| p[2] > 0), 96);
}

#[test]
fn driver_mask_hides_restores_and_persists() {
    let mut ev = Evaluator::new(face_fixture());
    frame(&mut ev, 1.0);
    assert_eq!(ev.draw_root(), &[2]);
    ev.set_node_visible(2, false);
    assert!(ev.draw_root().is_empty(), "mask applies immediately");
    // Persists across frames (it is host state, not frame state).
    frame(&mut ev, 1.0);
    assert!(ev.draw_root().is_empty());
    assert!(!ev.node_visible(2));
    ev.set_node_visible_by_name("face_b", true).unwrap();
    assert_eq!(ev.draw_root(), &[2]);
    let err = ev.set_node_visible_by_name("nope", true).unwrap_err();
    assert_eq!(err.code, "TRG-EVAL-002");
}

#[test]
fn hidden_parent_hides_subtree() {
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1];
    let mut comp = node(
        2,
        "comp",
        Some(0),
        NodeKind::Composite(Composite {
            drawable: Drawable::default(),
        }),
    );
    comp.children = vec![2, 3];
    let nodes = vec![
        root,
        comp,
        part_node(3, "child_a", Some(1), 0),
        part_node(4, "child_b", Some(1), 0),
    ];
    let model = base_puppet(nodes, vec![], vec![solid_texture(9, 9, 9)]);
    let mut ev = Evaluator::new(model);
    assert_eq!(ev.draw_root(), &[1]);
    assert_eq!(ev.draw_children().len(), 1);
    assert_eq!(ev.draw_children()[0].1, vec![2, 3]);

    ev.set_node_visible(1, false);
    assert!(ev.draw_root().is_empty());
    assert!(ev.draw_children().is_empty(), "children follow the parent");
    assert!(!ev.node_visible(2) && !ev.node_visible(3));
}

#[test]
fn group_member_may_be_a_composite() {
    let mut root = node(1, "root", None, NodeKind::Group);
    root.children = vec![1, 3];
    let mut comp = node(
        2,
        "comp",
        Some(0),
        NodeKind::Composite(Composite {
            drawable: Drawable::default(),
        }),
    );
    comp.children = vec![2];
    let nodes = vec![
        root,
        comp,
        part_node(3, "inside", Some(1), 0),
        part_node(4, "plain", Some(0), 0),
    ];
    let mut model = base_puppet(
        nodes,
        vec![selector_param(1.0)],
        vec![solid_texture(7, 7, 7)],
    );
    model.swap_groups = vec![SwapGroup {
        name: "g".to_owned(),
        selector: 0,
        members: vec![Some(1), Some(3)],
    }];
    let mut ev = Evaluator::new(model);
    frame(&mut ev, 0.0);
    assert_eq!(ev.draw_root(), &[1], "composite member selected");
    assert_eq!(ev.draw_children()[0].1, vec![2]);
    frame(&mut ev, 1.0);
    assert_eq!(ev.draw_root(), &[3], "part member selected, composite gone");
    assert!(ev.draw_children().is_empty());
    assert!(!ev.node_visible(2), "composite's child follows it");
}

#[test]
fn constant_selector_is_stable_across_frames() {
    let mut ev = Evaluator::new(face_fixture());
    let mut lists = Vec::new();
    for _ in 0..4 {
        frame(&mut ev, 1.0);
        lists.push(ev.draw_root().to_vec());
    }
    assert!(lists.iter().all(|l| *l == vec![2]), "no flicker: {lists:?}");
}

#[test]
fn swap_at_the_final_frame_applies() {
    // One frame only; there is no following segment. The
    // selection must still land.
    let mut ev = Evaluator::new(face_fixture());
    frame(&mut ev, 2.0);
    assert_eq!(ev.draw_root(), &[3]);
}

#[test]
fn masking_a_physics_node_is_a_no_op_for_evaluation() {
    // Spec: the driver mask on a physics node changes no
    // evaluation result — physics steps and writes its param,
    // draw lists are untouched (physics nodes never draw).
    let build = || {
        let mut root = node(1, "root", None, NodeKind::Group);
        root.children = vec![1, 2];
        let mut phys = node(
            2,
            "phys",
            Some(0),
            NodeKind::Physics(PhysicsNode {
                param: 0,
                spring: false,
                map_mode: PhysicsMapMode::AngleLength,
                gravity: 1.0,
                length: 50.0,
                frequency: 1.0,
                angle_damping: 0.0,
                length_damping: 0.0,
                output_scale: Vec2::new(1.0, 1.0),
                local_only: false,
            }),
        );
        phys.offset.translation = Vec3::new(10.0, 0.0, 0.0);
        let nodes = vec![root, phys, part_node(3, "card", Some(0), 0)];
        let param = Param {
            uuid: 10,
            name: "ParamPhys".to_owned(),
            is_vec2: true,
            min: Vec2::new(-1.0, -1.0),
            max: Vec2::new(1.0, 1.0),
            defaults: Vec2::ZERO,
            axis_points: [vec![0.0], vec![0.0]],
            bindings: Vec::new(),
        };
        base_puppet(nodes, vec![param], vec![solid_texture(3, 3, 3)])
    };
    let mut plain = Evaluator::new(build());
    let mut masked = Evaluator::new(build());
    masked.set_node_visible(1, false);
    assert!(!masked.node_visible(1));
    for _ in 0..10 {
        plain.begin_frame();
        plain.end_frame(1.0 / 60.0);
        masked.begin_frame();
        masked.end_frame(1.0 / 60.0);
        assert_eq!(plain.draw_root(), masked.draw_root());
        let (a, b) = (plain.param_value(0), masked.param_value(0));
        assert!(
            a.x.is_finite() && a.y.is_finite(),
            "physics output finite: {a:?}"
        );
        assert!((a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
    }
}

// ----------------------------------------------------------------
// INP byte fixtures (load-level gates)
// ----------------------------------------------------------------

fn be32(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

/// Minimal INP container: root with two part children
/// (face01, face02), one scalar param ParamFace [0, 1], the
/// given EXT_SECT entries.
fn inp_bytes(extensions: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let payload = concat!(
        "{\"nodes\":{\"uuid\":1,\"name\":\"root\",\"type\":\"Node\",\"children\":[",
        "{\"uuid\":2,\"name\":\"face01\",\"type\":\"Part\",",
        "\"mesh\":{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\"indices\":[0,1,2,0,2,3]},\"textures\":[]},",
        "{\"uuid\":3,\"name\":\"face02\",\"type\":\"Part\",",
        "\"mesh\":{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\"indices\":[0,1,2,0,2,3]},\"textures\":[]}]},",
        "\"param\":[{\"uuid\":10,\"name\":\"ParamFace\",\"is_vec2\":false,",
        "\"min\":[0,0],\"max\":[1,0],\"defaults\":[0,0],",
        "\"axis_points\":[[0,1],[0]],\"bindings\":[]}]}"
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

const ESTATE: &str = "ai.qompass.torogao.swap-groups";

fn estate_payload(groups_json: &str) -> Vec<u8> {
    format!("{{\"version\":1,\"groups\":[{groups_json}]}}").into_bytes()
}

fn group_json(name: &str, selector: &str, members_json: &str) -> String {
    format!("{{\"name\":\"{name}\",\"selector\":\"{selector}\",\"members\":[{members_json}]}}")
}

fn load_err(payload: Vec<u8>) -> torogao_rig::RigError {
    let bytes = inp_bytes(&[(ESTATE, payload)]);
    load_inp(&bytes).expect_err("load must refuse")
}

// ----------------------------------------------------------------
// Validation (load level)
// ----------------------------------------------------------------

#[test]
fn load_resolves_groups_to_arena_indices() {
    let payload = estate_payload(&group_json(
        "face",
        "ParamFace",
        "\"face01\",\"face02\",null",
    ));
    let bytes = inp_bytes(&[(ESTATE, payload), ("com.example.other", b"junk".to_vec())]);
    let model = load_inp(&bytes).expect("valid estate section loads");
    assert_eq!(model.extensions.len(), 2);
    assert_eq!(model.swap_groups.len(), 1);
    let group = &model.swap_groups[0];
    assert_eq!(group.name, "face");
    assert_eq!(group.selector, 0);
    assert_eq!(group.members, vec![Some(1), Some(2), None]);

    // And it evaluates. ParamFace's range here is [0, 1] over
    // three members, so the normalized rule maps 0.5 to the
    // middle member and the top of the range to the empty one.
    let mut ev = Evaluator::new(model);
    frame(&mut ev, 0.5);
    assert_eq!(ev.draw_root(), &[2]);
    frame(&mut ev, 1.0);
    assert!(ev.draw_root().is_empty(), "empty member selected");
}

#[test]
fn foreign_extension_alone_is_inert() {
    let bytes = inp_bytes(&[("com.example.other", b"\x00\x01junk".to_vec())]);
    let model = load_inp(&bytes).expect("foreign sections load as before");
    assert!(model.swap_groups.is_empty());
    let ev = Evaluator::new(model);
    assert_eq!(ev.draw_root(), &[1, 2], "no groups: everything draws");
}

// ----------------------------------------------------------------
// Adversarial
// ----------------------------------------------------------------

#[test]
fn bogus_member_name_refuses_at_load() {
    // The positive control: a planted bogus member name must
    // trip the load, with the unresolved-reference code.
    let payload = estate_payload(&group_json("face", "ParamFace", "\"face01\",\"face99\""));
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn bogus_selector_refuses_at_load() {
    let payload = estate_payload(&group_json("face", "ParamNope", "\"face01\",\"face02\""));
    assert_eq!(load_err(payload).code, "TRG-EXT-002");
}

#[test]
fn vec2_selector_refuses_at_load() {
    // Same container, but the param is vec2: rebuild the payload
    // by hand for this one case.
    let mut payload = String::new();
    payload.push_str("{\"nodes\":{\"uuid\":1,\"name\":\"root\",\"type\":\"Node\",\"children\":[");
    payload.push_str("{\"uuid\":2,\"name\":\"face01\",\"type\":\"Part\",\"mesh\":{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\"indices\":[0,1,2,0,2,3]},\"textures\":[]},");
    payload.push_str("{\"uuid\":3,\"name\":\"face02\",\"type\":\"Part\",\"mesh\":{\"verts\":[0,0,10,0,10,10,0,10],\"uvs\":[0,0,1,0,1,1,0,1],\"indices\":[0,1,2,0,2,3]},\"textures\":[]}]},");
    payload.push_str("\"param\":[{\"uuid\":10,\"name\":\"ParamFace\",\"is_vec2\":true,\"min\":[0,0],\"max\":[1,1],\"defaults\":[0,0],\"axis_points\":[[0,1],[0,1]],\"bindings\":[]}]}");
    let estate = estate_payload(&group_json("face", "ParamFace", "\"face01\",\"face02\""));
    let mut out = Vec::new();
    out.extend_from_slice(b"TRNSRTS\0");
    out.extend_from_slice(&be32(payload.len()));
    out.extend_from_slice(payload.as_bytes());
    out.extend_from_slice(b"TEX_SECT");
    out.extend_from_slice(&be32(0));
    out.extend_from_slice(b"EXT_SECT");
    out.extend_from_slice(&be32(1));
    out.extend_from_slice(&be32(ESTATE.len()));
    out.extend_from_slice(ESTATE.as_bytes());
    out.extend_from_slice(&be32(estate.len()));
    out.extend_from_slice(&estate);
    let err = load_inp(&out).expect_err("vec2 selector must refuse");
    assert_eq!(err.code, "TRG-EXT-003");
}

#[test]
fn node_claimed_twice_refuses_at_load() {
    // Across two groups.
    let two = format!(
        "{},{}",
        group_json("a", "ParamFace", "\"face01\",\"face02\""),
        group_json("b", "ParamFace", "\"face01\",null")
    );
    assert_eq!(load_err(estate_payload(&two)).code, "TRG-EXT-003");
    // Twice inside one group.
    let one = group_json("a", "ParamFace", "\"face01\",\"face01\"");
    assert_eq!(load_err(estate_payload(&one)).code, "TRG-EXT-003");
}

#[test]
fn undersized_group_refuses_at_load() {
    let one = group_json("a", "ParamFace", "\"face01\"");
    assert_eq!(load_err(estate_payload(&one)).code, "TRG-EXT-001");
    let zero = group_json("a", "ParamFace", "");
    assert_eq!(load_err(estate_payload(&zero)).code, "TRG-EXT-001");
}

#[test]
fn duplicate_estate_section_refuses_at_load() {
    let payload = estate_payload(&group_json("face", "ParamFace", "\"face01\",\"face02\""));
    let bytes = inp_bytes(&[(ESTATE, payload.clone()), (ESTATE, payload)]);
    let err = load_inp(&bytes).expect_err("duplicate section must refuse");
    assert_eq!(err.code, "TRG-EXT-001");
}

#[test]
fn malformed_payloads_refuse_at_load() {
    assert_eq!(load_err(b"not json".to_vec()).code, "TRG-EXT-001");
    assert_eq!(
        load_err(b"{\"version\":2,\"groups\":[]}".to_vec()).code,
        "TRG-EXT-001"
    );
    assert_eq!(
        load_err(b"{\"version\":1,\"groups\":{}}".to_vec()).code,
        "TRG-EXT-001"
    );
    assert_eq!(load_err(vec![0xFF, 0xFE]).code, "TRG-EXT-001");
}

#[test]
fn selector_half_boundary_rounds_up() {
    let mut ev = Evaluator::new(face_fixture());
    // Range [0, 2], three members: scaled value 0.5 is exactly
    // halfway between members 0 and 1 — the specified mapping
    // selects the higher member.
    frame(&mut ev, 0.5);
    assert_eq!(ev.draw_root(), &[2], "exactly .5 selects the higher member");
    frame(&mut ev, 0.4999);
    assert_eq!(ev.draw_root(), &[1], "just below .5 stays");
    frame(&mut ev, 1.5);
    assert_eq!(ev.draw_root(), &[3], "1.5 selects member 2");
}

#[test]
fn selector_out_of_range_and_non_finite_clamp_without_panic() {
    let mut ev = Evaluator::new(face_fixture());
    frame(&mut ev, 1.0e9);
    assert_eq!(
        ev.draw_root(),
        &[3],
        "above range clamps to the last member"
    );
    frame(&mut ev, -1.0e9);
    assert_eq!(ev.draw_root(), &[1], "below range clamps to member 0");
    frame(&mut ev, f32::NAN);
    assert_eq!(ev.draw_root(), &[1], "NaN selects member 0, no panic");
    frame(&mut ev, f32::INFINITY);
    assert_eq!(ev.draw_root(), &[1], "non-finite selects member 0");
}
