//! Gates for torogao-avatar-shell (VTuber grill item 9):
//! the driver-swap gate, the planted-turn gate, and the
//! adversarial half — a backend erroring mid-turn, an
//! out-of-order stage event, and a disconnecting
//! subscriber, each contained and refused by name.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use serde_json::{Value, json};
use torogao_avatar_shell::{
    AvatarDriver, CharacterCore, CharacterFrame, DriverError, FrameOutcome, Live2dDriver, Reasoner,
    ShellError, SpineDriver, Stage, StageGate, TurnEvent, TurnEventKind, TurnInput, TurnPipeline,
};
use torogao_live2d::write::write_model_set;
use torogao_live2d::{Model, Spec};

// ---------- fixtures ----------

fn quad(x: f32, y: f32, w: f32, h: f32) -> Vec<f32> {
    vec![x, y, x + w, y, x + w, y + h, x, y + h]
}

fn keyform(positions: Vec<f32>, opacity: f32, draw_order: f32) -> Value {
    json!({"positions": positions, "opacity": opacity, "draw_order": draw_order})
}

/// The Live2D fixture rig, in the shape of torogao-live2d's
/// own param-inject gate fixture: ParamAngleX bound to the
/// eye drawable over six keyforms.
fn live2d_driver() -> Live2dDriver {
    let mut bound_keyforms = Vec::new();
    for step in 0..6 {
        bound_keyforms.push(keyform(
            quad(-0.5 + 0.25 * step as f32, 0.25, 0.25, 0.125),
            1.0,
            500.0,
        ));
    }
    let spec_json = json!({
        "name": "FixtureRig",
        "canvas": {"pixels_per_unit": 1000.0, "width": 1000.0, "height": 1000.0},
        "textures": ["FixtureRig.1024/texture_00.png"],
        "parts": [
            {"id": "PartRoot", "parent": -1},
            {"id": "PartEye", "parent": 0},
        ],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
            {"id": "ParamEyeLOpen", "min": 0.0, "max": 1.0, "default": 1.0},
            {"id": "ParamMouthOpenY", "min": 0.0, "max": 1.0, "default": 0.0},
        ],
        "drawables": [
            {
                "id": "ArtMeshEye", "part": 1, "texture": 0, "flags": 0,
                "uvs": [0.125, 0.125, 0.25, 0.125, 0.25, 0.25, 0.125, 0.25],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [],
                "keyforms": bound_keyforms,
            },
            {
                "id": "ArtMeshBody", "part": 0, "texture": 0, "flags": 0,
                "uvs": [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0],
                "indices": [0, 1, 2, 0, 2, 3],
                "masks": [-1],
                "keyforms": [keyform(quad(-1.0, -1.0, 2.0, 2.0), 1.0, 100.0)],
            },
        ],
        "bindings": [
            {"parameter": 0, "drawable": 0, "keys": [-30.0, 0.0, 30.0]},
            {"parameter": 1, "drawable": 0, "keys": [0.0, 1.0]},
        ],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [
                {"type": "drawable", "index": 1},
                {"type": "drawable", "index": 0},
            ]},
        ],
        "groups": {"eye_blink": ["ParamEyeLOpen"], "lip_sync": ["ParamMouthOpenY"]},
    });
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "torogao-avatar-shell-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let spec = Spec::from_json(&spec_json).expect("spec parses");
    write_model_set(&spec, &dir).expect("model set writes");
    let texture_dir = dir.join("FixtureRig.1024");
    std::fs::create_dir_all(&texture_dir).expect("texture dir");
    let image = image::RgbaImage::from_raw(64, 64, vec![255_u8; 64 * 64 * 4]).expect("texture");
    image
        .save(texture_dir.join("texture_00.png"))
        .expect("texture png");
    let model = Model::load_dir(&dir).expect("fixture model loads");
    Live2dDriver::new(model)
}

/// A minimal Spine skeleton: one root bone, one `wave`
/// animation rotating it 0 -> 90 degrees over one second.
const SPINE_JSON: &str = r#"{
  "skeleton": {"hash": "shell-gate", "spine": "4.2.00", "x": -20, "y": -20, "width": 40, "height": 40, "fps": 30},
  "bones": [{"name": "root"}],
  "slots": [],
  "skins": [{"name": "default", "attachments": {}}],
  "animations": {
    "wave": {"bones": {"root": {"rotate": [{"time": 0, "value": 0}, {"time": 1, "value": 90}]}}}
  }
}"#;

fn spine_driver() -> SpineDriver {
    SpineDriver::from_json(SPINE_JSON).expect("spine fixture parses")
}

/// A deterministic test reasoner: prefixes the heard text.
struct PrefixReasoner;
impl Reasoner for PrefixReasoner {
    fn think(&mut self, heard: &str) -> Result<String, String> {
        Ok(format!("you said: {heard}"))
    }
}

/// A backend that always errors — the adversarial double.
struct FailingDriver;
impl AvatarDriver for FailingDriver {
    fn name(&self) -> &str {
        "failing"
    }
    fn channels(&self) -> Vec<torogao_avatar_shell::ChannelDef> {
        Vec::new()
    }
    fn drive(&mut self, _frame: &CharacterFrame) -> Result<FrameOutcome, DriverError> {
        Err(DriverError("failing backend: boom".to_string()))
    }
}

// ---------- driver abstraction gate ----------

#[test]
fn core_swaps_two_real_backends_without_changing() {
    let mut core = CharacterCore::new(Box::new(live2d_driver()));
    assert_eq!(core.backend_name(), "live2d");
    let channels = core.channels();
    assert!(channels.iter().any(|c| c.id == "ParamAngleX"));

    // Live2D leg: ParamAngleX moves the bound eye drawable.
    let rest = core
        .drive(&CharacterFrame::new())
        .expect("live2d rest frame");
    let posed = core
        .drive(&CharacterFrame::new().with_param("ParamAngleX", 30.0))
        .expect("live2d posed frame");
    assert_eq!(posed.backend, "live2d");
    assert_eq!(posed.units, 2);
    assert!(posed.applied.contains(&"ParamAngleX".to_string()));
    assert!(
        (posed.digest - rest.digest).abs() > 0.1,
        "ParamAngleX must move the digest: rest {} posed {}",
        rest.digest,
        posed.digest
    );
    // An unknown channel is refused by name, not dropped.
    let refused = core
        .drive(&CharacterFrame::new().with_param("ParamNope", 1.0))
        .expect("frame with unknown channel still drives");
    assert_eq!(
        refused.refused.get("ParamNope").map(|s| s.as_str()),
        Some("no such Live2D parameter")
    );

    // The swap: same core, same call shape, Spine behind it.
    let old = core.swap(Box::new(spine_driver()));
    assert_eq!(old, "live2d");
    assert_eq!(core.backend_name(), "spine");
    assert!(
        core.channels().is_empty(),
        "spine declares no scalar channels"
    );
    let start = core
        .drive(&CharacterFrame::new().with_motion("wave").at(0.0))
        .expect("spine frame at t=0");
    let turned = core
        .drive(&CharacterFrame::new().with_motion("wave").at(1.0))
        .expect("spine frame at t=1");
    assert_eq!(turned.backend, "spine");
    assert_eq!(turned.units, 1);
    assert!(turned.applied.contains(&"motion:wave".to_string()));
    assert!(
        (turned.digest - start.digest).abs() > 0.1,
        "the wave animation must move the digest: start {} turned {}",
        start.digest,
        turned.digest
    );
    // A scalar param on the spine backend is refused by name.
    assert_eq!(
        turned.refused.len(),
        0,
        "no params were offered on the turned frame"
    );
    let with_param = core
        .drive(
            &CharacterFrame::new()
                .with_motion("wave")
                .with_param("ParamAngleX", 5.0),
        )
        .expect("spine frame with a scalar param");
    assert!(with_param.refused.contains_key("ParamAngleX"));
}

#[test]
fn core_refuses_non_finite_frames_by_name() {
    let mut core = CharacterCore::new(Box::new(spine_driver()));
    let err = core
        .drive(&CharacterFrame::new().with_motion("wave").at(-1.0))
        .expect_err("negative time refused");
    assert!(err.0.contains("at_secs"), "{err}");
    let err = core
        .drive(
            &CharacterFrame::new()
                .with_motion("wave")
                .with_param("X", f32::NAN),
        )
        .expect_err("NaN param refused");
    assert!(err.0.contains("not finite"), "{err}");
}

#[test]
fn spine_backend_refuses_unknown_motion_by_name() {
    let mut core = CharacterCore::new(Box::new(spine_driver()));
    let err = core
        .drive(&CharacterFrame::new().with_motion("dance"))
        .expect_err("unknown animation refused");
    assert!(err.0.contains("no animation named dance"), "{err}");
    let err = core
        .drive(&CharacterFrame::new())
        .expect_err("motionless frame refused");
    assert!(err.0.contains("no motion"), "{err}");
}

// ---------- turn pipeline gate ----------

#[test]
fn planted_turn_traverses_every_stage_in_order() {
    let seen: Rc<RefCell<Vec<TurnEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let seen2 = seen.clone();
    let mut pipe = TurnPipeline::new(
        CharacterCore::new(Box::new(live2d_driver())),
        PrefixReasoner,
    );
    pipe.subscribe(Box::new(move |ev: &TurnEvent| -> Result<(), String> {
        seen2.borrow_mut().push(ev.clone());
        Ok(())
    }))
    .expect("subscribe");

    let record = pipe
        .run_turn(&TurnInput::new("hello shell"))
        .expect("turn runs");
    assert_eq!(record.turn, 0);
    assert_eq!(record.heard, "hello shell");
    assert_eq!(record.spoken, "you said: hello shell");
    assert_eq!(record.outcome.backend, "live2d");
    assert!(
        record
            .outcome
            .applied
            .contains(&"ParamMouthOpenY".to_string()),
        "the speaking frame's mouth channel applied: {:?}",
        record.outcome.applied
    );

    // The recorded stream: hearing, thinking, speaking —
    // every stage, in order, for turn 0.
    let events = pipe.events();
    assert_eq!(events.len(), 3);
    let stages: Vec<Stage> = events.iter().map(|e| e.stage).collect();
    assert_eq!(
        stages,
        vec![Stage::Hearing, Stage::Thinking, Stage::Speaking]
    );
    assert!(matches!(events[0].kind, TurnEventKind::Heard { .. }));
    assert!(matches!(events[1].kind, TurnEventKind::Thought { .. }));
    match &events[2].kind {
        TurnEventKind::Spoke { backend, .. } => assert_eq!(backend, "live2d"),
        other => panic!("third event must be Spoke, got {other:?}"),
    }
    // The subscriber saw exactly the logged stream.
    assert_eq!(*seen.borrow(), events);
}

#[test]
fn turn_pipeline_swaps_backend_mid_stream() {
    let mut pipe = TurnPipeline::new(
        CharacterCore::new(Box::new(live2d_driver())),
        PrefixReasoner,
    );
    let first = pipe.run_turn(&TurnInput::new("one")).expect("turn 0");
    assert_eq!(first.outcome.backend, "live2d");
    let old = pipe.swap_backend(Box::new(spine_driver()));
    assert_eq!(old, "live2d");
    let second = pipe
        .run_turn(&TurnInput::with_motion("two", "wave"))
        .expect("turn 1");
    assert_eq!(second.outcome.backend, "spine");
    assert_eq!(second.turn, 1);
    // The mouth param is honestly refused on the spine leg.
    assert!(second.outcome.refused.contains_key("ParamMouthOpenY"));
}

// ---------- adversarial half ----------

#[test]
fn backend_erroring_mid_turn_is_contained_and_named() {
    let mut pipe = TurnPipeline::new(CharacterCore::new(Box::new(FailingDriver)), PrefixReasoner);
    let err = pipe
        .run_turn(&TurnInput::new("hi"))
        .expect_err("the turn fails at speaking");
    assert_eq!(
        err,
        ShellError::Backend("failing backend: boom".to_string())
    );
    // The failure is in the stream, at the speaking stage.
    let events = pipe.events();
    let last = events.last().expect("a Failed event was logged");
    assert_eq!(last.stage, Stage::Speaking);
    match &last.kind {
        TurnEventKind::Failed { reason } => assert!(reason.contains("boom"), "{reason}"),
        other => panic!("last event must be Failed, got {other:?}"),
    }
    // Contained: swap in a working backend and the same
    // pipeline runs the next turn to completion.
    pipe.swap_backend(Box::new(spine_driver()));
    let record = pipe
        .run_turn(&TurnInput::with_motion("again", "wave"))
        .expect("pipeline still usable after a backend failure");
    assert_eq!(record.outcome.backend, "spine");
}

#[test]
fn out_of_order_stage_is_refused_by_name() {
    let mut gate = StageGate::new();
    let err = gate
        .advance(Stage::Speaking)
        .expect_err("speaking first is out of order");
    assert_eq!(
        err,
        ShellError::OutOfOrder {
            expected: "hearing",
            got: "speaking"
        }
    );
    // The gate did not move: the lawful order still works,
    // and a repeat is also refused by name.
    gate.advance(Stage::Hearing).expect("hearing");
    let err = gate
        .advance(Stage::Hearing)
        .expect_err("hearing twice is out of order");
    assert_eq!(
        err,
        ShellError::OutOfOrder {
            expected: "thinking",
            got: "hearing"
        }
    );
    gate.advance(Stage::Thinking).expect("thinking");
    gate.advance(Stage::Speaking).expect("speaking");
    assert!(gate.is_complete());
}

#[test]
fn disconnecting_subscriber_is_dropped_by_name_and_turn_completes() {
    let good_seen: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
    let good2 = good_seen.clone();
    let mut pipe = TurnPipeline::new(
        CharacterCore::new(Box::new(live2d_driver())),
        PrefixReasoner,
    );
    let bad_id = pipe
        .subscribe(Box::new(|_ev: &TurnEvent| -> Result<(), String> {
            Err("subscriber went away".to_string())
        }))
        .expect("bad subscriber subscribes");
    pipe.subscribe(Box::new(move |_ev: &TurnEvent| -> Result<(), String> {
        *good2.borrow_mut() += 1;
        Ok(())
    }))
    .expect("good subscriber subscribes");

    let record = pipe
        .run_turn(&TurnInput::new("still completes"))
        .expect("turn completes despite the disconnect");
    assert_eq!(record.spoken, "you said: still completes");
    assert_eq!(pipe.dropped_subscribers(), 1);
    // The drop is named in the stream, with the subscriber id.
    let all_events = pipe.events();
    let drops: Vec<&TurnEvent> = all_events
        .iter()
        .filter(|e| matches!(e.kind, TurnEventKind::SubscriberDropped { .. }))
        .collect();
    assert_eq!(drops.len(), 1);
    match &drops[0].kind {
        TurnEventKind::SubscriberDropped { id, reason } => {
            assert_eq!(*id, bad_id);
            assert!(reason.contains("went away"), "{reason}");
        }
        _ => unreachable!(),
    }
    // The good subscriber kept receiving: 3 stage events +
    // the drop note.
    assert_eq!(*good_seen.borrow(), 4);
}

#[test]
fn empty_and_oversize_inputs_are_refused_by_name() {
    let mut pipe = TurnPipeline::new(CharacterCore::new(Box::new(spine_driver())), PrefixReasoner);
    assert_eq!(
        pipe.run_turn(&TurnInput::new("   ")).expect_err("empty"),
        ShellError::EmptyInput
    );
    let big = "x".repeat(torogao_avatar_shell::MAX_INPUT_CHARS + 1);
    match pipe.run_turn(&TurnInput::new(&big)).expect_err("oversize") {
        ShellError::InputTooLong { len, cap } => {
            assert_eq!(len, cap + 1);
        }
        other => panic!("expected InputTooLong, got {other:?}"),
    }
    // Neither refusal consumed a turn or logged an event.
    assert!(pipe.events().is_empty());
    let record = pipe
        .run_turn(&TurnInput::with_motion("ok", "wave"))
        .expect("pipeline still usable");
    assert_eq!(record.turn, 0);
}

#[test]
fn frame_outcome_maps_are_deterministic() {
    // BTreeMap-backed outcomes: two identical frames give
    // byte-identical records (the determinism law).
    let frame = CharacterFrame::new()
        .with_param("ParamAngleX", 10.0)
        .with_param("ParamNope", 1.0);
    let mut a = CharacterCore::new(Box::new(live2d_driver()));
    let mut b = CharacterCore::new(Box::new(live2d_driver()));
    assert_eq!(a.drive(&frame).unwrap(), b.drive(&frame).unwrap());
    let _: BTreeMap<String, f32> = BTreeMap::new();
}
