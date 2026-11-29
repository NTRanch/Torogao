//! Gate tests for the trial viewer (BRIEF 2026-11-29 gates
//! 2–5 + the preview-only invariant). Counts are mechanical:
//! the census ground truth is counted twice — once through
//! the viewer's own parser and once through a raw
//! `serde_json` walk of the same bytes — and the two counts
//! must agree with the brief's numbers exactly.
//!
//! Primo-only fixtures (the Lana GLB + clips) resolve from
//! the lane dirs; a missing fixture skips its test with a
//! printed reason rather than failing (the coordinator's
//! gate run is on primo, where they exist).

use std::path::PathBuf;

use torogao_trial_ui::census::RigCheck;
use torogao_trial_ui::clip2::parse_clip2;
use torogao_trial_ui::face::parse_facecurves;
use torogao_trial_ui::puppet::PuppetSession;
use torogao_trial_ui::rig::RigSession;

const CANON_PIN: &str = "3851eebd1050123f4e9a21b0e045f6559cfe581db04d60c3bf17b5ad75bf4bf2";

fn clips_dir() -> PathBuf {
    std::env::var("TRIAL_CLIPS_DIR").map_or_else(
        |_| PathBuf::from("/home/phaedrus/.local/share/pax/lana-idle-t2-20261129/clips"),
        PathBuf::from,
    )
}

fn glb_path() -> PathBuf {
    std::env::var("TRIAL_GLB").map_or_else(
        |_| PathBuf::from("/home/phaedrus/.local/share/pax/lana-rung2-20261127/build/lana.glb"),
        PathBuf::from,
    )
}

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// Raw mechanical count of a clip document, independent of
/// the viewer's parser.
fn raw_count(bytes: &[u8]) -> (usize, usize, usize, u64, u64, i64, i64) {
    let doc: serde_json::Value = serde_json::from_slice(bytes).expect("clip JSON parses");
    let channels = doc["channels"].as_array().expect("channels array");
    let joints = channels
        .iter()
        .filter(|c| c["target"]["kind"] == "joint")
        .count();
    let params = channels
        .iter()
        .filter(|c| c["target"]["kind"] == "parameter")
        .count();
    (
        channels.len(),
        joints,
        params,
        doc["rate"]["num"].as_u64().expect("rate num"),
        doc["rate"]["den"].as_u64().expect("rate den"),
        doc["range"]["start"].as_i64().expect("range start"),
        doc["range"]["end"].as_i64().expect("range end"),
    )
}

#[test]
fn census_ground_truth_r30_and_r24() {
    let cases = [
        ("lana_companion_idle.t2.r30.clip.json", 30_u32, 120_i64),
        ("lana_companion_idle.t2.r24.clip.json", 24_u32, 96_i64),
    ];
    for (file, rate_num, range_end) in cases {
        let path = clips_dir().join(file);
        if !path.exists() {
            eprintln!("SKIP {file}: not present at {}", path.display());
            continue;
        }
        let bytes = std::fs::read(&path).expect("read clip");
        // Mechanical ground truth, counted off the raw JSON.
        let (total, joints, params, rnum, rden, rstart, rend) = raw_count(&bytes);
        assert_eq!((total, joints, params), (48, 18, 30), "raw count {file}");
        assert_eq!((rnum, rden), (u64::from(rate_num), 1), "raw rate {file}");
        assert_eq!((rstart, rend), (0, range_end), "raw range {file}");
        // The viewer's census must match exactly.
        let clip = parse_clip2(&bytes).expect("viewer parses clip");
        assert!(clip.format_ok());
        assert_eq!(clip.channels.len(), 48);
        assert_eq!(clip.joint_count(), 18);
        assert_eq!(clip.parameter_count(), 30);
        assert_eq!(clip.rate.num, rate_num);
        assert_eq!(clip.rate.den, 1);
        assert_eq!((clip.range.start, clip.range.end), (0, range_end));
        assert_eq!(clip.rig, CANON_PIN);
    }
}

#[test]
fn positive_control_fixture_is_flagged_both_ways() {
    let clip_path = clips_dir().join("lana_companion_idle.t2.r30.clip.json");
    let glb = glb_path();
    if !clip_path.exists() || !glb.exists() {
        eprintln!("SKIP positive control: fixtures not present");
        return;
    }
    let bytes = std::fs::read(&clip_path).expect("read clip");
    // Plant BOTH errors: a bogus joint target and a corrupted
    // rig hash. If the census passes this fixture clean, the
    // gate is FAILED, not waived (brief gate 3).
    let mut doc: serde_json::Value = serde_json::from_slice(&bytes).expect("clip JSON");
    doc["channels"][0]["target"]["name"] = serde_json::json!("mixamorig:NoSuchJoint");
    doc["rig"] =
        serde_json::json!("0000000000000000000000000000000000000000000000000000000000000000");
    let fixture_bytes = serde_json::to_vec(&doc).expect("serialize fixture");
    let clip = parse_clip2(&fixture_bytes).expect("viewer parses fixture");

    let glb_bytes = std::fs::read(&glb).expect("read glb");
    let mut session = RigSession::load("lana.glb", &glb_bytes).expect("load glb");
    session.set_clip("fixture.clip.json", clip, Some(CANON_PIN));
    let census = session.census();
    assert_eq!(
        census.rig_check,
        RigCheck::Mismatch,
        "corrupted rig hash must flag MISMATCH"
    );
    assert!(
        !census.playback_allowed,
        "playback must be refused on rig mismatch"
    );
    assert!(
        census
            .unresolved_targets
            .contains(&"mixamorig:NoSuchJoint".to_string()),
        "bogus joint target must be listed unresolved, got {:?}",
        census.unresolved_targets
    );

    // Control's control: the unmodified clip passes clean —
    // the flags above are the fixture's, not the checker's.
    let clean = parse_clip2(&bytes).expect("viewer parses clean clip");
    let mut session = RigSession::load("lana.glb", &glb_bytes).expect("load glb");
    session.set_clip("clean.clip.json", clean, Some(CANON_PIN));
    let census = session.census();
    assert_eq!(census.rig_check, RigCheck::Match);
    assert!(census.playback_allowed);
    assert!(
        census.unresolved_targets.is_empty(),
        "clean clip must have no unresolved targets, got {:?}",
        census.unresolved_targets
    );
    assert_eq!(census.channels_total, 48);
}

#[test]
fn puppet_slider_clamps_to_model_range() {
    let path = fixture("../../fixtures/example-models/midori/Midori.inx");
    let bytes = std::fs::read(&path).expect("read Midori fixture");
    let mut session = PuppetSession::load("Midori.inx", &bytes).expect("load puppet");
    let census = session.census();
    assert!(census.params_total > 0, "Midori carries params");
    let comp = &census.params[0].components[0];
    let beyond_max = session
        .set_slider(&comp.id, f64::from(comp.max) + 1000.0)
        .expect("set beyond max");
    assert_eq!(beyond_max, f64::from(comp.max), "clamps to max");
    let below_min = session
        .set_slider(&comp.id, f64::from(comp.min) - 1000.0)
        .expect("set below min");
    assert_eq!(below_min, f64::from(comp.min), "clamps to min");
}

#[test]
fn puppet_render_is_deterministic() {
    let path = fixture("../../fixtures/example-models/midori/Midori.inx");
    let bytes = std::fs::read(&path).expect("read Midori fixture");
    let mut session = PuppetSession::load("Midori.inx", &bytes).expect("load puppet");
    let census = session.census();
    // Drive two params so the witness covers a driven state,
    // not just the rest pose.
    for param in census.params.iter().take(2) {
        let comp = &param.components[0];
        session
            .set_slider(&comp.id, f64::from(comp.max))
            .expect("drive param");
    }
    let (first, w, h) = session.render();
    let (second, _, _) = session.render();
    assert_eq!(
        torogao_render3d::compare::sha256_hex(&first),
        torogao_render3d::compare::sha256_hex(&second),
        "same puppet state must render bit-identically"
    );
    assert!(w > 0 && h > 0);
    assert!(first.iter().any(|b| *b != 0), "the frame is not blank");
}

#[test]
fn puppet_driven_render_differs_from_defaults() {
    // The verdict pack's puppet pair stands on this: driving
    // params must change the frame.
    let path = fixture("../../fixtures/example-models/midori/Midori.inx");
    let bytes = std::fs::read(&path).expect("read Midori fixture");
    let mut session = PuppetSession::load("Midori.inx", &bytes).expect("load puppet");
    let (defaults, _, _) = session.render();
    session
        .set_slider("Eye:: Left:: Blink.x", 1.0)
        .expect("blink left");
    session
        .set_slider("Eye:: Right:: Blink.x", 1.0)
        .expect("blink right");
    session
        .set_slider("Head:: Yaw-Pitch.x", 1.0)
        .expect("head yaw");
    let (driven, _, _) = session.render();
    assert_ne!(
        torogao_render3d::compare::sha256_hex(&defaults),
        torogao_render3d::compare::sha256_hex(&driven),
        "driven puppet state must render differently from defaults"
    );
}

#[test]
fn clip2_evaluator_semantics() {
    // Synthetic clip: step holds, linear lerps, cubic is
    // Hermite over frame-derivative tangents (zero tangents
    // at both ends of a 0 -> 100 segment give exactly 50 at
    // the midpoint).
    let doc = serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "synthetic",
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": 10},
        "loop": {"start": 0, "end": 10},
        "rig": "abc",
        "channels": [
            {"target": {"kind": "parameter", "name": "stepped", "property": "value"},
             "keys": [
                {"frame": 0, "interp": "step", "value": 5.0},
                {"frame": 10, "interp": "step", "value": 9.0}]},
            {"target": {"kind": "parameter", "name": "cubed", "property": "value"},
             "keys": [
                {"frame": 0, "interp": "cubic", "value": 0.0, "out_tangent": 0.0},
                {"frame": 10, "interp": "step", "value": 100.0, "in_tangent": 0.0}]},
            {"target": {"kind": "parameter", "name": "lined", "property": "value"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": 0.0},
                {"frame": 10, "interp": "step", "value": 40.0}]}
        ]
    });
    let clip = parse_clip2(&serde_json::to_vec(&doc).expect("serialize")).expect("parse");
    assert_eq!(clip.channels[0].sample(7.0), vec![5.0], "step holds");
    assert_eq!(clip.channels[0].sample(10.0), vec![9.0], "end key exact");
    let mid = clip.channels[1].sample(5.0)[0];
    assert!((mid - 50.0).abs() < 1e-9, "cubic midpoint is 50, got {mid}");
    assert_eq!(clip.channels[2].sample(2.5), vec![10.0], "linear lerps");
    // Foreign format strings parse (inspectable) but fail the
    // format check the binding layer enforces.
    let mut foreign = doc.clone();
    foreign["format"] = serde_json::json!("torogao-motion-clip/1");
    let clip = parse_clip2(&serde_json::to_vec(&foreign).expect("serialize")).expect("parse");
    assert!(!clip.format_ok());
}

#[test]
fn facecurves_parse_and_route_listing() {
    let doc = serde_json::json!({
        "format": "torogao-facecurves/1",
        "fps": 30,
        "frame_count": 3,
        "channels": [
            {"name": "Bust_Lift", "kind": "blendshape", "values": [0.0, 0.5, 1.0]},
            {"name": "browDownLeft", "kind": "blendshape", "values": [0.1, 0.1, 0.1]}
        ]
    });
    let face = parse_facecurves(&serde_json::to_vec(&doc).expect("serialize")).expect("parse");
    assert!(face.format_ok());
    assert_eq!(face.channels[0].value_at(2), 1.0);
    assert_eq!(face.channels[0].value_at(99), 1.0, "indices clamp");

    let glb = glb_path();
    if !glb.exists() {
        eprintln!("SKIP facecurves routing: GLB not present");
        return;
    }
    let glb_bytes = std::fs::read(&glb).expect("read glb");
    let mut session = RigSession::load("lana.glb", &glb_bytes).expect("load glb");
    session.set_face("synthetic.facecurves.json", face);
    let census = session.census();
    assert!(
        census.facecurves_routed.contains(&"Bust_Lift".to_string()),
        "a morph-named channel routes"
    );
    assert!(
        census
            .facecurves_unrouted
            .contains(&"browDownLeft".to_string()),
        "an unmatched channel is listed unrouted, never dropped"
    );
}

#[test]
fn preview_only_no_write_paths_outside_shot_code() {
    // The invariant, mechanically: scan the crate's sources
    // for file-write call sites; every one must live in the
    // shot/surface code, whose writes land under a caller-
    // supplied out/scratch dir only.
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let patterns = [
        "fs::write",
        "File::create",
        "create_dir_all",
        "save_buffer",
        "write_png",
        "OpenOptions",
    ];
    let allowed = ["shot.rs", "trial_ui.rs"];
    let mut offenders = Vec::new();
    let mut files = vec![src.join("lib.rs")];
    for entry in std::fs::read_dir(&src).expect("read src dir") {
        let path = entry.expect("src entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
    let bin_dir = src.join("bin");
    if bin_dir.exists() {
        for entry in std::fs::read_dir(&bin_dir).expect("read bin dir") {
            let path = entry.expect("bin entry").path();
            if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    for file in &files {
        let name = file
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .to_string();
        let text = std::fs::read_to_string(file).expect("read source");
        for pattern in patterns {
            if text.contains(pattern) && !allowed.contains(&name.as_str()) {
                offenders.push(format!("{} contains {pattern}", file.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "write call sites outside shot/surface code: {offenders:?}"
    );
}
