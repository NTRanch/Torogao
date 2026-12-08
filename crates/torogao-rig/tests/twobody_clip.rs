//! Integration gates for the two-body clip pair (piece 5a) and
//! the runtime contact gate (piece 5b), runtime two-body lane C,
//! plus the proof-configuration re-run against the shipped
//! proof-scene artefact.
//!
//! Synthetic puppets follow the lane-B geometry of record
//! (`pixels_per_meter = 1000`, 1 unit = 1 mm): the receiving
//! "Shoulder" is a 400x400 quad whose x=0 edge is the contact
//! surface, so a palm centred at (-15, 0) sits exactly on the
//! pair's contact target (receiving point + normal * 15 mm)
//! with zero penetration.
//!
//! Controls (verifier clause): the deliberately WRONG receiving
//! node from lane B's control must FAIL the gate; a separated
//! (no-contact) clip pair must FAIL the contact criterion; a
//! driven overlap must FAIL the penetration criterion on the
//! before-read. A gate that passes everything is not a gate.
//!
//! The re-run is a re-run of the proof's CONFIGURATION in the
//! runtime's own model space and instrument (Aka -> Midori
//! substitutes, named in the artefact) — never a replay of the
//! Blender channel data, which cannot drive the INP evaluator
//! (lane A verdict).

use torogao_rig::load_inp;
use torogao_rig::math::{Vec2, Vec3};
use torogao_rig::model::{Drawable, Mesh, Node, NodeKind, Part, Puppet, TransformOffset};
use torogao_rig::render::Placement;
use torogao_rig::twobody::{
    ContactPair, GateStatus, ModelRef, PenetrationTolerance, ReceivingAnchor, RunReport,
    SurfaceAnchor, ToleranceStatus, TwoBodyClipPair, TwoBodyScene, TwoBodySim, contact_gate,
    sha256_hex,
};

// ----------------------------------------------------------------
// Synthetic puppets (lane-B geometry of record)
// ----------------------------------------------------------------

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

fn base_puppet(nodes: Vec<Node>) -> Puppet {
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

fn source_puppet() -> Puppet {
    base_puppet(vec![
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
    ])
}

fn receiving_puppet() -> Puppet {
    base_puppet(vec![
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
    ])
}

fn pair(receiving_node: &str, status: ToleranceStatus) -> ContactPair {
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
        psd: None,
        target_offset_mm: 15.0,
        contact_band_mm: 5.0,
        penetration: PenetrationTolerance {
            value_mm: 2.0,
            status,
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

fn sim_for(scene: &TwoBodyScene) -> TwoBodySim {
    TwoBodySim::new(source_puppet(), receiving_puppet(), scene, None, None).expect("sim builds")
}

fn clip_at(x: f32, ticks: usize) -> TwoBodyClipPair {
    TwoBodyClipPair {
        name: "synthetic-clip".to_owned(),
        source_track: vec![Vec::new(); ticks],
        receiving_track: vec![Vec::new(); ticks],
        source_placements: Some(vec![
            Some(Placement {
                rotation: 0.0,
                translation: Vec2::new(x, 0.0),
            });
            ticks
        ]),
    }
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() < tol
}

// ----------------------------------------------------------------
// Piece 5a: clip-pair format
// ----------------------------------------------------------------

fn sample_clip() -> TwoBodyClipPair {
    TwoBodyClipPair {
        name: "sample".to_owned(),
        source_track: vec![
            vec![("Arm:: Left:: Move".to_owned(), Vec2::new(0.25, 0.0))],
            Vec::new(),
        ],
        receiving_track: vec![
            Vec::new(),
            vec![("Body:: X:: Move".to_owned(), Vec2::new(-0.04, 0.0))],
        ],
        source_placements: Some(vec![
            Some(Placement {
                rotation: -3.0783608,
                translation: Vec2::new(-4.4119606, 27.337624),
            }),
            None,
        ]),
    }
}

#[test]
fn clip_pair_round_trip_byte_identical() {
    let clip = sample_clip();
    let bytes = clip.to_bytes();
    let parsed = TwoBodyClipPair::parse(&bytes).expect("clip parses");
    assert_eq!(parsed, clip);
    assert_eq!(
        parsed.to_bytes(),
        bytes,
        "save->load->save must be byte-identical"
    );
    assert_eq!(clip.content_hash(), sha256_hex(&bytes));
    let text = String::from_utf8(bytes).expect("clip is utf8");
    assert!(text.contains("two-body-clip-pair/1"), "{text}");
    assert!(text.contains("\"step_rate_hz\": 60"), "{text}");
}

#[test]
fn clip_pair_refuses_version_and_rate() {
    let bytes = sample_clip().to_bytes();
    let text = String::from_utf8(bytes).unwrap();
    let wrong_version = text.replace("two-body-clip-pair/1", "two-body-clip-pair/2");
    let err = TwoBodyClipPair::parse(wrong_version.as_bytes()).expect_err("version must refuse");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
    let wrong_rate = text.replace("\"step_rate_hz\": 60", "\"step_rate_hz\": 24");
    let err = TwoBodyClipPair::parse(wrong_rate.as_bytes()).expect_err("rate must refuse");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
}

#[test]
fn clip_pair_refuses_track_length_mismatch() {
    // Declared tick count disagrees with a track.
    let mut clip = sample_clip();
    clip.source_track.pop();
    let err = TwoBodyClipPair::parse(&clip.to_bytes()).expect_err("short source track refuses");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
    assert!(err.message.contains("track-length mismatch"), "{err}");
    // The two rigs' tracks disagree with each other.
    let mut clip = sample_clip();
    clip.receiving_track.pop();
    // (to_bytes derives `ticks` from the source track, so the
    // receiving track is now short against the declared count.)
    let err = TwoBodyClipPair::parse(&clip.to_bytes()).expect_err("short receiving track refuses");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
    // Placement track short against the declared count.
    let text = String::from_utf8(sample_clip().to_bytes()).unwrap();
    let short = text.replace(
        "    {\"translation\": [-4.4119606, 27.337624], \"rotation\": -3.0783608},\n    null\n",
        "    {\"translation\": [-4.4119606, 27.337624], \"rotation\": -3.0783608}\n",
    );
    assert_ne!(short, text, "the replacement must have applied");
    let err = TwoBodyClipPair::parse(short.as_bytes()).expect_err("short placements refuse");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
}

#[test]
fn clip_pair_refuses_unknown_structure() {
    // A parameter entry that is not a [name, [x, y]] pair.
    let bad = br#"{
  "format": "two-body-clip-pair/1",
  "name": "bad",
  "step_rate_hz": 60,
  "ticks": 1,
  "source_track": [[{"name": "Arm:: Left:: Move"}]],
  "receiving_track": [[]],
  "source_placements": null
}
"#;
    let err = TwoBodyClipPair::parse(bad).expect_err("object param entry refuses");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
    // A track that is not an array of ticks.
    let bad = br#"{
  "format": "two-body-clip-pair/1",
  "name": "bad",
  "step_rate_hz": 60,
  "ticks": 1,
  "source_track": {"tick0": []},
  "receiving_track": [[]],
  "source_placements": null
}
"#;
    let err = TwoBodyClipPair::parse(bad).expect_err("object track refuses");
    assert_eq!(err.code, "TRG-TWB-001", "{err}");
}

#[test]
fn clip_pair_refuses_duplicate_param_and_non_finite() {
    let dup = TwoBodyClipPair {
        name: "dup".to_owned(),
        source_track: vec![vec![
            ("Arm:: Left:: Move".to_owned(), Vec2::new(0.1, 0.0)),
            ("Arm:: Left:: Move".to_owned(), Vec2::new(0.2, 0.0)),
        ]],
        receiving_track: vec![Vec::new()],
        source_placements: None,
    };
    let err = TwoBodyClipPair::parse(&dup.to_bytes()).expect_err("duplicate param refuses");
    assert_eq!(err.code, "TRG-TWB-003", "{err}");
    // 1e300 is finite in f64 but overflows f32 to +inf -> the
    // semantic finite check refuses. (A literal beyond f64
    // range, e.g. 1e999, is refused earlier as invalid JSON,
    // TRG-TWB-001.)
    let bad = br#"{
  "format": "two-body-clip-pair/1",
  "name": "bad",
  "step_rate_hz": 60,
  "ticks": 1,
  "source_track": [[["Arm:: Left:: Move", [1e300, 0]]]],
  "receiving_track": [[]],
  "source_placements": null
}
"#;
    let err = TwoBodyClipPair::parse(bad).expect_err("non-finite value refuses");
    assert_eq!(err.code, "TRG-TWB-003", "{err}");
}

#[test]
fn loader_plays_synthetic_clip_and_twins() {
    let sc = scene(pair("Shoulder", ToleranceStatus::Proposed));
    let clip = TwoBodyClipPair {
        name: "approach".to_owned(),
        source_track: vec![Vec::new(); 4],
        receiving_track: vec![Vec::new(); 4],
        source_placements: Some(
            [-60.0, -45.0, -30.0, -15.0]
                .iter()
                .map(|x| {
                    Some(Placement {
                        rotation: 0.0,
                        translation: Vec2::new(*x, 0.0),
                    })
                })
                .collect(),
        ),
    };
    let mut a = sim_for(&sc);
    let reports = clip.play(&mut a).expect("clip plays");
    assert_eq!(reports.len(), 4);
    assert_eq!(a.tick_count(), 4);
    // The final tick rests exactly on the contact target.
    let last = &reports[3];
    assert!(approx(last.post.pairs[0].contact_error_mm, 0.0), "{last:?}");
    assert_eq!(last.post.pairs[0].penetration_depth_mm, 0.0);
    // Determinism twin: a fresh sim playing the same clip is
    // byte-identical.
    let mut b = sim_for(&sc);
    clip.play(&mut b).expect("twin plays");
    assert_eq!(a.history_bytes(), b.history_bytes());
    assert_eq!(a.history_digest(), b.history_digest());
}

// ----------------------------------------------------------------
// Piece 5b: runtime contact gate
// ----------------------------------------------------------------

#[test]
fn gate_passes_held_contact_as_pass_against_proposed() {
    // Palm resting exactly on the target for 3 ticks: contact
    // 0 / 0, penetration 0. The scene's tolerance is PROPOSED,
    // so the verdict must be PASS-AGAINST-PROPOSED, never a
    // ratified PASS.
    let sc = scene(pair("Shoulder", ToleranceStatus::Proposed));
    let mut sim = sim_for(&sc);
    clip_at(-15.0, 3).play(&mut sim).expect("clip plays");
    let gate = contact_gate(&sim.run_report(), &sc);
    assert_eq!(gate.status, GateStatus::PassAgainstProposed);
    assert_eq!(gate.status.as_str(), "PASS-AGAINST-PROPOSED");
    let pair_gate = &gate.pairs[0];
    assert!(pair_gate.passed, "{pair_gate:?}");
    assert!(pair_gate.contact_mean_ok && pair_gate.contact_max_ok && pair_gate.penetration_ok);
    assert_eq!(pair_gate.penetration_status, ToleranceStatus::Proposed);
    assert!(approx(pair_gate.penetration_limit_mm, 2.0));
    // The same run against a RATIFIED tolerance is a plain PASS.
    let sc_ratified = scene(pair("Shoulder", ToleranceStatus::Ratified));
    let gate = contact_gate(&sim.run_report(), &sc_ratified);
    assert_eq!(gate.status, GateStatus::Pass);
}

#[test]
fn gate_wrong_pair_control_fails() {
    // Planted-error control (lane B's deliberately wrong pair):
    // same pose, pair re-aimed at FarNode staged at (1000, 1000).
    // The gate must FAIL it on the contact criteria.
    let sc = scene(pair("FarNode", ToleranceStatus::Proposed));
    let mut sim = sim_for(&sc);
    clip_at(-25.0, 2).play(&mut sim).expect("clip plays");
    let gate = contact_gate(&sim.run_report(), &sc);
    assert_eq!(gate.status, GateStatus::Fail);
    let pair_gate = &gate.pairs[0];
    assert!(!pair_gate.passed, "{pair_gate:?}");
    assert!(!pair_gate.contact_mean_ok, "{pair_gate:?}");
    assert!(!pair_gate.contact_max_ok, "{pair_gate:?}");
    assert!(pair_gate.contact_max_mm > 1000.0, "{pair_gate:?}");
}

#[test]
fn gate_separated_clip_pair_fails_contact_criterion() {
    // Planted-error control: a separated (no-contact) clip pair
    // — palm 200 mm off the surface — must FAIL the contact
    // criterion while passing penetration (nothing to penetrate).
    let sc = scene(pair("Shoulder", ToleranceStatus::Proposed));
    let mut sim = sim_for(&sc);
    clip_at(-200.0, 3).play(&mut sim).expect("clip plays");
    let gate = contact_gate(&sim.run_report(), &sc);
    assert_eq!(gate.status, GateStatus::Fail);
    let pair_gate = &gate.pairs[0];
    assert!(!pair_gate.contact_mean_ok, "{pair_gate:?}");
    assert!(!pair_gate.contact_max_ok, "{pair_gate:?}");
    assert!(pair_gate.penetration_ok, "{pair_gate:?}");
    assert!(approx(pair_gate.contact_mean_mm, 185.0), "{pair_gate:?}");
}

#[test]
fn gate_penetration_control_fails_on_before_read() {
    // Planted-error control: palm centre 5 mm past the surface
    // plane reads 5 mm of penetration on the before-read
    // (solve-OFF series) — over the 2 mm proposed tolerance.
    let sc = scene(pair("Shoulder", ToleranceStatus::Proposed));
    let mut sim = sim_for(&sc);
    let reports = clip_at(-5.0, 1).play(&mut sim).expect("clip plays");
    let before = RunReport::from_frames(reports.iter().map(|r| r.pre.clone()).collect());
    assert!(approx(before.penetration_max_mm, 5.0), "{before:?}");
    let gate = contact_gate(&before, &sc);
    assert_eq!(gate.status, GateStatus::Fail);
    assert!(!gate.pairs[0].penetration_ok, "{:?}", gate.pairs[0]);
    assert_eq!(gate.pairs[0].worst_penetration_frame, Some(0));
}

// ----------------------------------------------------------------
// The proof-configuration re-run (72 ticks, Aka -> Midori)
// ----------------------------------------------------------------

fn fixture_bytes(rel: &str) -> Vec<u8> {
    let path = format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn proof_sim(scene: &TwoBodyScene) -> TwoBodySim {
    let aka_bytes = fixture_bytes("fixtures/example-models/aka/Aka.inx");
    let midori_bytes = fixture_bytes("fixtures/example-models/midori/Midori.inx");
    TwoBodySim::new(
        load_inp(&aka_bytes).expect("Aka loads"),
        load_inp(&midori_bytes).expect("Midori loads"),
        scene,
        Some(&sha256_hex(&aka_bytes)),
        Some(&sha256_hex(&midori_bytes)),
    )
    .expect("proof sim builds")
}

/// Re-derive the staging from the puppets' evaluated geometry
/// (hero-review rule 4): rest anchor points and contact targets
/// measured on the artefact's own staging, then the two-point
/// Kabsch rigid fit of source points onto targets.
fn derive_fit(scene: &TwoBodyScene) -> (f32, Vec2) {
    let mut sim = proof_sim(scene);
    let rep = sim.tick(&[], &[]).expect("rest tick");
    let s: Vec<Vec2> = rep.pre.pairs.iter().map(|p| p.source_point_mm).collect();
    let t: Vec<Vec2> = rep.pre.pairs.iter().map(|p| p.target_point_mm).collect();
    let sc = Vec2::new((s[0].x + s[1].x) / 2.0, (s[0].y + s[1].y) / 2.0);
    let tc = Vec2::new((t[0].x + t[1].x) / 2.0, (t[0].y + t[1].y) / 2.0);
    let (mut cross, mut dot) = (0.0f32, 0.0f32);
    for i in 0..2 {
        let a = Vec2::new(s[i].x - sc.x, s[i].y - sc.y);
        let b = Vec2::new(t[i].x - tc.x, t[i].y - tc.y);
        cross += a.x * b.y - a.y * b.x;
        dot += a.x * b.x + a.y * b.y;
    }
    let theta = cross.atan2(dot);
    let (sin, cos) = theta.sin_cos();
    let rsc = Vec2::new(cos * sc.x - sin * sc.y, sin * sc.x + cos * sc.y);
    (theta, Vec2::new(tc.x - rsc.x, tc.y - rsc.y))
}

#[test]
fn proof_configuration_rerun_72_ticks() {
    let scene_bytes = fixture_bytes("crates/torogao-rig/tests/fixtures/two-body/proof-scene.json");
    let scene = TwoBodyScene::parse(&scene_bytes).expect("proof scene parses");
    let clip_bytes =
        fixture_bytes("crates/torogao-rig/tests/fixtures/two-body/proof-clip-pair.json");
    let clip = TwoBodyClipPair::parse(&clip_bytes).expect("proof clip parses");
    // The frozen clip is the canonical serialization of itself.
    assert_eq!(clip.to_bytes(), clip_bytes);
    assert_eq!(
        clip.content_hash(),
        "eb64f532bb5391ba95275370c9fcc8d12343ed1097bc1927758edb3aae86b78e"
    );
    assert_eq!(clip.tick_count(), 72);

    // Staging derivation check: the clip's tick-0 placement is
    // the re-derived Kabsch fit (sway is sin(0) = 0 at tick 0).
    let (theta, tr) = derive_fit(&scene);
    let staged =
        clip.source_placements.as_ref().expect("placement track")[0].expect("tick 0 staged");
    assert!(
        near(staged.rotation, theta, 1e-4),
        "rotation {staged:?} vs {theta}"
    );
    assert!(
        near(staged.translation.x, tr.x, 0.01),
        "tr {staged:?} vs {tr:?}"
    );
    assert!(
        near(staged.translation.y, tr.y, 0.01),
        "tr {staged:?} vs {tr:?}"
    );

    // Play the re-run twice (determinism twin).
    let mut sim = proof_sim(&scene);
    let reports = clip.play(&mut sim).expect("re-run plays");
    assert_eq!(reports.len(), 72);
    let mut twin = proof_sim(&scene);
    clip.play(&mut twin).expect("twin plays");
    assert_eq!(sim.history_digest(), twin.history_digest());

    // Before-read (solve OFF view: each tick's pre read, taken
    // at the staged placement) and after-read (post series).
    let before = RunReport::from_frames(reports.iter().map(|r| r.pre.clone()).collect());
    let after = sim.run_report();
    println!(
        "PRE  agg contact mean {:.4} max {:.4} | pen mean {:.4} max {:.4} | worst {:?}",
        before.contact_mean_mm,
        before.contact_max_mm,
        before.penetration_mean_mm,
        before.penetration_max_mm,
        before.worst_frame
    );
    println!(
        "POST agg contact mean {:.4} max {:.4} | pen mean {:.4} max {:.4} | worst {:?}",
        after.contact_mean_mm,
        after.contact_max_mm,
        after.penetration_mean_mm,
        after.penetration_max_mm,
        after.worst_frame
    );

    // Measured aggregates (STAGE-C record; tolerances are for
    // print-rounding safety — the twin above is the exact gate).
    assert!(near(before.contact_mean_mm, 392.64, 1.0), "{before:?}");
    assert!(near(before.contact_max_mm, 394.29, 1.0), "{before:?}");
    assert!(near(before.penetration_mean_mm, 67.17, 1.0), "{before:?}");
    assert!(near(before.penetration_max_mm, 70.34, 1.0), "{before:?}");
    assert_eq!(before.worst_frame, Some(0));
    assert!(near(after.contact_mean_mm, 398.44, 1.0), "{after:?}");
    assert!(near(after.contact_max_mm, 435.95, 1.0), "{after:?}");
    assert!(near(after.penetration_mean_mm, 48.65, 1.0), "{after:?}");
    assert!(near(after.penetration_max_mm, 76.75, 1.0), "{after:?}");
    assert_eq!(after.worst_frame, Some(17));

    // Correction split: psd is null on this scene, so the dent
    // is exactly 0 on every tick, and every pair's push-out is
    // capped every tick (144 = 72 ticks x 2 pairs).
    let mut capped = 0usize;
    for report in &reports {
        for correction in &report.corrections {
            assert_eq!(correction.dent_mm, 0.0, "{correction:?}");
            assert_eq!(correction.psd_weight, 0.0);
            if correction.correction_capped {
                capped += 1;
            }
        }
    }
    assert_eq!(capped, 144);

    // Gate verdicts, reported honestly: FAIL on both runs, on
    // every criterion, for both pairs. The substitutes' hand
    // span (1806 mm) cannot meet the shoulder target span
    // (991 mm) under any rigid staging — the fit's residual
    // floor is ~407 mm per pair (STAGE-C derivation).
    for (label, report) in [("before", &before), ("after", &after)] {
        let gate = contact_gate(report, &scene);
        assert_eq!(gate.status, GateStatus::Fail, "{label}: {gate:?}");
        for pair_gate in &gate.pairs {
            assert!(!pair_gate.contact_mean_ok, "{label}: {pair_gate:?}");
            assert!(!pair_gate.contact_max_ok, "{label}: {pair_gate:?}");
            assert!(!pair_gate.penetration_ok, "{label}: {pair_gate:?}");
            assert_eq!(pair_gate.penetration_status, ToleranceStatus::Ratified);
        }
    }
}
