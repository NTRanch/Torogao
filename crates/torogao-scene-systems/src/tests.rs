//! Tests for torogao-scene-systems. Every family carries a
//! positive control (a `control_*` test that must pass for the
//! family to count as landed) plus fail-closed adversarial cases
//! where the family has a gate. The twin-run test replays one
//! scripted input sequence through every stateful family twice
//! and requires bit-identical end states (determinism gate).

use super::companion_input::*;
use super::directed_scene::*;
use super::dual_meter_touch::*;
use super::knot_sequence::*;
use super::mood_ambience::*;
use super::morality_mark::*;
use super::presentation_gates::*;
use super::scene_player::*;
use super::staging::*;
use super::surveillance::*;
use super::touch_reactive::*;
use super::voice_bus::*;

#[test]
fn control_f1_balanced_touch_and_consent_gate() {
    let mut m = DualMeter::default();
    for _ in 0..10 {
        m.touch(200, 500);
    }
    assert!(m.in_balance(), "feedback {:?}", m.feedback());
    // Positive control: trusted + balanced escalates.
    m.earn_trust("intimate", 800);
    assert!(m.escalate("intimate"));
    // Adversarial: a fresh meter has no trust — gate fails closed.
    let fresh = DualMeter::default();
    assert!(!fresh.escalate("intimate"));
    // Fatigue degrades precision: same input moves meters less.
    let mut tired = DualMeter {
        fatigue_milli: 1000,
        ..Default::default()
    };
    tired.touch(500, 500);
    let mut rested = DualMeter::default();
    rested.touch(500, 500);
    assert!(tired.relax_milli < rested.relax_milli);
}

#[test]
fn control_f2_touch_stages_and_timed_finish() {
    let t = TouchThresholds::default();
    let mut s = TouchScene::default();
    assert_eq!(s.finish(), None, "finish before warming must fail closed");
    s.touch(&t, 5);
    assert_eq!(s.state(), Stage::Warming);
    assert_eq!(
        s.finish(),
        Some(Stage::Warming),
        "player-timed finish at Warming"
    );
    assert_eq!(s.state(), Stage::Finished);
    let mut s2 = TouchScene::default();
    s2.touch(&t, 50);
    assert_eq!(s2.state(), Stage::Peak);
}

#[test]
fn control_f3_knot_grading() {
    let def = KnotDef {
        id: "basic".into(),
        steps: vec!["loop".into(), "cross".into(), "tuck".into(), "pull".into()],
        pass_milli: 750,
    };
    let perfect: Vec<String> = def.steps.clone();
    assert_eq!(grade(&def, &perfect), 1000);
    assert!(bound(&def, &perfect));
    let sloppy: Vec<String> = vec!["loop".into(), "cross".into(), "wrong".into(), "pull".into()];
    assert_eq!(grade(&def, &sloppy), 750);
    assert_eq!(first_break(&def, &sloppy), 2);
    let extra: Vec<String> = vec![
        "loop".into(),
        "cross".into(),
        "tuck".into(),
        "pull".into(),
        "extra".into(),
    ];
    assert_eq!(grade(&def, &extra), 800, "extra steps cost accuracy");
}

#[test]
fn control_f4_directed_params_respect_gate() {
    let mut p = SceneParams::default();
    let shut = RespectGate {
        respect: 10,
        required: 100,
    };
    assert!(
        !p.set_camera(&shut, 1),
        "gate shut: control must fail closed"
    );
    assert_eq!(p.camera_idx, 0);
    let open = RespectGate {
        respect: 100,
        required: 100,
    };
    assert!(p.set_camera(&open, 2));
    assert!(p.set_lighting(&open, 900));
    assert_eq!(p.lighting_milli, 900);
    assert!(!p.set_position(&open, 99), "out-of-range position rejected");
}

#[test]
fn control_f5_playback_speed_and_variant_toggle() {
    let mut pl = Player::new(10_000);
    pl.set_speed(2000);
    pl.advance(1000);
    assert_eq!(pl.position_ms, 2000, "2x speed doubles advance");
    pl.set_speed(99_999);
    assert_eq!(pl.speed_milli, 4000, "speed clamps to the bound");
    let mut v = VariantSet {
        scene_id: "s1".into(),
        variants: vec!["outfit-a".into(), "outfit-b".into(), "cam-alt".into()],
        active: 0,
    };
    assert_eq!(v.toggle(), "outfit-b");
    assert_eq!(v.toggle(), "cam-alt");
    assert_eq!(v.scene_id, "s1", "variants never duplicate the scene entry");
    assert!(!v.set(7));
}

#[test]
fn control_f6_presentation_gates() {
    let mut mask = ComfortMask::default();
    assert_eq!(mask.render(true), "normal");
    mask.toggle(); // one input, mid-run
    assert_eq!(mask.render(true), "masked");
    assert_eq!(
        mask.render(false),
        "normal",
        "non-adult items are untouched"
    );
    assert_eq!(
        render_beat(Intensity::FadeToBlack, true, false),
        BeatRender::Fade
    );
    assert_eq!(
        render_beat(Intensity::FadeToBlack, true, true),
        BeatRender::Story,
        "story beats pass intact under fade-to-black"
    );
    assert_eq!(
        render_beat(Intensity::Explicit, true, false),
        BeatRender::Show
    );
    // Defeat consequences: nothing opted in -> standard loss, never forced.
    let mut d = DefeatConsequences {
        priority: vec!["captured".into(), "ransomed".into()],
        ..Default::default()
    };
    assert_eq!(d.on_defeat(), DefeatOutcome::StandardLoss);
    d.set_toggle("ransomed", true);
    assert_eq!(d.on_defeat(), DefeatOutcome::Branch("ransomed".into()));
    d.set_toggle("captured", true);
    assert_eq!(
        d.on_defeat(),
        DefeatOutcome::Branch("captured".into()),
        "priority order is authored data"
    );
}

#[test]
fn control_f7_pose_presets_staging_and_grab_record() {
    let mut preset = PosePreset {
        name: "recline".into(),
        ..Default::default()
    };
    preset.bones.insert(
        "arm.l".into(),
        BoneTransform {
            tx: 10,
            ty: -5,
            tz: 0,
            scale_milli: 1000,
        },
    );
    preset.bones.insert(
        "head".into(),
        BoneTransform {
            tx: 0,
            ty: 20,
            tz: 0,
            scale_milli: 1100,
        },
    );
    let canon = preset.to_canonical();
    assert_eq!(
        PosePreset::from_canonical(&canon),
        Some(preset),
        "preset round-trips canonically"
    );

    let mut stage = StagingSession::default();
    stage.place("clip-freeze-42", 3, 4);
    assert!(stage.clip_is_frozen("clip-freeze-42"));
    assert!(stage.move_placed(0, 5, 6));
    assert!(!stage.move_placed(9, 0, 0));

    // Grab-authored == code-authored: canonical text round-trips.
    let mut rec = GrabRecorder::default();
    rec.grab(
        30,
        "arm.l",
        BoneTransform {
            tx: 7,
            ty: 8,
            tz: 9,
            scale_milli: 1000,
        },
    );
    rec.grab(
        10,
        "arm.l",
        BoneTransform {
            tx: 1,
            ty: 2,
            tz: 3,
            scale_milli: 1000,
        },
    );
    let text = rec.to_canonical();
    let back = GrabRecorder::from_canonical(&text).expect("canonical keyframes parse");
    assert_eq!(back, rec);
    assert_eq!(
        back.sample(20, "arm.l"),
        Some(BoneTransform {
            tx: 1,
            ty: 2,
            tz: 3,
            scale_milli: 1000
        })
    );
    assert_eq!(
        back.sample(30, "arm.l"),
        Some(BoneTransform {
            tx: 7,
            ty: 8,
            tz: 9,
            scale_milli: 1000
        })
    );
}

#[test]
fn control_f8_companion_input_mapping_and_drops() {
    let t = CompanionTable::default();
    let mut c = Companion::default();
    assert_eq!(c.on_input(&t, InputKind::KeyPress), "type-hit");
    assert_eq!(c.on_input(&t, InputKind::MouseClick), "click-tap");
    let mut c2 = Companion::default();
    for _ in 0..1800 {
        c2.on_input(&t, InputKind::KeyPress);
    }
    assert_eq!(c2.drops_earned.len(), 1, "one timed drop at the interval");
}

#[test]
fn control_f9_voice_bus_exclusivity() {
    assert_eq!(RULE_NAME, "foreground-voice-exclusivity");
    let bus = Bus::default();
    assert_eq!(bus.gain_milli(Channel::Sfx), 1000);
    let bus = Bus {
        foreground_voice_active: true,
    };
    assert_eq!(
        bus.gain_milli(Channel::Sfx),
        0,
        "SFX muted while voice is foregrounded"
    );
    assert_eq!(bus.gain_milli(Channel::Voice), 1000);
    assert_eq!(
        bus.gain_milli(Channel::Music),
        200,
        "music ducks under the voice"
    );
}

#[test]
fn control_f10_mood_drives_ambience() {
    let mut m = MoodMachine::new();
    assert_eq!(m.music(), "radio-calm");
    assert!(m.can("talk") && !m.can("command"));
    m.apply(MoodEvent::Tease);
    assert_eq!(m.mood, Mood::Playful);
    assert_eq!(m.voice_pool(), "pool-playful");
    m.apply(MoodEvent::Provoke);
    assert_eq!(m.mood, Mood::Dark);
    assert!(
        m.can("command") && !m.can("talk"),
        "mood gates available interactions"
    );
    m.apply(MoodEvent::Soothe);
    assert_eq!(m.mood, Mood::Calm, "soothe always lands calm");
}

#[test]
fn control_f11_surveillance_feeds() {
    let mut f = FeedSet {
        feeds: vec![
            Feed {
                id: "cam-a".into(),
                scene_id: "office".into(),
                locked: false,
            },
            Feed {
                id: "cam-b".into(),
                scene_id: "vault".into(),
                locked: true,
            },
        ],
        active: 0,
    };
    assert_eq!(f.watched_scene(), Some("office"));
    assert!(!f.select(1), "locked feed fails closed");
    assert!(f.unlock("cam-b"));
    assert!(f.select(1));
    assert_eq!(f.watched_scene(), Some("vault"));
}

#[test]
fn control_f12_morality_mark_diegetic() {
    let mut a = Alignment::default();
    assert_eq!(a.noticed_by(300), None, "unmarked body draws no notice");
    a.shift(-450);
    assert_eq!(a.side(), MarkSide::Dark);
    assert_eq!(a.mark_coverage_milli(), 450);
    assert_eq!(
        a.noticed_by(300),
        Some(MarkSide::Dark),
        "perceptive characters notice"
    );
    assert_eq!(a.noticed_by(900), None, "unperceptive characters miss it");
    a.shift(900);
    assert_eq!(
        a.side(),
        MarkSide::Light,
        "the mark fades through neutral to light"
    );
}

/// Determinism twin-run: one scripted sequence through the
/// stateful families, run twice, bit-identical end states.
#[test]
fn twin_run_determinism() {
    fn run() -> (DualMeter, TouchScene, Companion, MoodMachine, Alignment) {
        let mut m = DualMeter::default();
        for i in 0..40 {
            m.touch(120 + (i % 7) * 10, 300 + (i % 5) * 100);
            m.tick();
        }
        m.earn_trust("back", 250);
        let t = TouchThresholds::default();
        let mut s = TouchScene::default();
        for _ in 0..25 {
            s.touch(&t, 2);
        }
        let ct = CompanionTable::default();
        let mut c = Companion::default();
        for i in 0..3600 {
            c.on_input(
                &ct,
                if i % 3 == 0 {
                    InputKind::MouseClick
                } else {
                    InputKind::KeyPress
                },
            );
        }
        let mut mood = MoodMachine::new();
        for e in [
            MoodEvent::Tease,
            MoodEvent::Praise,
            MoodEvent::Tease,
            MoodEvent::Comfort,
        ] {
            mood.apply(e);
        }
        let mut a = Alignment::default();
        a.shift(-700);
        a.shift(250);
        (m, s, c, mood, a)
    }
    assert_eq!(run(), run());
}
