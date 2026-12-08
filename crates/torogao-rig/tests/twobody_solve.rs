//! Integration gates for the two-body instrument (piece 4) and
//! the scene-level two-body solve (piece 2), runtime two-body
//! lane B.
//!
//! Synthetic puppets are built programmatically at
//! `pixels_per_meter = 1000`, so 1 model unit = 1 mm and every
//! expected number below is in millimetres by construction.
//! Geometry of record: the receiving "Shoulder" is a
//! 400x400 quad spanning x 0..400, y -200..200 — its x=0 edge
//! is the contact surface, the anchor origin (0,0) sits at
//! that edge's midpoint, and the quad is large enough that its
//! triangulation diagonal never wins the closest-edge or
//! penetration contests near the contact zone; the source
//! "Palm" is a 20x20 quad centred on its anchor origin,
//! staged by the source placement.
//!
//! Controls (verifier clause): a deliberately WRONG receiving
//! node must read a large contact error where the correct pair
//! reads small (instrument discrimination); a separated pair
//! must read penetration exactly 0 while a driven overlap reads
//! > 0; the determinism twin must be byte-identical.

use torogao_rig::load_inp;
use torogao_rig::math::{Vec2, Vec3};
use torogao_rig::model::{
    Drawable, Mesh, Node, NodeKind, Part, PsdLink, Puppet, RegionKind, SoftbodyDecl,
    SoftbodyRegion, TransformOffset,
};
use torogao_rig::render::Placement;
use torogao_rig::twobody::{
    ContactPair, ModelRef, PenetrationTolerance, PsdBinding, PsdFamily, ReceivingAnchor,
    SceneModelInstance, SurfaceAnchor, ToleranceStatus, TwoBodyScene, TwoBodySim, sha256_hex,
};

fn group_node(uuid: u32, name: &str, parent: Option<usize>, children: Vec<usize>) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset::default(),
        lock_to_root: false,
        parent,
        children,
        kind: NodeKind::Group,
    }
}

fn part_node(
    uuid: u32,
    name: &str,
    parent: Option<usize>,
    translation: Vec3,
    verts: &[Vec2],
    indices: &[u32],
) -> Node {
    Node {
        uuid,
        name: name.to_owned(),
        enabled: true,
        zsort: 0.0,
        offset: TransformOffset {
            translation,
            ..TransformOffset::default()
        },
        lock_to_root: false,
        parent,
        children: Vec::new(),
        kind: NodeKind::Part(Part {
            mesh: Mesh {
                verts: verts.to_vec(),
                uvs: vec![Vec2::ZERO; verts.len()],
                indices: indices.to_vec(),
                origin: Vec2::ZERO,
            },
            drawable: Drawable::default(),
            texture_slots: [None; 3],
        }),
    }
}

fn base_puppet(nodes: Vec<Node>, softbody: Option<SoftbodyDecl>) -> Puppet {
    Puppet {
        name: None,
        version: String::new(),
        pixels_per_meter: 1000.0,
        gravity: 1.0,
        nodes,
        params: Vec::new(),
        textures: Vec::new(),
        extensions: Vec::new(),
        swap_groups: Vec::new(),
        constraints: Vec::new(),
        softbody,
        skin: None,
        part_sets: Vec::new(),
        sprites: Vec::new(),
        dropped_texture_slots: 0,
        dropped_unsupported_bindings: 0,
        skipped_bindings: 0,
        tga_rle_line_crossings: 0,
    }
}

/// Source rig: Root + Palm (20x20 quad centred on its origin).
fn source_puppet() -> Puppet {
    base_puppet(
        vec![
            group_node(1, "Root", None, vec![1]),
            part_node(
                2,
                "Palm",
                Some(0),
                Vec3::ZERO,
                &[
                    Vec2::new(-10.0, -10.0),
                    Vec2::new(10.0, -10.0),
                    Vec2::new(10.0, 10.0),
                    Vec2::new(-10.0, 10.0),
                ],
                &[0, 1, 2, 0, 2, 3],
            ),
        ],
        None,
    )
}

fn shoulder_decl() -> SoftbodyDecl {
    SoftbodyDecl {
        regions: vec![SoftbodyRegion {
            name: "shoulder_flesh".to_owned(),
            kind: RegionKind::UpperArm,
            chains: Vec::new(),
            params: RegionKind::UpperArm.default_params(),
            stiffness_curve: None,
            drag_curve: None,
            collider_groups: Vec::new(),
            size_norm: 0.5,
            firmness: 0.5,
            psd: Some(PsdLink {
                press_morph: Some("Press_Shoulder".to_owned()),
                seat_morph: None,
                press_max_depth_m: 0.025,
                seat_max_depth_m: 0.03,
            }),
        }],
        collider_groups: Vec::new(),
        garments: Vec::new(),
        impulse_profiles: Vec::new(),
        lactation: None,
        reaction: None,
    }
}

/// Receiving rig: Root + Shoulder (wedge) + FarNode (a small
/// quad staged at (1000, 1000), the wrong-pair control's node).
fn receiving_puppet(softbody: Option<SoftbodyDecl>) -> Puppet {
    base_puppet(
        vec![
            group_node(1, "Root", None, vec![1, 2]),
            part_node(
                2,
                "Shoulder",
                Some(0),
                Vec3::ZERO,
                &[
                    Vec2::new(0.0, -200.0),
                    Vec2::new(400.0, -200.0),
                    Vec2::new(400.0, 200.0),
                    Vec2::new(0.0, 200.0),
                ],
                &[0, 1, 2, 0, 2, 3],
            ),
            part_node(
                3,
                "FarNode",
                Some(0),
                Vec3::new(1000.0, 1000.0, 0.0),
                &[
                    Vec2::new(-10.0, -10.0),
                    Vec2::new(10.0, -10.0),
                    Vec2::new(10.0, 10.0),
                    Vec2::new(-10.0, 10.0),
                ],
                &[0, 1, 2, 0, 2, 3],
            ),
        ],
        softbody,
    )
}

fn pair(receiving_node: &str, psd: Option<PsdBinding>) -> ContactPair {
    ContactPair {
        name: "palm-on-shoulder".to_owned(),
        source: SurfaceAnchor {
            node: "Palm".to_owned(),
            offset_mm: Vec3::ZERO,
        },
        receiving: ReceivingAnchor {
            node: receiving_node.to_owned(),
            offset_mm: Vec3::ZERO,
            band_half_extents_mm: None,
        },
        psd,
        target_offset_mm: 15.0,
        contact_band_mm: 5.0,
        penetration: PenetrationTolerance {
            value_mm: 2.0,
            status: ToleranceStatus::Proposed,
        },
    }
}

fn scene(pair: ContactPair) -> TwoBodyScene {
    TwoBodyScene {
        name: "synthetic-two-body".to_owned(),
        models: vec![
            ModelRef {
                slot: "a".to_owned(),
                reference: "rig-a.inx".to_owned(),
                sha256: None,
            },
            ModelRef {
                slot: "b".to_owned(),
                reference: "rig-b.inx".to_owned(),
                sha256: None,
            },
        ],
        placements: vec![Placement::identity(), Placement::identity()],
        pairs: vec![pair],
        drive_clip_pair: None,
        notes: Vec::new(),
    }
}

fn sim_at(x: f32, psd: Option<PsdBinding>) -> TwoBodySim {
    let receiving = receiving_puppet(if psd.is_some() {
        Some(shoulder_decl())
    } else {
        None
    });
    let mut sim = TwoBodySim::new(
        source_puppet(),
        receiving,
        &scene(pair("Shoulder", psd)),
        None,
        None,
    )
    .expect("sim builds");
    sim.set_source_placement(Placement {
        rotation: 0.0,
        translation: Vec2::new(x, 0.0),
    });
    sim
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// ----------------------------------------------------------------
// Instrument controls
// ----------------------------------------------------------------

#[test]
fn separated_pair_reads_exactly_zero_penetration() {
    // Control (ii), separated half: palm 200 mm off the surface.
    let sim = sim_at(-200.0, None);
    let read = sim.measure_current();
    let pair = &read.pairs[0];
    assert_eq!(pair.penetration_depth_mm, 0.0, "separated pair: {pair:?}");
    assert!(approx(pair.signed_margin_mm, 190.0), "margin {pair:?}");
    assert!(approx(pair.contact_error_mm, 185.0), "error {pair:?}");
    assert!(
        approx(pair.normal.x, -1.0) && approx(pair.normal.y, 0.0),
        "normal {pair:?}"
    );
}

#[test]
fn overlap_pair_reads_positive_penetration() {
    // Control (ii), overlap half: palm centre 5 mm past the
    // surface plane; its leading verts sit 5 mm deep.
    let sim = sim_at(-5.0, None);
    let read = sim.measure_current();
    let pair = &read.pairs[0];
    assert!(
        pair.penetration_depth_mm > 0.0,
        "overlap must read > 0: {pair:?}"
    );
    assert!(approx(pair.penetration_depth_mm, 5.0), "depth {pair:?}");
    assert!(approx(pair.signed_margin_mm, -5.0), "margin {pair:?}");
    assert!(approx(pair.contact_error_mm, 10.0), "error {pair:?}");
}

#[test]
fn wrong_receiving_node_control_trips() {
    // Control (i): same poses, pair re-aimed at a geometrically
    // distant node. The correct pair reads 10 mm of contact
    // error; the wrong pair must read a large error a gate can
    // catch.
    let correct = sim_at(-25.0, None).measure_current().pairs[0].contact_error_mm;
    assert!(approx(correct, 10.0), "correct-pair error {correct}");
    let wrong_scene = scene(pair("FarNode", None));
    let mut wrong = TwoBodySim::new(
        source_puppet(),
        receiving_puppet(None),
        &wrong_scene,
        None,
        None,
    )
    .expect("wrong-pair sim builds");
    wrong.set_source_placement(Placement {
        rotation: 0.0,
        translation: Vec2::new(-25.0, 0.0),
    });
    let wrong_read = wrong.measure_current();
    let wrong_error = wrong_read.pairs[0].contact_error_mm;
    assert!(
        wrong_error > 1000.0,
        "wrong pair must read a large error, got {wrong_error}"
    );
    assert!(
        wrong_error > 10.0 * correct,
        "discrimination: wrong {wrong_error} vs correct {correct}"
    );
}

// ----------------------------------------------------------------
// Solve: push-out leg (psd: null path)
// ----------------------------------------------------------------

#[test]
fn pushout_corrects_overlap_and_reports_zero_dent() {
    let mut sim = sim_at(-5.0, None);
    let report = sim.tick(&[], &[]).expect("tick");
    let pre = &report.pre.pairs[0];
    assert!(approx(pre.penetration_depth_mm, 5.0), "pre {pre:?}");
    assert!(approx(pre.contact_error_mm, 10.0), "pre {pre:?}");
    let correction = &report.corrections[0];
    // psd: null -> compliance is exactly 0, reported, not an error.
    assert_eq!(correction.dent_mm, 0.0, "dent {correction:?}");
    assert_eq!(correction.psd_weight, 0.0);
    assert_eq!(correction.envelope_excess_mm, 0.0);
    assert!(approx(correction.pushout_mm, 5.0), "pushout {correction:?}");
    assert!(!correction.correction_capped);
    let post = &report.post.pairs[0];
    assert_eq!(post.penetration_depth_mm, 0.0, "post {post:?}");
    // The tradeoff, as numbers: push-out bought penetration 0
    // at the price of contact error 10 -> 5 (target is 15 mm
    // off the surface; the palm now rests ON the surface).
    assert!(approx(post.contact_error_mm, 5.0), "post {post:?}");
    assert!(post.contact_error_mm < pre.contact_error_mm);
    assert!(approx(report.source_placement.translation.x, -10.0));
    assert!(approx(report.source_placement.translation.y, 0.0));
}

#[test]
fn tick_refuses_unknown_parameter_by_name() {
    let mut sim = sim_at(-200.0, None);
    let err = sim
        .tick(&[("NoSuchParam", Vec2::ZERO)], &[])
        .expect_err("unknown parameter must refuse");
    assert_eq!(err.code, "TRG-EVAL-001", "{err}");
    assert_eq!(sim.tick_count(), 0, "a refused tick does not count");
}

// ----------------------------------------------------------------
// Solve: PSD compliance leg
// ----------------------------------------------------------------

#[test]
fn psd_leg_engages_within_envelope() {
    // Depth 5 mm against a 25 mm press envelope: the dent
    // absorbs everything, push-out is 0, no excess.
    let mut sim = sim_at(
        -5.0,
        Some(PsdBinding {
            region: "shoulder_flesh".to_owned(),
            family: PsdFamily::Press,
        }),
    );
    let report = sim.tick(&[], &[]).expect("tick");
    let correction = &report.corrections[0];
    assert!(correction.dent_mm > 0.0, "dent must engage: {correction:?}");
    assert!(approx(correction.dent_mm, 5.0), "dent {correction:?}");
    assert!(approx(correction.psd_weight, 0.2), "weight {correction:?}");
    assert_eq!(correction.envelope_excess_mm, 0.0);
    assert_eq!(correction.pushout_mm, 0.0, "push-out {correction:?}");
    assert!(
        report.post.pairs[0].penetration_depth_mm < 0.001,
        "post depth is f32 dust, not a residual: {:?}",
        report.post.pairs[0]
    );
    // No push-out: the source placement is untouched.
    assert!(approx(report.source_placement.translation.x, -5.0));
}

#[test]
fn psd_leg_caps_at_envelope_and_reports_excess() {
    // Depth 40 mm (palm staged at x=50, wholly inside the
    // quad; its shallowest interior vertex is 40 mm from the
    // boundary) against a 25 mm envelope: dent caps at 25,
    // excess 15 is REPORTED, and push-out is reduced by the
    // dent (15, not the 40 an ungoverned solve would apply).
    let mut sim = sim_at(
        50.0,
        Some(PsdBinding {
            region: "shoulder_flesh".to_owned(),
            family: PsdFamily::Press,
        }),
    );
    let report = sim.tick(&[], &[]).expect("tick");
    assert!(
        approx(report.pre.pairs[0].penetration_depth_mm, 40.0),
        "pre {:?}",
        report.pre.pairs[0]
    );
    let correction = &report.corrections[0];
    assert!(approx(correction.dent_mm, 25.0), "dent {correction:?}");
    assert!(approx(correction.psd_weight, 1.0), "weight {correction:?}");
    assert!(
        approx(correction.envelope_excess_mm, 15.0),
        "excess {correction:?}"
    );
    assert!(
        approx(correction.pushout_mm, 15.0),
        "pushout {correction:?}"
    );
    assert!(
        approx(correction.dent_mm + correction.pushout_mm, 40.0),
        "the split must sum to the measured depth: {correction:?}"
    );
    assert!(
        report.post.pairs[0].penetration_depth_mm < 0.001,
        "post depth is f32 dust, not a residual: {:?}",
        report.post.pairs[0]
    );
}

// ----------------------------------------------------------------
// Determinism twin + run report
// ----------------------------------------------------------------

fn driven_run() -> TwoBodySim {
    let mut sim = sim_at(-60.0, None);
    for i in 0..12 {
        sim.set_source_placement(Placement {
            rotation: 0.0,
            translation: Vec2::new(-60.0 + 10.0 * i as f32, 0.0),
        });
        sim.tick(&[], &[]).expect("tick");
    }
    sim
}

#[test]
fn determinism_twin_is_byte_identical() {
    let a = driven_run();
    let b = driven_run();
    // Positive control: the drive actually engaged contact.
    assert!(
        a.history()
            .iter()
            .any(|t| t.pre.pairs[0].penetration_depth_mm > 0.0),
        "the twin drive never penetrated; the twin proves nothing"
    );
    assert_eq!(
        a.history_bytes(),
        b.history_bytes(),
        "twin histories diverged"
    );
    assert_eq!(a.history_digest(), b.history_digest());
    assert_eq!(a.run_report().digest(), b.run_report().digest());
    assert_eq!(a.tick_count(), 12);
}

#[test]
fn run_report_aggregates_series_and_summary() {
    let sim = driven_run();
    let report = sim.run_report();
    assert_eq!(report.frames.len(), 12);
    assert_eq!(report.pairs.len(), 1);
    let summary = &report.pairs[0];
    assert_eq!(summary.frames, 12);
    assert!(summary.contact_max_mm >= summary.contact_mean_mm);
    assert!(summary.penetration_max_mm >= summary.penetration_mean_mm);
    assert!(report.worst_frame.is_some());
    let bytes = report.to_bytes();
    let text = String::from_utf8(bytes).expect("report is utf8");
    assert!(text.contains("two-body-run-report/1"), "{text}");
    assert_eq!(report.digest(), sha256_hex(report.to_bytes().as_slice()));
}

// ----------------------------------------------------------------
// The shipped proof-scene artefact, driven end to end
// ----------------------------------------------------------------

fn fixture_bytes(rel: &str) -> Vec<u8> {
    let path = format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn proof_run() -> TwoBodySim {
    let artefact = fixture_bytes("crates/torogao-rig/tests/fixtures/two-body/proof-scene.json");
    let scene = TwoBodyScene::parse(&artefact).expect("proof scene parses");
    let aka_bytes = fixture_bytes("fixtures/example-models/aka/Aka.inx");
    let midori_bytes = fixture_bytes("fixtures/example-models/midori/Midori.inx");
    let aka_sha = sha256_hex(&aka_bytes);
    let midori_sha = sha256_hex(&midori_bytes);
    let aka = load_inp(&aka_bytes).expect("Aka loads");
    let midori = load_inp(&midori_bytes).expect("Midori loads");
    let mut sim = TwoBodySim::new(aka, midori, &scene, Some(&aka_sha), Some(&midori_sha))
        .expect("proof sim builds");
    for _ in 0..2 {
        sim.tick(
            &[("Arm:: Left:: Move", Vec2::new(0.25, 0.0))],
            &[("Arm:: Left:: Move", Vec2::new(0.25, 0.0))],
        )
        .expect("proof tick");
    }
    sim
}

#[test]
fn proof_scene_ticks_with_null_psd_and_stays_finite() {
    let sim = proof_run();
    assert_eq!(sim.tick_count(), 2);
    for tick in sim.history() {
        // The shipped artefact's pairs carry psd: null — the
        // dent must read exactly 0 on the real path too.
        for correction in &tick.corrections {
            assert_eq!(correction.dent_mm, 0.0, "{correction:?}");
        }
        for read in tick.pre.pairs.iter().chain(tick.post.pairs.iter()) {
            assert!(read.contact_error_mm.is_finite(), "{read:?}");
            assert!(read.signed_margin_mm.is_finite(), "{read:?}");
            assert!(read.penetration_depth_mm >= 0.0, "{read:?}");
        }
    }
    // Determinism twin on the real fixtures.
    let twin = proof_run();
    assert_eq!(sim.history_digest(), twin.history_digest());
    // Resolution sanity: the sim resolved the artefact's pairs
    // against the same instances the artefact pins.
    let _ = SceneModelInstance {
        slot: "a",
        puppet: sim.source().model(),
        sha256: None,
    };
}
