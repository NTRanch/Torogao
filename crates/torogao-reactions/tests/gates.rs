//! Per-system gates for the harvest fan-out item ④ adaptations.
//! Each test names the measured evidence it reproduces; a system
//! whose source-parameter evidence was not available to this lane
//! (game #17) gates its mechanism only, and its fidelity verdict is
//! recorded NOT RUN in the game's harvest addendum — not claimed here.

use torogao_reactions::fixtures;
use torogao_reactions::portrait::PortraitRuntime;
use torogao_reactions::skit::SkitFace;
use torogao_reactions::voice_lottery::{Lottery, Sequence};
use torogao_reactions::voicebox::ReactionCategory;

/// #16 — the trigger→expression+duration table matches the measured
/// triples exactly (damage→hurt 0.5 s, dash→excited 0.4 s,
/// death→grim 999 s), and overrides expire back to base.
#[test]
fn annika_trigger_table_matches_measured() {
    let table = fixtures::annika_portrait_table();
    let measured = [
        ("damage", "hurt", 0.5),
        ("dash", "excited", 0.4),
        ("death", "grim", 999.0),
    ];
    assert_eq!(table.triggers.len(), measured.len());
    for (event, expr, dur) in measured {
        let t = table.trigger_for(event).expect("measured trigger present");
        assert_eq!(t.expression, expr);
        assert_eq!(t.duration_s, dur);
    }
    assert!(table.expressions.len() >= 6, "record names 7+ indices");

    let mut rt = PortraitRuntime::new(table.clone());
    let hurt = table.index_of("hurt").unwrap();
    let normal = table.index_of("normal").unwrap();
    assert!(rt.fire("damage", 10.0));
    assert_eq!(
        rt.current_index(10.25),
        hurt,
        "hurt during the 0.5 s window"
    );
    assert_eq!(rt.current_index(10.5), normal, "expired at exactly 0.5 s");
    assert!(!rt.fire("no-such-event", 11.0));
    assert_eq!(rt.current_index(11.0), normal);
}

/// #15 — lottery distribution shape on a seeded run: every pack entry
/// is drawn, and each count stays within ±35% of uniform expectation
/// over 60,000 draws (deterministic seed, so this is exact, not
/// probabilistic). Sequence machine steps in order and wraps.
#[test]
fn blackshadow_lottery_and_sequence() {
    let pack = fixtures::blackshadow_voice_pack();
    let n = pack.clips.len();
    let mut lottery = Lottery::new(pack.clone(), 0x15EA_5EED);
    let draws = 60_000usize;
    let mut counts = vec![0usize; n];
    for _ in 0..draws {
        let clip = lottery.draw().expect("non-empty pack");
        let i = pack.clips.iter().position(|c| c == clip).unwrap();
        counts[i] += 1;
    }
    let expected = draws as f64 / n as f64;
    for c in &counts {
        assert!(*c > 0, "every entry drawn");
        let dev = (*c as f64 - expected).abs() / expected;
        assert!(dev < 0.35, "count {c} deviates {dev:.3} from uniform");
    }
    // Determinism (D-1397): same seed, same sequence of draws.
    let mut a = Lottery::new(pack.clone(), 42);
    let mut b = Lottery::new(pack.clone(), 42);
    for _ in 0..100 {
        assert_eq!(a.draw(), b.draw());
    }

    let mut seq = Sequence::new(pack.clone());
    let first: Vec<String> = (0..n).map(|_| seq.step().unwrap().to_string()).collect();
    assert_eq!(first, pack.clips, "sequence steps in pack order");
    assert_eq!(seq.step(), Some(pack.clips[0].as_str()), "sequence wraps");
}

/// #15 — the 5-level scale structure: exactly 5 levels, level index
/// partitions [0, max] into fifths, top level at max, and every level
/// carries both a text and a slider colour (the measured pairing).
#[test]
fn blackshadow_five_level_scale_structure() {
    for stat in ["favorability", "nympho"] {
        let scale = fixtures::blackshadow_five_level_scale(stat);
        assert_eq!(scale.levels.len(), 5);
        assert_eq!(scale.level_index(0.0), 0);
        assert_eq!(scale.level_index(19.9), 0);
        assert_eq!(scale.level_index(20.0), 1);
        assert_eq!(scale.level_index(60.0), 3);
        assert_eq!(scale.level_index(100.0), 4);
        assert_eq!(scale.level_index(250.0), 4, "clamped above max");
        for level in &scale.levels {
            assert!(!level.text.is_empty());
            assert!(level.slider_rgb.iter().all(|c| (0.0..=1.0).contains(c)));
        }
    }
}

/// #17 — MECHANISM gate only (source-parameter fidelity NOT RUN:
/// the seat's TRPSkitData.json was unreachable from this lane).
/// Blink closes the eyes periodically and reopens them; lip-sync is
/// silent when not speaking and oscillates within amplitude while
/// speaking; evaluation is a pure function of time.
#[test]
fn apocalypse_skit_mechanism() {
    let params = fixtures::apocalypse_skit_params();
    let face = SkitFace::new(params.clone());
    assert_eq!(
        face.evaluate(0.05, false).eye_open,
        0.0,
        "closed during blink"
    );
    assert_eq!(
        face.evaluate(1.0, false).eye_open,
        1.0,
        "open between blinks"
    );
    assert_eq!(
        face.evaluate(1.0, false).mouth_open,
        0.0,
        "silent mouth shut"
    );
    let speaking = face.evaluate(1.0, true);
    assert!(speaking.mouth_open >= 0.0 && speaking.mouth_open <= params.lip_sync.open_amplitude);
    assert_eq!(
        face.evaluate(2.5, true),
        face.evaluate(2.5, true),
        "pure function of time"
    );
}

/// #5 — routing matches the censused sets exactly: packs
/// {GhostFemale, female01, female02, male01} × categories
/// {damage, laugh, moan}; the player-of-record's pack (female01)
/// routes all three categories; unknown packs have no voice.
#[test]
fn deck_of_hex_voicebox_routing() {
    let table = fixtures::deck_of_hex_voiceboxes();
    let mut names: Vec<&str> = table.pack_names().collect();
    names.sort();
    assert_eq!(names, ["GhostFemale", "female01", "female02", "male01"]);
    for pack in names {
        for cat in [
            ReactionCategory::Damage,
            ReactionCategory::Laugh,
            ReactionCategory::Moan,
        ] {
            let slots = table.route(pack, cat).expect("censused route exists");
            assert!(!slots.is_empty());
            assert!(slots[0].starts_with(&format!("{pack}/{}/", cat.as_str())));
        }
    }
    assert!(
        table
            .route("no-such-pack", ReactionCategory::Damage)
            .is_none()
    );
}

/// #7 — the measured loyalty relation: fraction is loyalty /
/// maxValueGold clamped to [0, 1]; the shopkeeper reaction is a
/// monotone function of the fraction and saturates at the cap.
#[test]
fn aura_loyalty_meter_relation() {
    let mut meter = fixtures::aura_loyalty_meter();
    assert_eq!(meter.fraction(), 0.0);
    assert_eq!(meter.reaction(), Some("neutral"));
    meter.add(500.0);
    assert_eq!(meter.fraction(), 0.5);
    assert_eq!(meter.reaction(), Some("pleased"));
    meter.add(10_000.0);
    assert_eq!(meter.fraction(), 1.0, "clamped at maxValueGold");
    assert_eq!(meter.reaction(), Some("devoted"));
}
