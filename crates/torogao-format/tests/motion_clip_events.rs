//! Gates for the motion-clip/2 EVENT LANE + hitstop-aware
//! evaluation (PROPOSAL, Pure Onyx audit lane B5, 2026-12-04).
//!
//! Validation half: the committed event golden validates,
//! freezes, and twin-freezes byte-identically; a document
//! without an event lane is untouched by the lane.
//! Adversarial half: the planted controls — an event outside
//! the clip range refused by name, a duplicate event name at
//! the same frame refused under the stated rule, malformed
//! names, payload-law and order violations. (Free names were
//! refused as unknown until the 2026-12-07 widening, Owner
//! ruling, decision walk item 13; the widening lane's tests
//! live in `tests/clip_events_widen.rs`.)
//! Evaluator half: the lane parses and resolves, and the
//! opt-in hitstop clock is (a) bit-identical to today with
//! no schedule and (b) deterministic under a schedule
//! (twin-run identical digests).

use sha2::{Digest, Sha256};
use torogao_format::jsonfmt::to_d_json;
use torogao_format::motion_clip::{freeze_document, freeze_hash, validate_clip};
use torogao_format::motion_clip_eval::{HitstopSchedule, HitstopWindow, parse_clip2};

const GOLDEN_COMPILER: &str = "torogao-format motion_clip h0 (2026-11-27)";
const GOLDEN_BAND: &str = "tier2-1e-6";

fn golden_dir() -> String {
    format!("{}/tests/golden/motion-clip-2", env!("CARGO_MANIFEST_DIR"))
}

fn read_text(path: &str) -> String {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    String::from_utf8(bytes).unwrap_or_else(|e| panic!("utf8 {path}: {e}"))
}

fn trimmed(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

fn events_doc(events_json: &str) -> serde_json::Value {
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "b5-test",
        "rig": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "interp": "step", "value": [0.0, 1.0, 0.0]},
                {"frame": 24, "interp": "step", "value": [0.0, 2.0, 0.0]}
            ]
        }],
        "events": serde_json::from_str::<serde_json::Value>(events_json).expect("events json"),
        "op_log": [{"seq": 0, "actor": "agent", "session": "b5-test", "op": "author"}]
    })
}

fn validate(
    doc: &serde_json::Value,
) -> Result<torogao_format::motion_clip::ClipReport, torogao_format::motion_clip::ClipError> {
    torogao_format::motion_clip::validate_document(doc)
}

#[test]
fn event_golden_validates_and_freezes_byte_identically() {
    let source_text = read_text(&format!("{}/events.source.json", golden_dir()));
    let source: serde_json::Value = serde_json::from_str(trimmed(&source_text)).expect("parses");
    let report = validate(&source).expect("event golden source validates");
    assert_eq!(report.events, 8);
    let frozen = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND).expect("freezes");
    let golden_text = read_text(&format!("{}/events.clip.json", golden_dir()));
    assert_eq!(
        to_d_json(&frozen),
        trimmed(&golden_text),
        "frozen event golden byte-identical"
    );
    // The frozen form validates and carries its hash.
    let report = validate_clip(to_d_json(&frozen).as_bytes()).expect("frozen validates");
    assert_eq!(report.events, 8);
    assert!(report.freeze_sha256.is_some());
}

#[test]
fn event_golden_twin_freeze_is_byte_identical() {
    let source_text = read_text(&format!("{}/events.source.json", golden_dir()));
    let source: serde_json::Value = serde_json::from_str(trimmed(&source_text)).expect("parses");
    let first = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND).expect("freeze 1");
    let second = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND).expect("freeze 2");
    assert_eq!(
        to_d_json(&first),
        to_d_json(&second),
        "twin-freeze bytes identical"
    );
    assert_eq!(freeze_hash(&first), freeze_hash(&second));
    // And a thaw-refreeze returns the same hash.
    let mut thawed = first.clone();
    thawed.as_object_mut().expect("object").remove("freeze");
    let refrozen = freeze_document(&thawed, GOLDEN_COMPILER, GOLDEN_BAND).expect("refreezes");
    assert_eq!(to_d_json(&refrozen), to_d_json(&first));
}

#[test]
fn a_document_without_an_event_lane_is_untouched() {
    // The minimal golden carries no events: its committed
    // frozen form is reproduced by the existing golden suite;
    // here the report simply shows the lane is empty.
    let text = read_text(&format!("{}/minimal.clip.json", golden_dir()));
    let report = validate_clip(trimmed(&text).as_bytes()).expect("minimal validates");
    assert_eq!(report.events, 0);
    let clip = parse_clip2(trimmed(&text).as_bytes()).expect("minimal parses");
    assert!(clip.events.is_empty());
}

#[test]
fn planted_event_outside_the_clip_range_refuses_by_name() {
    let doc = events_doc(r#"[{"frame": 25, "name": "flash"}]"#);
    let error = validate(&doc).expect_err("frame 25 is outside 0..=24");
    assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
    let doc = events_doc(r#"[{"frame": -1, "name": "flash"}]"#);
    let error = validate(&doc).expect_err("frame -1 is outside 0..=24");
    assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
    // The evaluator refuses the same document with the same code.
    let bytes = to_d_json(&events_doc(r#"[{"frame": 99, "name": "flash"}]"#));
    let error = parse_clip2(bytes.as_bytes()).expect_err("evaluator refuses out-of-range");
    assert_eq!(error.code(), "TG-CLIP-EVENT-RANGE");
}

#[test]
fn planted_duplicate_name_at_the_same_frame_refuses_under_the_stated_rule() {
    // Stated rule (motion_clip_events module docs): the same
    // name at the same frame refuses; distinct names at the
    // same frame, and the same name at different frames, pass.
    let doc = events_doc(r#"[{"frame": 6, "name": "flash"}, {"frame": 6, "name": "flash"}]"#);
    let error = validate(&doc).expect_err("duplicate refuses");
    assert_eq!(error.code(), "TG-CLIP-EVENT-DUPLICATE");
    let doc =
        events_doc(r#"[{"frame": 6, "name": "flash"}, {"frame": 6, "name": "hit_detect_on"}]"#);
    validate(&doc).expect("distinct names at one frame pass");
    let doc = events_doc(r#"[{"frame": 6, "name": "flash"}, {"frame": 9, "name": "flash"}]"#);
    validate(&doc).expect("same name at different frames passes");
}

#[test]
fn planted_unknown_order_and_payload_violations_refuse() {
    // Superseded planting: until the 2026-12-07 widening
    // (Owner ruling, decision walk item 13) this slot planted
    // the well-formed free name "explode" and expected
    // TG-CLIP-EVENT-NAME. Under the widened vocabulary that
    // name is data; the NAME refusal now plants malformed
    // names, and the free-name acceptance is gated by the
    // widening lane's own suite (tests/clip_events_widen.rs).
    let doc = events_doc(r#"[{"frame": 3, "name": "Play SFX"}]"#);
    assert_eq!(
        validate(&doc).expect_err("malformed").code(),
        "TG-CLIP-EVENT-NAME"
    );
    let doc = events_doc(r#"[{"frame": 9, "name": "flash"}, {"frame": 4, "name": "flash"}]"#);
    assert_eq!(
        validate(&doc).expect_err("order").code(),
        "TG-CLIP-EVENT-ORDER"
    );
    let doc = events_doc(r#"[{"frame": 4, "name": "hitbox_preset_swap"}]"#);
    assert_eq!(
        validate(&doc).expect_err("payload").code(),
        "TG-CLIP-EVENT-PAYLOAD"
    );
    let doc = events_doc(r#"[{"frame": 4.0, "name": "flash"}]"#);
    assert_eq!(
        validate(&doc).expect_err("float frame").code(),
        "TG-CLIP-EVENT-SHAPE"
    );
}

#[test]
fn evaluator_resolves_the_event_lane() {
    let bytes = std::fs::read(format!("{}/events.clip.json", golden_dir())).expect("read golden");
    let clip = parse_clip2(trimmed(std::str::from_utf8(&bytes).expect("utf8")).as_bytes())
        .expect("event golden parses");
    assert_eq!(clip.events.len(), 8);
    let at10: Vec<&str> = clip
        .events_at(10.0)
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(at10, vec!["hit_detect_off", "interrupt_check"]);
    let at6: Vec<&torogao_format::ClipEvent> = clip.events_at(6.0);
    assert_eq!(at6.len(), 1);
    assert_eq!(at6[0].payload.as_deref(), Some("wide"));
    assert!(clip.events_at(3.0).is_empty());
}

fn sample_digest_with_hitstop(bytes: &[u8], schedule: Option<&HitstopSchedule>) -> String {
    let clip = parse_clip2(bytes).expect("parses");
    let mut hasher = Sha256::new();
    // Session sweep well past the range: hitstop stretches
    // session time, so sweep 0..=48 session frames.
    for session in 0..=48i64 {
        let t = session as f64;
        let resolved = clip.effective_frame_with_hitstop(t, schedule);
        for channel in &clip.channels {
            for component in &channel.sample(resolved) {
                let q = (component * 1e6).round() as i64;
                hasher.update(q.to_le_bytes());
            }
        }
        // The resolved frame itself is part of the digest, so
        // a clock difference cannot hide behind flat channels.
        let q = (resolved * 1e6).round() as i64;
        hasher.update(q.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[test]
fn no_hitstop_schedule_is_bit_identical_to_plain_evaluation() {
    let bytes = std::fs::read(format!("{}/events.clip.json", golden_dir())).expect("read golden");
    let bytes = trimmed(std::str::from_utf8(&bytes).expect("utf8")).as_bytes();
    let clip = parse_clip2(bytes).expect("parses");
    for session in 0..=48i64 {
        let t = session as f64;
        assert_eq!(
            clip.effective_frame_with_hitstop(t, None),
            clip.effective_frame(t),
            "session {t}: no schedule must be the plain clock"
        );
    }
    let empty = HitstopSchedule::new(vec![]).expect("empty schedule is valid");
    for session in 0..=48i64 {
        let t = session as f64;
        assert_eq!(
            clip.effective_frame_with_hitstop(t, Some(&empty)),
            clip.effective_frame(t)
        );
    }
}

#[test]
fn hitstop_clock_maps_session_time_as_specified() {
    // Full stop: window [10, 20) at speed 0 — the clip clock
    // holds at 10 throughout, then resumes.
    let stop = HitstopSchedule::new(vec![HitstopWindow {
        start: 10.0,
        duration: 10.0,
        speed: 0.0,
    }])
    .expect("valid");
    assert_eq!(stop.clip_time(5.0), 5.0);
    assert_eq!(stop.clip_time(10.0), 10.0);
    assert_eq!(stop.clip_time(15.0), 10.0);
    assert_eq!(stop.clip_time(20.0), 10.0);
    assert_eq!(stop.clip_time(25.0), 15.0);
    // Half speed: window [0, 10) at speed 0.5 — 10 session
    // frames advance the clip 5 frames.
    let half = HitstopSchedule::new(vec![HitstopWindow {
        start: 0.0,
        duration: 10.0,
        speed: 0.5,
    }])
    .expect("valid");
    assert_eq!(half.clip_time(10.0), 5.0);
    assert_eq!(half.clip_time(20.0), 15.0);
    // Two windows compose in order.
    let two = HitstopSchedule::new(vec![
        HitstopWindow {
            start: 0.0,
            duration: 10.0,
            speed: 0.5,
        },
        HitstopWindow {
            start: 20.0,
            duration: 10.0,
            speed: 0.0,
        },
    ])
    .expect("valid");
    assert_eq!(two.clip_time(30.0), 15.0);
}

#[test]
fn hitstop_evaluation_is_deterministic_twin_run() {
    let bytes = std::fs::read(format!("{}/events.clip.json", golden_dir())).expect("read golden");
    let bytes = trimmed(std::str::from_utf8(&bytes).expect("utf8"))
        .as_bytes()
        .to_vec();
    let schedule = HitstopSchedule::new(vec![
        HitstopWindow {
            start: 4.0,
            duration: 6.0,
            speed: 0.0,
        },
        HitstopWindow {
            start: 16.0,
            duration: 8.0,
            speed: 0.25,
        },
    ])
    .expect("valid schedule");
    let first = sample_digest_with_hitstop(&bytes, Some(&schedule));
    let second = sample_digest_with_hitstop(&bytes, Some(&schedule));
    assert_eq!(
        first, second,
        "twin-run with a hitstop schedule is identical"
    );
    // Positive control: the schedule must actually change the
    // evaluation — a digest equal to the no-schedule digest
    // would mean the clock was never consulted.
    let plain = sample_digest_with_hitstop(&bytes, None);
    assert_ne!(
        first, plain,
        "hitstop digest differs from the plain digest (control)"
    );
}

#[test]
fn hitstop_schedule_validation_refuses_bad_windows() {
    let overlap = HitstopSchedule::new(vec![
        HitstopWindow {
            start: 0.0,
            duration: 10.0,
            speed: 0.0,
        },
        HitstopWindow {
            start: 5.0,
            duration: 5.0,
            speed: 0.0,
        },
    ]);
    assert_eq!(
        overlap.expect_err("overlap").code(),
        "TG-CLIP-EVAL-HITSTOP-OVERLAP"
    );
    let negative = HitstopSchedule::new(vec![HitstopWindow {
        start: 0.0,
        duration: 5.0,
        speed: -0.5,
    }]);
    assert_eq!(
        negative.expect_err("negative speed").code(),
        "TG-CLIP-EVAL-HITSTOP-RANGE"
    );
    let nonfinite = HitstopSchedule::new(vec![HitstopWindow {
        start: 0.0,
        duration: f64::NAN,
        speed: 0.0,
    }]);
    assert_eq!(
        nonfinite.expect_err("nan").code(),
        "TG-CLIP-EVAL-HITSTOP-NONFINITE"
    );
}
