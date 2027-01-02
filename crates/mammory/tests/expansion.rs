//! Expansion gate (programme openoppai-adapt-20270101,
//! Phase 6): the 2D lab, the gesture recognizers, and the
//! estate compatibility surface. Oracle parity for physics /
//! gesture / render against the source crate is proven by the
//! p-stack-2 harness in the programme seat (records/
//! PHASE6-EXPANSION.md); these tests pin the contracts in the
//! crate's own suite.

use mammory::compat::{
    AuthoringParams, JiggleSet, MammoryTake, MotionFrame, MotionTracker, V3, ache_pattern_document,
    ache_pattern_documents, apply_offsets, ardor_authoring_document, jiggle_set_for_model,
    mammory_from_ardor_document, record_take, region_weights, simulate_jiggle,
};
use mammory::gesture::{FreehandRecognizer, PinchRecognizer, Point2};
use mammory::physics::{HemisphereMesh, LabConfig, LabPhysics, Side};
use mammory::{AT_REST, BreastSide, Condition, POINTS, SwayError, SwayModel};

const DT: f64 = 1.0 / 60.0;

// ---------------------------------------------------------------------------
// physics
// ---------------------------------------------------------------------------

#[test]
fn mesh_is_a_unit_hemisphere_with_unique_edges() {
    let mesh = HemisphereMesh::generate();
    assert!(mesh.points.len() > 7);
    for p in &mesh.points {
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!(
            (len - 1.0).abs() < 1e-12,
            "point off the unit sphere: {p:?}"
        );
        assert!(p[1] >= 0.0, "point below the hemisphere equator: {p:?}");
    }
    let mut keys: Vec<(usize, usize)> = mesh
        .edges
        .iter()
        .map(|&(a, b)| (a.min(b), a.max(b)))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), mesh.edges.len(), "duplicate mesh edges");
    let again = HemisphereMesh::generate();
    assert_eq!(mesh.points, again.points);
    assert_eq!(mesh.edges, again.edges);
}

#[test]
fn lab_config_validation_and_rest_state() {
    assert!(
        LabPhysics::new(LabConfig {
            size: 20.0,
            ..LabConfig::default()
        })
        .is_err()
    );
    let mut sim = LabPhysics::new(LabConfig::default()).unwrap();
    let snap = sim.snapshot();
    assert!(snap.preview);
    assert_eq!(snap.trials, 0);
    // At rest the bulge kernel evaluates to exactly zero.
    for body in sim.bodies() {
        assert_eq!(body.bulge(0.0, 180.0, 0.0, 0.5), 0.0);
        assert_eq!(body.bulge(-0.7, 180.0, 0.0, 0.5), 0.0);
    }
    sim.bounce(Side::Both);
    assert_eq!(sim.snapshot().trials, 1);
    // A bounce settles: the sim eventually reports inactive.
    let mut settled = false;
    for _ in 0..3600 {
        if !sim.step(DT).unwrap() {
            settled = true;
            break;
        }
    }
    assert!(settled, "bounce did not settle within 60 s of steps");
}

#[test]
fn press_contacts_validates_before_mutating() {
    let mut sim = LabPhysics::new(LabConfig::default()).unwrap();
    let before = sim.snapshot();
    let bad = vec![mammory::physics::ContactPoint {
        side: "both".to_owned(),
        u: 0.0,
        force: 0.5,
        speed: 0.5,
    }];
    assert!(sim.press_contacts(&bad, true).is_err());
    assert_eq!(sim.snapshot(), before, "refused press mutated state");
}

// ---------------------------------------------------------------------------
// gesture
// ---------------------------------------------------------------------------

/// Builds a 21-landmark hand in normalized image coordinates
/// from internal-frame positions (the recognizer mirror-
/// corrects x and aspect-corrects y; aspect is 1 in the tests).
fn hand_with(internal: &[(usize, (f64, f64))]) -> Vec<Point2> {
    let mut pts = vec![Point2 { x: 0.5, y: 0.5 }; 21];
    for &(idx, (x, y)) in internal {
        pts[idx] = Point2 { x: 1.0 - x, y };
    }
    pts
}

fn pinch_hand(gap: f64) -> Vec<Point2> {
    hand_with(&[
        (0, (0.50, 0.50)),
        (5, (0.42, 0.50)),
        (17, (0.58, 0.50)),
        (4, (0.46, 0.40)),
        (8, (0.46 + gap, 0.40)),
    ])
}

#[test]
fn pinch_sequence_arms_begins_holds_ends_and_cancels() {
    let mut rec = PinchRecognizer::new();
    // Open hand: ratio 0.625 > 0.52 arms the recognizer.
    let out = rec.sample(Some(&pinch_hand(0.10)), 0.0, 1.0).unwrap();
    assert!(out.tracked);
    assert_eq!(out.action, "none");
    assert!(!out.pinched);
    assert!((out.stage_x - 12.0).abs() < 1e-9);
    // Close: ratio 0.1875 < 0.30 while armed begins the pinch.
    let out = rec.sample(Some(&pinch_hand(0.03)), 50.0, 1.0).unwrap();
    assert_eq!(out.action, "begin");
    assert!(out.pinched);
    assert!(!out.holding);
    // Held past 160 ms: holding engages.
    let out = rec.sample(Some(&pinch_hand(0.03)), 250.0, 1.0).unwrap();
    assert_eq!(out.action, "move");
    assert!(out.holding);
    // Open again: the pinch ends.
    let out = rec.sample(Some(&pinch_hand(0.10)), 300.0, 1.0).unwrap();
    assert_eq!(out.action, "end");
    assert!(!out.pinched);
    // A > 220 ms gap cancels.
    let out = rec.sample(Some(&pinch_hand(0.10)), 600.0, 1.0).unwrap();
    assert_eq!(out.action, "cancel");
    // No hand: untracked, no action.
    let out = rec.sample(None, 610.0, 1.0).unwrap();
    assert!(!out.tracked);
    assert_eq!(out.action, "none");
    // Wrong landmark count is refused.
    assert!(
        rec.sample(Some(&pinch_hand(0.1)[..20]), 620.0, 1.0)
            .is_err()
    );
}

#[test]
fn freehand_press_produces_left_dome_contacts_with_speed() {
    let sim = LabPhysics::new(LabConfig::default()).unwrap();
    let geometry = sim.geometry();
    // Stage-space hand pressing the left dome; converted to
    // normalized image coordinates (x mirrored by the recognizer).
    let stage_hand = |dy: f64| -> Vec<Point2> {
        let mut pts = vec![(320.0, 430.0 + dy); 21];
        pts[0] = (320.0, 430.0 + dy);
        pts[9] = (320.0, 350.0 + dy);
        for (slot, tip) in [
            (4, (260.0, 520.0)),
            (8, (295.0, 545.0)),
            (12, (320.0, 555.0)),
            (16, (345.0, 545.0)),
            (20, (380.0, 520.0)),
        ] {
            pts[slot] = (tip.0, tip.1 + dy);
        }
        pts.iter()
            .map(|&(sx, sy)| Point2 {
                x: 1.0 - sx / 1200.0,
                y: sy / 750.0,
            })
            .collect()
    };
    let mut rec = FreehandRecognizer::new();
    let out = rec.sample(&[stage_hand(0.0)], 0.0, geometry).unwrap();
    assert!(out.visible);
    assert_eq!(out.hands.len(), 1);
    assert!(!out.contacts.is_empty(), "no contacts from a pressing hand");
    assert!(out.contacts.iter().all(|c| c.side == "left"));
    assert!(
        out.contacts
            .iter()
            .all(|c| c.force >= 0.035 && c.force <= 1.0)
    );
    let out = rec.sample(&[stage_hand(15.0)], 33.0, geometry).unwrap();
    assert!(
        out.contacts.iter().any(|c| c.speed > 0.0),
        "second frame carries no approach speed: {:?}",
        out.contacts
    );
    // The contacts feed the lab directly.
    let mut sim = sim;
    sim.press_contacts(&out.contacts, out.visible).unwrap();
    for _ in 0..30 {
        sim.step(DT).unwrap();
    }
    assert!(
        sim.bodies()[0].blend > 0.0,
        "indentation field never engaged"
    );
}

// ---------------------------------------------------------------------------
// compat: torogao jiggle contract
// ---------------------------------------------------------------------------

fn two_region_set() -> (JiggleSet, SwayModel, SwayModel) {
    let left = SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0).unwrap();
    let right = SwayModel::new(743.54, Condition::None, true, BreastSide::R, 1.5, 0.8).unwrap();
    let mut set = jiggle_set_for_model(&left, "chest-left", "chest", vec!["chest_l".to_owned()]);
    set.regions.push(
        jiggle_set_for_model(&right, "chest-right", "chest", vec!["chest_r".to_owned()])
            .regions
            .remove(0),
    );
    (set, left, right)
}

#[test]
fn spring_params_speak_the_jiggle_contract() {
    // ζ is in the contract range for every coefficient set,
    // and the ω/k/c mapping is the contract's own.
    for volume in mammory::VOLUMES_ML {
        for condition in [
            Condition::None,
            Condition::Bra,
            Condition::Sports,
            Condition::Bikini,
        ] {
            let model = SwayModel::new(volume, condition, true, BreastSide::L, 1.0, 1.0).unwrap();
            let p = model.spring_params();
            assert!(
                p.damping_ratio > 0.0 && p.damping_ratio <= 2.0,
                "ζ out of contract range for {volume}/{condition:?}: {}",
                p.damping_ratio
            );
            assert_eq!(p.mass_proxy, 1.0);
            assert!((p.stiffness() - p.omega() * p.omega()).abs() < 1e-6);
            assert!((p.damping() - 2.0 * p.damping_ratio * p.omega()).abs() < 1e-6);
        }
    }
    // The seven stiffest sets fall below the jiggle stage's
    // 0.05 s response floor: their regions are refused by
    // name (the measured boundary recorded in Phase 6).
    for (volume, condition) in [
        (100.0, Condition::None),
        (100.0, Condition::Bra),
        (100.0, Condition::Bikini),
        (200.0, Condition::Bra),
        (200.0, Condition::Bikini),
        (300.0, Condition::Bra),
        (300.0, Condition::Bikini),
    ] {
        let model = SwayModel::new(volume, condition, true, BreastSide::L, 1.0, 1.0).unwrap();
        let p = model.spring_params();
        assert!(
            p.response_seconds < 0.05,
            "{volume}/{condition:?} response {} not below the floor as measured",
            p.response_seconds
        );
        let set = jiggle_set_for_model(&model, "chest", "chest", vec!["chest_l".to_owned()]);
        let err = set.validate().unwrap_err();
        assert!(
            err.to_string().contains("response_seconds"),
            "refusal does not name response_seconds: {err}"
        );
    }
    // A compliant set validates.
    let model = SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0).unwrap();
    let set = jiggle_set_for_model(&model, "chest", "chest", vec!["chest_l".to_owned()]);
    set.validate().unwrap();
}

#[test]
fn jiggle_document_round_trips_byte_identical() {
    let (set, _, _) = two_region_set();
    let bytes = set.to_canonical_bytes();
    let parsed = JiggleSet::parse_document(&bytes).unwrap();
    assert_eq!(parsed, set);
    assert_eq!(
        parsed.to_canonical_bytes(),
        bytes,
        "round-trip not byte-identical"
    );
    // Unknown fields are refused (deny_unknown_fields).
    let mut doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    doc["regions"][0]["bogus"] = serde_json::json!(1);
    assert!(JiggleSet::parse_document(&serde_json::to_vec(&doc).unwrap()).is_err());
    // Duplicate regions are refused.
    let mut dup = set.clone();
    dup.regions.push(set.regions[0].clone());
    assert!(dup.validate().is_err());
}

#[test]
fn jiggle_simulation_contract_identities() {
    let (set, _, _) = two_region_set();
    let frames = 120;
    let moving: Vec<Vec<V3>> = (0..2)
        .map(|r| {
            (0..frames)
                .map(|f| {
                    let t = f as f64;
                    V3::new(
                        0.02 * (t * 0.3 + r as f64).sin(),
                        0.01 * (t * 0.23).sin(),
                        0.0,
                    )
                })
                .collect()
        })
        .collect();
    let run = simulate_jiggle(&set, &moving, DT).unwrap();
    // Frame 0 offset is exactly zero (state starts at rest on the anchor).
    assert!(run.offsets[0].iter().all(|o| *o == V3::default()));
    // Motion happened, bounded by the cap.
    let cap = set.regions[0].params.amplitude_cap_m;
    assert!(run.max_raw_offset_m > 0.0);
    for frame in &run.offsets {
        for o in frame {
            let len = (o.x * o.x + o.y * o.y + o.z * o.z).sqrt();
            assert!(len <= cap + 1e-12, "applied offset {len} exceeds cap {cap}");
        }
    }
    // Determinism: the same inputs give the same run, bit for bit.
    let again = simulate_jiggle(&set, &moving, DT).unwrap();
    assert_eq!(run, again);

    // Static anchors displace nothing, exactly.
    let statik: Vec<Vec<V3>> = (0..2)
        .map(|_| vec![V3::new(0.1, 0.2, 0.0); frames])
        .collect();
    let still = simulate_jiggle(&set, &statik, DT).unwrap();
    assert!(still.offsets.iter().flatten().all(|o| *o == V3::default()));
    assert_eq!(still.clamp_events, 0);

    // Region weights: summed skin influence, clamped to [0, 1].
    let names = vec![
        "chest_l".to_owned(),
        "chest_r".to_owned(),
        "spine".to_owned(),
    ];
    let joints = [[0u16, 2, 0, 0], [1, 0, 0, 0]];
    let weights_in = [[0.7f32, 0.3, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]];
    let w = region_weights(&set, &names, &joints, &weights_in);
    assert_eq!(w[0], vec![0.7, 0.0]);
    assert_eq!(w[1], vec![0.0, 1.0]);

    // apply_offsets at frame 0 is the identity on skinned positions.
    let skinned = vec![V3::new(0.0, 1.0, 0.3), V3::new(0.2, 0.9, 0.3)];
    let w64: Vec<Vec<f64>> = w
        .iter()
        .map(|row| row.iter().map(|v| f64::from(*v)).collect())
        .collect();
    let displaced = apply_offsets(&skinned, &w64, &run);
    assert_eq!(displaced[0], skinned);
    assert_ne!(
        displaced[60], skinned,
        "moving anchors never displaced the mesh"
    );
}

// ---------------------------------------------------------------------------
// compat: ardor authoring
// ---------------------------------------------------------------------------

#[test]
fn ardor_authoring_round_trip() {
    let params = AuthoringParams {
        volume_ml: 400.0,
        condition: "bra".to_owned(),
        side: "L".to_owned(),
        adult: true,
        softness: 1.25,
        damping: 0.75,
        drive: vec![AT_REST, [0.0, -9.0, 0.4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]],
        arm: vec![0.0, 0.25],
    };
    let doc = ardor_authoring_document("mammory-surface", "Mammory surface", &params);
    assert_eq!(doc["format"], "scene-3d/1");
    let (model, back) = mammory_from_ardor_document(&doc).unwrap();
    assert_eq!(back, params, "parameters did not round-trip");
    assert_eq!(model.volume_ml(), 400.0);
    assert_eq!(model.condition(), Condition::Bra);
    // The re-emitted document's parameter object is identical.
    let doc2 = ardor_authoring_document("mammory-surface", "Mammory surface", &back);
    assert_eq!(doc, doc2);
    // The adult gate rides in the document and is enforced.
    let mut gated = params.clone();
    gated.adult = false;
    let doc3 = ardor_authoring_document("mammory-surface", "Mammory surface", &gated);
    assert!(matches!(
        mammory_from_ardor_document(&doc3),
        Err(SwayError::NotAdult(_))
    ));
    // An unknown condition is refused by name.
    let mut bad = params.clone();
    bad.condition = "parka".to_owned();
    let doc4 = ardor_authoring_document("mammory-surface", "Mammory surface", &bad);
    assert!(mammory_from_ardor_document(&doc4).is_err());
}

// ---------------------------------------------------------------------------
// compat: ache pattern shape
// ---------------------------------------------------------------------------

fn motion_frames(moving: bool) -> Vec<MotionFrame> {
    let mut tracker = MotionTracker::new();
    let mut frames = Vec::new();
    for i in 0..30 {
        let mut disp = [[0.0; 3]; 19];
        if moving {
            disp[12] = [
                0.05 * (i as f64 * 0.2).sin(),
                0.02 * (i as f64 * 0.13).cos(),
                0.0,
            ];
        }
        frames.push(tracker.push(DT, disp));
    }
    frames
}

#[test]
fn ache_pattern_respects_ceiling_and_shape() {
    let frames = motion_frames(true);
    let doc = ache_pattern_document("sway-n3", &frames, 14, 40, 16).unwrap();
    assert_eq!(doc["format"], "ache.pattern/v1");
    assert_eq!(doc["function"], "Sway");
    // Only pattern-spec fields are present.
    let mut keys: Vec<&str> = doc
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["format", "function", "id", "loop", "sections"]);
    let blocks = doc["sections"][0]["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 29);
    for b in blocks {
        for k in ["top", "bottom"] {
            let v = b[k].as_u64().unwrap();
            assert!(v <= 40, "intensity {v} above the ceiling");
        }
        assert_eq!(b["duration_ms"], 16);
    }
    // Ceiling 0 silences the pattern; rest motion is all-zero at any ceiling.
    let zero = ache_pattern_document("sway-n3", &frames, 14, 0, 16).unwrap();
    assert!(
        zero["sections"][0]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["top"] == 0 && b["bottom"] == 0)
    );
    let rest = ache_pattern_document("sway-n3", &motion_frames(false), 14, 100, 16).unwrap();
    assert!(
        rest["sections"][0]["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["top"] == 0 && b["bottom"] == 0)
    );
    // Over-ceiling is refused, never clamped.
    assert!(ache_pattern_document("sway-n3", &frames, 14, 101, 16).is_err());
    // One document per region.
    let all = ache_pattern_documents("sway", &frames, 40, 16).unwrap();
    assert_eq!(all.len(), POINTS.len());
    assert_eq!(all[14]["id"], "sway-n3");
}

// ---------------------------------------------------------------------------
// compat: smoulder take shape
// ---------------------------------------------------------------------------

#[test]
fn take_document_hash_discipline() {
    let mut model = SwayModel::new(400.0, Condition::Bra, true, BreastSide::L, 1.0, 1.0).unwrap();
    let drives = vec![AT_REST; 12];
    let arms = vec![0.0; 12];
    let take = record_take(&mut model, "mammory", "00", DT, &drives, &arms).unwrap();
    assert_eq!(take.frames, 12);
    take.validate().unwrap();
    let bytes = serde_json::to_vec(&take).unwrap();
    let parsed = MammoryTake::parse_document(&bytes).unwrap();
    assert_eq!(parsed, take, "take did not round-trip");
    // A tampered payload frame is refused by the hash check.
    let mut doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    doc["take_frames"][3]["disp"][12][1] = serde_json::json!(0.5);
    assert!(MammoryTake::parse_document(&serde_json::to_vec(&doc).unwrap()).is_err());
    // A frame-count lie is refused.
    let mut doc2: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    doc2["frames"] = serde_json::json!(11);
    assert!(MammoryTake::parse_document(&serde_json::to_vec(&doc2).unwrap()).is_err());
}

// ---------------------------------------------------------------------------
// render (feature-gated)
// ---------------------------------------------------------------------------

#[cfg(feature = "render")]
#[test]
fn renderer_produces_frames_deterministically() {
    use mammory::render::render_lab_rgba;
    let mut sim = LabPhysics::new(LabConfig::default()).unwrap();
    let frame = render_lab_rgba(&sim, 320, 200, &[]).unwrap();
    assert_eq!(frame.len(), 320 * 200 * 4);
    assert!(
        frame.chunks(4).any(|px| px[3] > 0),
        "rendered frame is fully transparent"
    );
    sim.bounce(Side::Both);
    for _ in 0..30 {
        sim.step(DT).unwrap();
    }
    let a = render_lab_rgba(&sim, 320, 200, &[]).unwrap();
    let b = render_lab_rgba(&sim, 320, 200, &[]).unwrap();
    assert_eq!(a, b, "renderer is not deterministic");
    assert_ne!(a, frame, "bounce state renders identically to the preview");
    assert!(render_lab_rgba(&sim, 0, 200, &[]).is_err());
    assert!(render_lab_rgba(&sim, 320, 5000, &[]).is_err());
}
