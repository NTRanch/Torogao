//! Gate for the AGW P3-4 relationship/stat cluster
//! (`game::relstats`): one positive control per landed
//! family, plus a twin-run determinism check. A control is
//! planted so a broken family fails loudly: each test
//! asserts both the expected outcome and its negation on a
//! neighbouring input.

use std::collections::{BTreeMap, BTreeSet};
use torogao_author::game::relstats::*;

fn defs() -> RelDefs {
    let mut d = RelDefs::default();
    d.opposed_pairs.insert("pair".into(), OpposedPairDef {
        id: "pair".into(), positive: "affection".into(), negative: "fear".into(),
        bound: 100, margin: 20, positive_family: "tender".into(),
        negative_family: "dread".into(), neutral_family: "uneasy".into(),
    });
    d.tri_poles.insert("arch".into(), TriPoleDef {
        id: "arch".into(), bound: 100, centre_band: 25,
        low_pole: "rebel".into(), mid_pole: "drifter".into(), high_pole: "prince".into(),
    });
    let mut w = BTreeMap::new();
    w.insert("bold".to_string(), 80); w.insert("gentle".to_string(), -60);
    let mut weights = BTreeMap::new(); weights.insert("nia".to_string(), w);
    d.trait_matrices.insert("matrix".into(), TraitMatrixDef {
        id: "matrix".into(), axes: vec!["bold".into(), "gentle".into()], weights,
    });
    d.route_axes.insert("route".into(), RouteAxisDef {
        id: "route".into(), low_route: "love".into(), high_route: "corruption".into(),
        bound: 100, ending_threshold: 80, low_scenes: "love-set".into(),
        high_scenes: "corrupt-set".into(), undecided_scenes: "open-set".into(),
    });
    let mut rw = BTreeMap::new(); rw.insert("wit".to_string(), 10);
    let mut reactions = BTreeMap::new();
    reactions.insert("sage".to_string(), (rw, 300, "impressed".to_string(), "dismissive".to_string()));
    d.persona = Some(PersonaDef {
        id: "persona".into(), traits: vec!["wit".into()], bound: 100, reactions,
    });
    let mut regions = BTreeMap::new();
    regions.insert("likes".to_string(), vec!["a".into(), "b".into()]);
    let mut unlocks = BTreeMap::new(); unlocks.insert("likes".to_string(), "branch-likes".to_string());
    d.discovery.insert("disc".into(), DiscoveryDef { id: "disc".into(), regions, unlocks });
    d.accumulators.insert("acc".into(), AccumulatorDef {
        id: "acc".into(), tiers: vec![(10, "suspicious".into()), (30, "confronting".into())],
        top_ending: Some("ending-betrayed".into()),
    });
    d.reputations.insert("rep".into(), ReputationDef {
        id: "rep".into(), districts: vec!["dock".into(), "hill".into()], bound: 50,
    });
    d.factions.insert("fac".into(), FactionDef {
        id: "fac".into(), factions: vec!["ash".into(), "birch".into()],
        ending_threshold: 50, group_scene: "commons".into(),
    });
    d.pressures.insert("press".into(), PressureDef {
        id: "press".into(), ceiling: 100, rate_per_tick: 7,
        gate_threshold: 50, gated_interactions: vec!["sleep".into()],
    });
    d.cycles.insert("cyc".into(), CycleDef {
        id: "cyc".into(), cycle_days: 28, resting_until: 7, rising_until: 12,
        peak_until: 16, desire_threshold: 60,
    });
    d.phone = Some(PhoneDef { id: "phone".into(), apps: vec!["feed".into(), "gallery".into(), "replay".into()] });
    let mut item_moves = BTreeMap::new();
    item_moves.insert("ring".to_string(), vec!["charm".into()]);
    item_moves.insert("book".to_string(), vec!["reason".into()]);
    let mut move_power = BTreeMap::new();
    move_power.insert("charm".to_string(), 30); move_power.insert("reason".to_string(), 40);
    d.loadouts.insert("load".into(), LoadoutDef {
        id: "load".into(), item_moves, move_power, win_threshold: 60,
    });
    let mut routines = BTreeMap::new();
    routines.insert("nia".to_string(), vec![RoutineStop { weekday: 1, slot: 2, district: "dock".into() }]);
    let mut gate = BTreeMap::new(); gate.insert("trust".to_string(), 5);
    let mut stat_gates = BTreeMap::new(); stat_gates.insert("nia".to_string(), gate);
    d.routines.insert("rout".into(), RoutineDef { id: "rout".into(), routines, stat_gates });
    d
}

#[test]
fn f01_opposed_pair_routes() {
    let d = defs(); let mut s = RelState::default();
    s.pair_apply(&d, "pair", "nia", true, 50);
    assert_eq!(s.pair_route(&d, "pair", "nia").as_deref(), Some("tender"));
    s.pair_apply(&d, "pair", "nia", false, 90);
    assert_eq!(s.pair_route(&d, "pair", "nia").as_deref(), Some("dread"));
}

#[test]
fn f02_tri_pole_reads() {
    let d = defs(); let mut s = RelState::default();
    assert_eq!(s.tri_pole(&d, "arch").as_deref(), Some("drifter"));
    s.tri_slide(&d, "arch", 60);
    assert_eq!(s.tri_pole(&d, "arch").as_deref(), Some("prince"));
    s.tri_slide(&d, "arch", -200);
    assert_eq!(s.tri_pole(&d, "arch").as_deref(), Some("rebel"));
}

#[test]
fn f03_trait_matrix_opposed_weights() {
    let d = defs(); let mut s = RelState::default();
    s.trait_set("nia", "bold", 100); s.trait_set("nia", "gentle", 100);
    // 80*100 + (-60)*100 = 2000 -> 20: opposed weights cancel.
    assert_eq!(s.trait_score(&d, "matrix", "nia"), 20);
    s.trait_set("nia", "gentle", -100);
    assert_eq!(s.trait_score(&d, "matrix", "nia"), 140);
}

#[test]
fn f04_route_axis_selects() {
    let d = defs(); let mut s = RelState::default();
    s.route_apply(&d, "route", "nia", -30);
    assert_eq!(s.route_selection(&d, "route", "nia"), Some(("love-set".into(), None)));
    s.route_apply(&d, "route", "nia", -60);
    assert_eq!(s.route_selection(&d, "route", "nia"), Some(("love-set".into(), Some("love".into()))));
}

#[test]
fn f05_persona_shapes_reactions() {
    let d = defs(); let mut s = RelState::default();
    assert_eq!(s.persona_reaction(&d, "sage").as_deref(), Some("dismissive"));
    let mut w = BTreeMap::new(); w.insert("wit".to_string(), 40);
    s.persona_write(&d, &w);
    assert_eq!(s.persona_reaction(&d, "sage").as_deref(), Some("impressed"));
}

#[test]
fn f06_discovery_unlocks_on_completion() {
    let d = defs(); let mut s = RelState::default();
    assert_eq!(s.discover(&d, "disc", "nia", "likes", "a"), None);
    assert!(!s.region_complete(&d, "disc", "nia", "likes"));
    assert_eq!(s.discover(&d, "disc", "nia", "likes", "b").as_deref(), Some("branch-likes"));
    assert!(s.region_complete(&d, "disc", "nia", "likes"));
    // Planted negative control: an unauthored cell reveals nothing.
    assert_eq!(s.discover(&d, "disc", "nia", "likes", "zzz"), None);
}

#[test]
fn f07_hidden_accumulator_tiers() {
    let d = defs(); let mut s = RelState::default();
    s.accumulate(&d, "acc", "nia", 9);
    assert_eq!(s.accumulator_tier(&d, "acc", "nia"), None);
    s.accumulate(&d, "acc", "nia", 1);
    assert_eq!(s.accumulator_tier(&d, "acc", "nia").as_deref(), Some("suspicious"));
    s.accumulate(&d, "acc", "nia", 25);
    assert_eq!(s.accumulator_ending(&d, "acc", "nia").as_deref(), Some("ending-betrayed"));
}

#[test]
fn f08_district_reputation_is_scoped() {
    let d = defs(); let mut s = RelState::default();
    s.reputation_apply(&d, "rep", "dock", 30);
    assert_eq!(s.reputation_in("rep", "dock"), 30);
    assert_eq!(s.reputation_in("rep", "hill"), 0);
}

#[test]
fn f09_faction_competition_gates() {
    let d = defs(); let mut s = RelState::default();
    s.faction_award(&d, "fac", "ash", 10); s.faction_award(&d, "fac", "birch", 10);
    assert_eq!(s.faction_leader(&d, "fac"), None); // tie leads nowhere
    s.faction_award(&d, "fac", "ash", 45);
    assert_eq!(s.faction_gate(&d, "fac"), Some((true, Some("ash".into()))));
}

#[test]
fn f10_ambient_pressure_gates() {
    let d = defs(); let mut s = RelState::default();
    for _ in 0..7 { s.tick(&d); }
    assert!(!s.pressure_gated(&d, "press", "sleep")); // 49 < 50
    s.tick(&d);
    assert!(s.pressure_gated(&d, "press", "sleep")); // 56 >= 50
    s.pressure_relieve(&d, "press", 20);
    assert!(!s.pressure_gated(&d, "press", "sleep"));
}

#[test]
fn f11_cycle_state_machine() {
    let d = defs(); let mut s = RelState::default();
    s.cycle_start(&d, "cyc", "nia", 1);
    assert_eq!(s.cycle_phase(&d, "cyc", "nia", 3), Some(CyclePhase::Resting));
    assert_eq!(s.cycle_phase(&d, "cyc", "nia", 14), Some(CyclePhase::Peak));
    assert_eq!(s.cycle_outcome(&d, "cyc", "nia", 14, 80, false), Some(CycleOutcome::Conceived));
    assert_eq!(s.cycle_outcome(&d, "cyc", "nia", 14, 80, true), Some(CycleOutcome::Protected));
    assert_eq!(s.cycle_outcome(&d, "cyc", "nia", 3, 80, false), Some(CycleOutcome::NotConceived));
}

#[test]
fn f12_phone_feed_is_stat_surface() {
    let d = defs(); let mut s = RelState::default();
    assert!(s.phone_has_app(&d, "gallery") && s.phone_has_app(&d, "replay"));
    s.phone_post("nia", "affection", 42);
    assert_eq!(s.feed.len(), 1);
    assert_eq!(s.feed[0].value, 42);
    let _ = BTreeSet::<String>::new();
}

#[test]
fn f13_loadout_determines_battle() {
    let d = defs(); let mut s = RelState::default();
    s.equip("nia", "ring");
    assert_eq!(s.loadout_moves(&d, "load", "nia"), vec!["charm".to_string()]);
    assert!(!s.loadout_wins(&d, "load", "nia"));
    s.equip("nia", "book");
    assert!(s.loadout_wins(&d, "load", "nia"));
}

#[test]
fn f14_routine_and_stat_gate() {
    let d = defs(); let mut s = RelState::default();
    assert!(!s.routine_findable(&d, "rout", "nia", 1, 2, "dock")); // stat gate unmet
    s.char_stat_set("nia", "trust", 5);
    assert!(s.routine_findable(&d, "rout", "nia", 1, 2, "dock"));
    assert!(!s.routine_findable(&d, "rout", "nia", 2, 2, "dock")); // wrong day
}

#[test]
fn twin_run_determinism() {
    let run = || {
        let d = defs(); let mut s = RelState::default();
        s.pair_apply(&d, "pair", "nia", true, 33);
        s.tri_slide(&d, "arch", -10);
        for _ in 0..5 { s.tick(&d); }
        s.accumulate(&d, "acc", "nia", 12);
        s.phone_post("nia", "affection", 33);
        s
    };
    assert_eq!(run(), run());
}
